//! Resolve inline callback parameters from a single locally known signature.

use super::super::type_view::{Owner, OwnerSide, Substitution, TypeView};
use super::Analysis;
use super::ast_helpers::{nodes, unparenthesized};
use super::projections::ProjectionStep;
use super::query::TypeQuery;
use super::state::{MemberStep, TypeSource};
use std::collections::{HashMap, HashSet};
use swc_next_ecma_ast::{
    self as ast, Argument, AssignmentExpression, AssignmentOperator, CallExpression, Class,
    ClassElementData, Expr, ExprData, FormalParameter, FormalParameters, MethodDefinitionKind,
    NewExpression, SubRange, TsType, TsTypeData, TsTypeParameterInstantiation,
};
use swc_next_ecma_semantic::SymbolFlags;

#[derive(Clone, Copy)]
enum Site {
    Call(ast::SymbolId, CallExpression, usize),
    Member(ast::MemberExpression, usize, Option<Owner>),
    Construct(ast::SymbolId, Option<TsTypeParameterInstantiation>, usize),
    Assignment(ast::SymbolId),
}

#[derive(Clone, Copy)]
pub(super) enum Constructor {
    Known(FormalParameters),
    Overloaded,
}

#[derive(Default)]
pub(super) struct Signatures {
    pending: Vec<(Site, FormalParameters)>,
    pub(super) constructors: HashMap<ast::SymbolId, Constructor>,
    substitutions: Vec<Substitution>,
}

impl<'ast> Analysis<'_, 'ast> {
    pub(super) fn class_constructor_parameters(&self, class: Class) -> Option<Constructor> {
        let ast = self.ast;
        let mut constructors =
            nodes(ast, class.body(ast).body(ast)).filter_map(|element| {
                match ast.class_element_data(element) {
                    ClassElementData::MethodDefinition(method)
                        if method.kind(ast) == MethodDefinitionKind::Constructor =>
                    {
                        Some(method.value(ast).params(ast))
                    }
                    ClassElementData::TsMethodDefinition(method)
                        if method.kind(ast) == MethodDefinitionKind::Constructor =>
                    {
                        Some(method.value(ast).params(ast))
                    }
                    _ => None,
                }
            });
        let first = constructors.next()?;
        Some(if constructors.next().is_some() {
            Constructor::Overloaded
        } else {
            Constructor::Known(first)
        })
    }

    pub(super) fn collect_contextual_arguments(&mut self, call: CallExpression) {
        let ast = self.ast;
        if let Some(member) = unparenthesized(ast, call.callee(ast)).as_member_expression(ast) {
            let owner = self.this_owner();
            self.collect_callback_arguments(call.arguments(ast), |index| {
                Site::Member(member, index, owner)
            });
            return;
        }
        let Some(symbol) = self.direct_callee(call.callee(ast)).filter(|&symbol| {
            self.binder
                .symbol(symbol)
                .flags
                .contains(SymbolFlags::FUNCTION)
        }) else {
            return;
        };
        self.collect_callback_arguments(call.arguments(ast), |index| {
            Site::Call(symbol, call, index)
        });
    }

    pub(super) fn collect_contextual_constructor(&mut self, new: NewExpression) {
        let ast = self.ast;
        let Some(symbol) = self.direct_callee(new.callee(ast)) else {
            return;
        };
        let arguments = new.type_arguments(ast);
        self.collect_callback_arguments(new.arguments(ast), |index| {
            Site::Construct(symbol, arguments, index)
        });
    }

    pub(super) fn collect_contextual_assignment(&mut self, assignment: AssignmentExpression) {
        let ast = self.ast;
        if assignment.operator(ast) != AssignmentOperator::Assign {
            return;
        }
        let Some(parameters) = self.inline_parameters(assignment.right(ast)) else {
            return;
        };
        let Some(symbol) = assignment
            .left(ast)
            .as_simple_assignment_target(ast)
            .and_then(|target| target.as_identifier_reference(ast))
            .and_then(|name| self.identifier_symbol(name))
        else {
            return;
        };
        self.types
            .contextual
            .pending
            .push((Site::Assignment(symbol), parameters));
    }

    fn direct_callee(&self, expression: Expr) -> Option<ast::SymbolId> {
        unparenthesized(self.ast, expression)
            .as_identifier_reference(self.ast)
            .and_then(|callee| self.identifier_symbol(callee))
    }

    fn inline_parameters(&self, expression: Expr) -> Option<FormalParameters> {
        let ast = self.ast;
        let parameters = match ast.expr_data(unparenthesized(ast, expression)) {
            ExprData::ArrowFunctionExpression(arrow) => arrow.params(ast),
            ExprData::Function(function) => function.params(ast),
            _ => return None,
        };
        (!parameters.items(ast).is_empty()).then_some(parameters)
    }

    fn collect_callback_arguments(
        &mut self,
        arguments: SubRange<Argument>,
        mut site: impl FnMut(usize) -> Site,
    ) {
        for (index, argument) in nodes(self.ast, arguments).enumerate() {
            let Some(argument) = argument.as_expr(self.ast) else {
                // A spread makes the positions of the remaining arguments unknown.
                break;
            };
            if let Some(parameters) = self.inline_parameters(argument) {
                self.types
                    .contextual
                    .pending
                    .push((site(index), parameters));
            }
        }
    }

    pub(super) fn resolve_contextual_parameters(&mut self) {
        let ast = self.ast;
        for (site, parameters) in std::mem::take(&mut self.types.contextual.pending) {
            if let Site::Member(member, argument, this_owner) = site {
                let Some(MemberStep::Named(name)) = self.member_step(member) else {
                    continue;
                };
                let method = ast.get_utf8(name.name(ast));
                for (parameter, inferred) in nodes(ast, parameters.items(ast)).enumerate() {
                    let Some(inferred) = inferred.as_formal_parameter(ast) else {
                        break;
                    };
                    if inferred.type_annotation(ast).is_some()
                        || inferred.initializer(ast).is_some()
                    {
                        continue;
                    }
                    let source = self.types.projections.add(
                        self.local_value_source(member.object(ast)),
                        ProjectionStep::LibraryCallback {
                            method,
                            argument,
                            parameter,
                        },
                        this_owner,
                    );
                    if inferred.pattern(ast).is_binding_identifier(ast) {
                        self.collect_pattern_type_sources(inferred.pattern(ast).into(), source);
                    } else {
                        self.collect_binding_pattern(inferred.pattern(ast).into(), Some(source));
                    }
                }
                continue;
            }
            let Some((declared, substitution)) = self.contextual_signature(site) else {
                continue;
            };
            let context = (!substitution.is_empty()).then(|| {
                let index = self.types.contextual.substitutions.len();
                self.types.contextual.substitutions.push(substitution);
                index
            });
            let declared = nodes(ast, declared.items(ast));
            let inferred = nodes(ast, parameters.items(ast));
            for (declared, inferred) in declared.zip(inferred) {
                let (Some(declared), Some(inferred)) = (
                    declared.as_formal_parameter(ast),
                    inferred.as_formal_parameter(ast),
                ) else {
                    break;
                };
                if inferred.type_annotation(ast).is_some() || inferred.initializer(ast).is_some() {
                    continue;
                }
                if let Some(annotation) = declared.type_annotation(ast) {
                    let ty = annotation.type_annotation(ast);
                    let source = context.map_or(TypeSource::Type(ty), |index| {
                        TypeSource::ContextualType(ty, index)
                    });
                    if inferred.pattern(ast).is_binding_identifier(ast) {
                        self.collect_pattern_type_sources(inferred.pattern(ast).into(), source);
                    } else {
                        self.collect_binding_pattern(inferred.pattern(ast).into(), Some(source));
                    }
                }
            }
        }
    }

    pub(super) fn contextual_type(
        &self,
        ty: TsType,
        index: usize,
        query: &TypeQuery<'ast>,
    ) -> TypeView {
        self.type_view_from_type(ty, &self.types.contextual.substitutions[index], query)
    }

    fn contextual_signature(&self, site: Site) -> Option<(FormalParameters, Substitution)> {
        let query = TypeQuery::new();
        let (parameters, index, substitution) = match site {
            Site::Call(symbol, call, index)
                if self.types.function_declaration_counts.get(symbol) == Some(&1) =>
            {
                (
                    *self.types.function_parameters.get(&symbol)?,
                    index,
                    self.contextual_call_substitution(symbol, call, &query),
                )
            }
            Site::Construct(symbol, arguments, index) => {
                let (parameters, substitution) =
                    self.constructor_signature(symbol, arguments, &query)?;
                (parameters, index, substitution)
            }
            Site::Assignment(symbol) => match self.types.value_sources.get(symbol)? {
                TypeSource::Expr(expression) => {
                    return Some((self.inline_parameters(*expression)?, Vec::new()));
                }
                TypeSource::Type(ty) => return self.callback_signature(*ty, Vec::new(), &query),
                _ => return None,
            },
            _ => return None,
        };
        let annotation = self
            .signature_parameter(parameters, index)?
            .type_annotation(self.ast)?;
        self.callback_signature(annotation.type_annotation(self.ast), substitution, &query)
    }

    fn signature_parameter(
        &self,
        parameters: FormalParameters,
        index: usize,
    ) -> Option<FormalParameter> {
        let ast = self.ast;
        let item = parameters.items(ast).get_node(ast, index)?;
        item.as_formal_parameter(ast).or_else(|| {
            item.as_ts_parameter_property(ast)
                .map(|property| property.parameter(ast))
        })
    }

    fn contextual_call_substitution(
        &self,
        symbol: ast::SymbolId,
        call: CallExpression,
        query: &TypeQuery<'ast>,
    ) -> Substitution {
        let Some(declared) = self.types.type_parameters.get(symbol) else {
            return Vec::new();
        };
        let mut bindings: Substitution = declared
            .iter()
            .map(|&parameter| (parameter, TypeView::Unknown))
            .collect();
        if let Some(arguments) = call.type_arguments(self.ast) {
            for ((_, value), ty) in bindings
                .iter_mut()
                .zip(nodes(self.ast, arguments.params(self.ast)))
            {
                *value = self.type_view_from_type(ty, &Vec::new(), query);
            }
            return bindings;
        }
        let Some(&parameters) = self.types.function_parameters.get(&symbol) else {
            return bindings;
        };
        let declared_set = declared.iter().copied().collect();
        let mut inferred = HashMap::new();
        for (index, argument) in nodes(self.ast, call.arguments(self.ast)).enumerate() {
            let Some(argument) = argument.as_expr(self.ast) else {
                break;
            };
            let Some(annotation) = self
                .signature_parameter(parameters, index)
                .and_then(|parameter| parameter.type_annotation(self.ast))
            else {
                continue;
            };
            let Some(parameter) =
                self.direct_type_parameter(annotation.type_annotation(self.ast), &declared_set)
            else {
                continue;
            };
            let value = self.expression_type_with_substitution(argument, None, &Vec::new(), query);
            inferred
                .entry(parameter)
                .and_modify(|previous| {
                    if *previous != value {
                        *previous = TypeView::Unknown;
                    }
                })
                .or_insert(value);
        }
        for (parameter, value) in &mut bindings {
            if let Some(inferred) = inferred.remove(parameter) {
                *value = inferred;
            }
        }
        bindings
    }

    fn constructor_signature(
        &self,
        symbol: ast::SymbolId,
        arguments: Option<TsTypeParameterInstantiation>,
        query: &TypeQuery<'ast>,
    ) -> Option<(FormalParameters, Substitution)> {
        let arguments = self.resolve_type_arguments(arguments, &Vec::new(), query);
        let mut current = self.value_space_view(symbol, &arguments, &Vec::new(), query);
        let mut seen = HashSet::new();
        while query.spend() {
            let TypeView::Atomic(atomic) = current else {
                return None;
            };
            let instance = atomic.owner?;
            let symbol = instance.owner.symbol_id()?;
            if instance.owner.side != OwnerSide::Static || !seen.insert(symbol) {
                return None;
            }
            if let Some(constructor) = self.types.contextual.constructors.get(&symbol) {
                return match constructor {
                    Constructor::Known(parameters) => Some((*parameters, instance.substitution)),
                    Constructor::Overloaded => None,
                };
            }
            let [base] = self.types.bases.get(&instance.owner)?.as_slice() else {
                return None;
            };
            current = self.resolve_base(*base, &instance.substitution, query);
        }
        None
    }

    fn callback_signature(
        &self,
        mut ty: TsType,
        mut substitution: Substitution,
        query: &TypeQuery<'ast>,
    ) -> Option<(FormalParameters, Substitution)> {
        let ast = self.ast;
        let mut seen = HashSet::new();
        while query.spend() {
            match ast.ts_type_data(ty) {
                TsTypeData::TsFunctionType(function) => {
                    return function
                        .type_parameters(ast)
                        .is_none()
                        .then(|| (function.params(ast), substitution));
                }
                TsTypeData::TsParenthesizedType(group) => ty = group.type_annotation(ast),
                TsTypeData::TsTypeReference(reference) => {
                    let symbol = self.symbol_from_type_name(reference.type_name(ast))?;
                    if !seen.insert(symbol) {
                        return None;
                    }
                    let TypeSource::Type(target) = *self.types.type_sources.get(symbol)? else {
                        return None;
                    };
                    let arguments = self.resolve_type_arguments(
                        reference.type_arguments(ast),
                        &substitution,
                        query,
                    );
                    let bindings =
                        self.entity_substitution(symbol, &arguments, &substitution, query);
                    substitution = bindings.into_owned();
                    ty = target;
                }
                _ => return None,
            }
        }
        None
    }
}
