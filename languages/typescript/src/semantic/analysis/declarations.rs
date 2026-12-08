//! Index local declarations, signatures, and type sources.

use std::collections::HashSet;

use super::state::{
    DeclaredFunction, DirectGenericSignature, GenericFunctionFact, MemberFact, ObjectMembers,
    ObjectOverlay, PendingType, ResultSource, TypeSource,
};

use super::super::facts::SymbolKind;
use super::super::type_view::{AnonymousOwnerId, BaseSource, Owner, OwnerSide};
use super::Analysis;
use super::ast_helpers::{inner_expression, nodes, span_key, static_name};
use super::classify::parameter_property_modifiers;
use swc_next_ecma_ast::{
    self as ast, Ast, Class, ClassElementData, Expr, ExprData, FormalParameter,
    FormalParameterRest, GetSpan, MethodDefinitionKind, NodeKindData, ObjectExpression,
    ObjectPropertyKindData, TsInterfaceDeclaration, TsType, TsTypeAliasDeclaration, TsTypeData,
    TsTypeLiteral, TsTypeNameData, TsTypeParameterDeclaration, VariableDeclarator,
};

impl<'semantic, 'ast> Analysis<'semantic, 'ast> {
    pub(super) fn collect_variable_facts(&mut self, declaration: VariableDeclarator) {
        let source = declaration
            .type_annotation(self.ast)
            .map(|annotation| TypeSource::Type(annotation.type_annotation(self.ast)))
            .or_else(|| {
                declaration
                    .init(self.ast)
                    .map(|expr| self.local_value_source(expr))
            });
        self.collect_binding_pattern(declaration.id(self.ast), source);
        let Some(identifier) = declaration.id(self.ast).as_binding_identifier(self.ast) else {
            return;
        };
        let Some(symbol) = self.binder.symbol_of(identifier.node_id()) else {
            return;
        };
        if let Some(initializer) = declaration.init(self.ast) {
            self.record_source_owner(symbol, TypeSource::Expr(initializer));
        }
        let Some(source) = source else {
            return;
        };
        self.pending
            .type_sources
            .push(PendingType { symbol, source });
        self.types.value_sources.insert(symbol, source);
        self.record_source_owner(symbol, source);
    }

    pub(super) fn collect_parameter_facts(&mut self, parameter: FormalParameter) {
        let source = parameter
            .type_annotation(self.ast)
            .map(|annotation| TypeSource::Type(annotation.type_annotation(self.ast)))
            .or_else(|| {
                parameter
                    .initializer(self.ast)
                    .map(|expr| self.local_value_source(expr))
            });
        self.collect_binding_pattern(parameter.pattern(self.ast).into(), source);
        let Some(identifier) = parameter.pattern(self.ast).as_binding_identifier(self.ast) else {
            return;
        };
        let Some(symbol) = self.binder.symbol_of(identifier.node_id()) else {
            return;
        };
        if let Some(source) = source {
            self.pending
                .type_sources
                .push(PendingType { symbol, source });
            self.types.value_sources.insert(symbol, source);
            self.record_source_owner(symbol, source);
        }
        if let Some(NodeKindData::TsParameterProperty(property)) = self.walk.parents.last().copied()
            && let Some(owner) = self.this_owner()
            && let Some(class) = owner.symbol_id()
        {
            self.types.classes_with_instance_members.insert(class);
            let name = self.ast.get_utf8(identifier.name(self.ast));
            self.types.members.insert(
                (owner, name),
                MemberFact {
                    span: identifier.span(self.ast),
                    symbol: Some(symbol),
                    kind: SymbolKind::Property,
                    modifiers: parameter_property_modifiers(self.ast, property),
                    source,
                    call_result: None,
                },
            );
        }
    }

    pub(super) fn collect_rest_parameter_facts(&mut self, parameter: FormalParameterRest) {
        let Some(identifier) = parameter.argument(self.ast).as_binding_identifier(self.ast) else {
            return;
        };
        let (Some(symbol), Some(annotation)) = (
            self.binder.symbol_of(identifier.node_id()),
            parameter.type_annotation(self.ast),
        ) else {
            return;
        };
        let source = TypeSource::Type(annotation.type_annotation(self.ast));
        self.pending
            .type_sources
            .push(PendingType { symbol, source });
        self.types.value_sources.insert(symbol, source);
        self.record_source_owner(symbol, source);
    }

    pub(super) fn collect_type_alias_facts(&mut self, declaration: TsTypeAliasDeclaration) {
        let Some(symbol) = self.binder.symbol_of(declaration.id(self.ast).node_id()) else {
            return;
        };
        let source = TypeSource::Type(declaration.type_annotation(self.ast));
        self.pending
            .type_sources
            .push(PendingType { symbol, source });
        self.types.type_sources.insert(symbol, source);
        self.collect_type_parameters(symbol, declaration.type_parameters(self.ast));
        self.record_source_owner(symbol, source);
    }

    pub(super) fn collect_interface_facts(&mut self, declaration: TsInterfaceDeclaration) {
        let Some(symbol) = self.binder.symbol_of(declaration.id(self.ast).node_id()) else {
            return;
        };
        let source = TypeSource::Signatures(declaration.body(self.ast).body(self.ast));
        self.pending
            .type_sources
            .push(PendingType { symbol, source });
        self.types.type_sources.insert(symbol, source);
        self.collect_type_parameters(symbol, declaration.type_parameters(self.ast));
        let owner = Owner::symbol(symbol, OwnerSide::Instance);
        for heritage in nodes(self.ast, declaration.extends(self.ast)) {
            let target = self.base_target(heritage.expression(self.ast));
            self.types.bases.entry(owner).or_default().push(BaseSource {
                target,
                type_arguments: heritage.type_arguments(self.ast),
                target_side: OwnerSide::Instance,
            });
        }
    }

    pub(super) fn collect_type_parameters(
        &mut self,
        owner: ast::SymbolId,
        declaration: Option<TsTypeParameterDeclaration>,
    ) {
        let Some(declaration) = declaration else {
            return;
        };
        let mut parameters = Vec::with_capacity(declaration.params(self.ast).len());
        parameters.extend(
            nodes(self.ast, declaration.params(self.ast))
                .filter_map(|parameter| self.binder.symbol_of(parameter.name(self.ast).node_id())),
        );
        self.types.type_parameters.insert(owner, parameters);
    }

    pub(super) fn collect_class_facts(&mut self, class: Class) {
        let mut owners = Vec::with_capacity(2);
        if let Some(symbol) = class
            .id(self.ast)
            .and_then(|identifier| self.binder.symbol_of(identifier.node_id()))
        {
            owners.push(symbol);
        }
        if let Some(symbol) = self
            .types
            .class_expression_owners
            .get(&span_key(class.span(self.ast)))
            .copied()
            && !owners.contains(&symbol)
        {
            owners.push(symbol);
        }
        let has_instance_members =
            !owners.is_empty() && class_has_instance_members(self.ast, class);
        let constructor = self.class_constructor_parameters(class);
        for symbol in owners {
            if has_instance_members {
                self.types.classes_with_instance_members.insert(symbol);
            }
            self.collect_type_parameters(symbol, class.type_parameters(self.ast));
            if let Some(constructor) = constructor {
                self.types
                    .contextual
                    .constructors
                    .insert(symbol, constructor);
            }
            let Some(super_class) = class.super_class(self.ast) else {
                continue;
            };
            let target = self.base_target(super_class);
            for target_side in [OwnerSide::Static, OwnerSide::Instance] {
                self.types
                    .bases
                    .entry(Owner::symbol(symbol, target_side))
                    .or_default()
                    .push(BaseSource {
                        target,
                        type_arguments: class.super_type_arguments(self.ast),
                        target_side,
                    });
            }
        }
    }

    pub(super) fn collect_function_type_parameters(&mut self, function: DeclaredFunction) {
        let Some(symbol) = function
            .id
            .and_then(|identifier| self.binder.symbol_of(identifier.node_id()))
        else {
            return;
        };
        let declaration_count = self
            .types
            .function_declaration_counts
            .get_or_insert_default(symbol);
        *declaration_count += 1;
        let declaration_count = *declaration_count;
        self.collect_type_parameters(symbol, function.type_parameters);
        let returns_function = function.return_type.is_some_and(|annotation| {
            matches!(
                self.ast.ts_type_data(annotation.type_annotation(self.ast)),
                TsTypeData::TsFunctionType(_)
            )
        });
        if declaration_count == 1 && returns_function {
            self.types.callable_result_annotations.insert(symbol);
        } else if !returns_function {
            self.types.callable_result_annotations.remove(&symbol);
        }
        if let Some(annotation) = function.return_type {
            self.types.function_results.insert(
                symbol,
                ResultSource::Type(annotation.type_annotation(self.ast)),
            );
        } else if declaration_count == 1
            && let Some(body) = function.body
        {
            self.types
                .function_results
                .insert(symbol, ResultSource::Body(body));
        }
        let is_generic = function
            .type_parameters
            .is_some_and(|parameters| !parameters.params(self.ast).is_empty());
        if declaration_count == 1 {
            self.types
                .function_parameters
                .insert(symbol, function.params);
        }
        if declaration_count > 1 {
            if is_generic || self.types.generic_functions.get(symbol).is_some() {
                self.types
                    .generic_functions
                    .insert(symbol, GenericFunctionFact::Rejected);
            }
            return;
        }
        if !is_generic {
            return;
        }
        let fact = self
            .direct_generic_signature(function)
            .map_or(GenericFunctionFact::Rejected, GenericFunctionFact::Eligible);
        self.types.generic_functions.insert(symbol, fact);
    }

    pub(super) fn direct_generic_signature(
        &self,
        function: DeclaredFunction,
    ) -> Option<DirectGenericSignature> {
        if !function.eligible || function.params.rest(self.ast).is_some() {
            return None;
        }
        let type_parameters = function.type_parameters?;
        let mut declared = Vec::with_capacity(type_parameters.params(self.ast).len());
        for parameter in nodes(self.ast, type_parameters.params(self.ast)) {
            if parameter.constraint(self.ast).is_some()
                || parameter.default(self.ast).is_some()
                || parameter.r#in(self.ast)
                || parameter.out(self.ast)
                || parameter.r#const(self.ast)
            {
                return None;
            }
            declared.push(self.binder.symbol_of(parameter.name(self.ast).node_id())?);
        }
        let declared_set: HashSet<_> = declared.iter().copied().collect();
        let mut parameters = Vec::with_capacity(function.params.items(self.ast).len());
        for item in nodes(self.ast, function.params.items(self.ast)) {
            let parameter = item.as_formal_parameter(self.ast)?;
            if parameter.optional(self.ast)
                || parameter.initializer(self.ast).is_some()
                || !parameter.decorators(self.ast).is_empty()
            {
                return None;
            }
            let annotation = parameter.type_annotation(self.ast)?;
            let parameter =
                self.direct_type_parameter(annotation.type_annotation(self.ast), &declared_set)?;
            parameters.push(parameter);
        }
        if parameters.len() != declared.len()
            || parameters.iter().copied().collect::<HashSet<_>>().len() != declared.len()
        {
            return None;
        }
        let result = ResultSource::Type(function.return_type?.type_annotation(self.ast));
        Some(DirectGenericSignature {
            declared_type_parameters: declared,
            parameter_type_parameters: parameters,
            result,
        })
    }

    pub(super) fn direct_type_parameter(
        &self,
        ty: TsType,
        declared: &HashSet<ast::SymbolId>,
    ) -> Option<ast::SymbolId> {
        let TsTypeData::TsTypeReference(reference) = self.ast.ts_type_data(ty) else {
            return None;
        };
        if reference.type_arguments(self.ast).is_some() {
            return None;
        }
        let TsTypeNameData::IdentifierReference(identifier) =
            self.ast.ts_type_name_data(reference.type_name(self.ast))
        else {
            return None;
        };
        let reference = self.binder.reference_of(identifier.node_id())?;
        let symbol = self.binder.reference(reference).resolution().symbol()?;
        declared.contains(&symbol).then_some(symbol)
    }

    pub(super) fn record_source_owner(&mut self, symbol: ast::SymbolId, source: TypeSource) {
        match source {
            TypeSource::Expr(expression) => {
                match self.ast.expr_data(inner_expression(self.ast, expression)) {
                    ExprData::Class(class) => {
                        self.types
                            .class_expression_owners
                            .insert(span_key(class.span(self.ast)), symbol);
                    }
                    ExprData::ObjectExpression(object) => {
                        self.types
                            .object_expression_owners
                            .insert(span_key(object.span(self.ast)), symbol);
                    }
                    _ => {}
                }
            }
            TypeSource::This(_)
            | TypeSource::Type(_)
            | TypeSource::Projection(_)
            | TypeSource::ContextualType(..)
            | TypeSource::Signatures(_) => {}
        }
    }

    pub(super) fn local_value_source(&self, expression: Expr) -> TypeSource {
        if matches!(
            self.ast.expr_data(inner_expression(self.ast, expression)),
            ExprData::ThisExpression(_)
        ) && let Some(owner) = self.this_owner()
        {
            TypeSource::This(owner)
        } else {
            TypeSource::Expr(expression)
        }
    }

    pub(super) fn collect_object_members(&mut self, object: ObjectExpression) {
        let key = span_key(object.span(self.ast));
        let anonymous = self.owner_id_for_object(key);
        let owner = Owner::anonymous(anonymous, OwnerSide::Object);
        let mut members = ObjectMembers::default();
        for (index, property) in nodes(self.ast, object.properties(self.ast)).enumerate() {
            let overlay = match self.ast.object_property_kind_data(property) {
                ObjectPropertyKindData::ObjectProperty(property) => {
                    if let Some(name) = static_name(self.ast, property.key(self.ast)) {
                        members.own.insert(name, index);
                        continue;
                    }
                    ObjectOverlay::Unknown
                }
                ObjectPropertyKindData::SpreadElement(spread) => {
                    ObjectOverlay::Spread(spread.argument(self.ast))
                }
            };
            members.overlays.push((index, overlay));
        }
        self.types.object_members.insert(owner, members);
    }

    pub(super) fn owner_id_for_object(&mut self, key: (u32, u32)) -> AnonymousOwnerId {
        if let Some(shape) = self.types.object_literal_owners.get(&key).copied() {
            return shape;
        }
        let shape = self.allocate_anonymous_owner();
        self.types.object_literal_owners.insert(key, shape);
        shape
    }

    pub(super) fn collect_type_literal_owner(&mut self, literal: TsTypeLiteral) {
        let key = span_key(literal.span(self.ast));
        if self.types.type_literal_owners.contains_key(&key) {
            return;
        }
        let shape = self.allocate_anonymous_owner();
        self.types.type_literal_owners.insert(key, shape);
    }

    pub(super) fn allocate_anonymous_owner(&mut self) -> AnonymousOwnerId {
        let shape = AnonymousOwnerId::from_index(self.types.next_anonymous_owner);
        self.types.next_anonymous_owner += 1;
        shape
    }
}

pub(super) fn class_has_instance_members(ast: &Ast<'_>, class: Class) -> bool {
    nodes(ast, class.body(ast).body(ast)).any(|element| match ast.class_element_data(element) {
        ClassElementData::MethodDefinition(method) => {
            if method.kind(ast) == MethodDefinitionKind::Constructor {
                nodes(ast, method.value(ast).params(ast).items(ast))
                    .any(|param| param.is_ts_parameter_property(ast))
            } else {
                !method.r#static(ast)
            }
        }
        ClassElementData::PropertyDefinition(property) => !property.r#static(ast),
        ClassElementData::TsMethodDefinition(method) => {
            method.kind(ast) != MethodDefinitionKind::Constructor && !method.r#static(ast)
        }
        ClassElementData::StaticBlock(_) | ClassElementData::TsIndexSignature(_) => false,
    })
}

pub(super) fn owner_for_type_source(
    ast: &Ast<'_>,
    symbol: ast::SymbolId,
    source: TypeSource,
) -> Option<Owner> {
    match source {
        TypeSource::Expr(expression) => match ast.expr_data(inner_expression(ast, expression)) {
            ExprData::Class(_) => Some(Owner::symbol(symbol, OwnerSide::Static)),
            ExprData::ObjectExpression(_) => Some(Owner::symbol(symbol, OwnerSide::Object)),
            _ => None,
        },
        // Type literals are keyed by their AST identity, including when nested
        // inside a union or intersection. Binding them to the containing alias
        // symbol would collapse otherwise independent constituents.
        TypeSource::This(owner) => Some(owner),
        TypeSource::Type(_) | TypeSource::Projection(_) | TypeSource::ContextualType(..) => None,
        TypeSource::Signatures(_) => Some(Owner::symbol(symbol, OwnerSide::Instance)),
    }
}
