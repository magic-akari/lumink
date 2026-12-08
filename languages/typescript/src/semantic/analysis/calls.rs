//! Resolve call signatures, constructor instantiation, and function results.

use super::super::builtins::{Builtin, MemberValue, ResultShape};
use super::super::type_view::{
    ElementSource, Owner, OwnerSide, Substitution, TypeSummary, TypeView,
};
use super::Analysis;
use super::ast_helpers::{inner_expression, nodes};
use super::query::{SIGNATURE_RESULT_WORK, TypeQuery};
use super::state::{GenericFunctionFact, GenericInference, MemberStep, ResultSource};
use super::types::{combine_result_types, type_view_contains_unknown};
use std::borrow::Cow;
use swc_next_ecma_ast::{self as ast, Ast, CallExpression, ExprData, Function, NewExpression};

impl<'ast> Analysis<'_, 'ast> {
    pub(super) fn call_expression_type(
        &self,
        call: CallExpression,
        this_owner: Option<Owner>,
        substitution: &Substitution,
        query: &TypeQuery<'ast>,
    ) -> TypeView {
        if let Some(result) = self.array_callback_result(call, this_owner, substitution, query) {
            return result;
        }
        match self.infer_generic_call(call, this_owner, substitution, query) {
            GenericInference::Resolved(result) => result,
            GenericInference::Rejected => call
                .callee(self.ast)
                .as_identifier_reference(self.ast)
                .and_then(|callee| self.identifier_symbol(callee))
                .map_or(TypeView::Unknown, |symbol| {
                    self.independent_call_result(symbol, substitution, query)
                }),
            GenericInference::NotApplicable => {
                let callee = self.expression_type_with_substitution(
                    call.callee(self.ast),
                    this_owner,
                    substitution,
                    query,
                );
                self.signature_result(callee, SignatureKind::Call, query)
            }
        }
    }

    /// Instantiate the selected library signature using its callback result.
    /// Receiver identity is required; a user method with the same name is unrelated.
    fn array_callback_result(
        &self,
        call: CallExpression,
        this_owner: Option<Owner>,
        substitution: &Substitution,
        query: &TypeQuery<'ast>,
    ) -> Option<TypeView> {
        if !self.builtins_enabled {
            return None;
        }
        let member =
            inner_expression(self.ast, call.callee(self.ast)).as_member_expression(self.ast)?;
        let MemberStep::Named(name) = self.member_step(member)? else {
            return None;
        };
        let method = self.ast.get_utf8(name.name(self.ast));
        let MemberValue::Callable(ResultShape::CallbackArray {
            argument,
            type_parameter,
        }) = Builtin::Array.instance_member(method)?.value
        else {
            return None;
        };
        let receiver = self.expression_type_with_substitution(
            member.object(self.ast),
            this_owner,
            substitution,
            query,
        );
        if !is_array_receiver(&receiver) {
            return None;
        }
        let result = if let Some(ty) = call.type_arguments(self.ast).and_then(|arguments| {
            arguments
                .params(self.ast)
                .get_node(self.ast, type_parameter)
        }) {
            self.type_view_from_type(ty, substitution, query)
        } else {
            let argument = call
                .arguments(self.ast)
                .get_node(self.ast, argument)?
                .as_expr(self.ast)?;
            let callback =
                self.expression_type_with_substitution(argument, this_owner, substitution, query);
            self.signature_result(callback, SignatureKind::Call, query)
        };
        Some(TypeView::Array {
            element: Some(ElementSource::Resolved(Box::new(result))),
            substitution: Vec::new(),
            readonly: false,
        })
    }

    fn independent_call_result(
        &self,
        symbol: ast::SymbolId,
        substitution: &Substitution,
        query: &TypeQuery<'ast>,
    ) -> TypeView {
        if self.types.callable_result_annotations.contains(&symbol) {
            return TypeView::from_summary(TypeSummary::FUNCTION, Cow::Borrowed(&[]));
        }
        if self.types.function_declaration_counts.get(symbol) != Some(&1) {
            return TypeView::Unknown;
        }
        // Unsupported generic argument inference does not erase facts that
        // hold for every instantiation. Substitute Unknown explicitly, so
        // parameter constraints/defaults cannot stand in for inferred arguments.
        let count = self.types.type_parameters.get(symbol).map_or(0, Vec::len);
        let arguments = vec![TypeView::Unknown; count];
        let callee = self.value_space_view(symbol, &arguments, substitution, query);
        self.signature_result(callee, SignatureKind::Call, query)
    }

    pub(super) fn new_expression_type(
        &self,
        expression: NewExpression,
        this_owner: Option<Owner>,
        substitution: &Substitution,
        query: &TypeQuery<'ast>,
    ) -> TypeView {
        let callee = self.expression_type_with_substitution(
            expression.callee(self.ast),
            this_owner,
            substitution,
            query,
        );
        let callee = self.instantiate_constructor(
            callee,
            expression.type_arguments(self.ast),
            substitution,
            query,
        );
        self.signature_result(callee, SignatureKind::Construct, query)
    }

    fn instantiate_constructor(
        &self,
        callee: TypeView,
        arguments: Option<ast::TsTypeParameterInstantiation>,
        substitution: &Substitution,
        query: &TypeQuery<'ast>,
    ) -> TypeView {
        let Some(arguments) = arguments else {
            return callee;
        };
        if !query.spend() {
            return TypeView::Unknown;
        }
        match callee {
            TypeView::Atomic(atomic) => {
                if let Some(instance) = &atomic.owner
                    && instance.owner.side == OwnerSide::Static
                {
                    match instance.owner.identity {
                        super::super::type_view::OwnerIdentity::Symbol(symbol) => {
                            let arguments =
                                self.resolve_type_arguments(Some(arguments), substitution, query);
                            return self.value_space_view(
                                symbol,
                                &arguments,
                                &instance.substitution,
                                query,
                            );
                        }
                        super::super::type_view::OwnerIdentity::Builtin(builtin) => {
                            return Self::builtin_value_applied(
                                builtin,
                                Some(arguments),
                                query.clone_substitution(substitution),
                            );
                        }
                        super::super::type_view::OwnerIdentity::Anonymous(_) => {}
                    }
                }
                TypeView::Atomic(atomic)
            }
            TypeView::Union(types) => TypeView::Union(
                types
                    .into_iter()
                    .map(|ty| {
                        self.instantiate_constructor(ty, Some(arguments), substitution, query)
                    })
                    .collect(),
            ),
            TypeView::Intersection(types) => TypeView::Intersection(
                types
                    .into_iter()
                    .map(|ty| {
                        self.instantiate_constructor(ty, Some(arguments), substitution, query)
                    })
                    .collect(),
            ),
            _ => callee,
        }
    }

    pub(super) fn infer_generic_call(
        &self,
        call: CallExpression,
        this_owner: Option<Owner>,
        outer: &Substitution,
        query: &TypeQuery<'ast>,
    ) -> GenericInference {
        if !query.spend() {
            return GenericInference::Rejected;
        }
        let ExprData::IdentifierReference(callee) = self.ast.expr_data(call.callee(self.ast))
        else {
            return GenericInference::NotApplicable;
        };
        let Some(symbol) = self
            .binder
            .reference_of(callee.node_id())
            .and_then(|reference| self.binder.reference(reference).resolution().symbol())
        else {
            return GenericInference::NotApplicable;
        };
        let Some(fact) = self.types.generic_functions.get(symbol) else {
            return GenericInference::NotApplicable;
        };
        let GenericFunctionFact::Eligible(signature) = fact else {
            return GenericInference::Rejected;
        };
        if call.type_arguments(self.ast).is_some()
            || call.arguments(self.ast).len() != signature.parameter_type_parameters.len()
        {
            return GenericInference::Rejected;
        }

        let mut substitution = outer.clone();
        for (argument, parameter) in
            nodes(self.ast, call.arguments(self.ast)).zip(&signature.parameter_type_parameters)
        {
            let Some(argument) = argument.as_expr(self.ast) else {
                return GenericInference::Rejected;
            };
            let candidate =
                self.expression_type_with_substitution(argument, this_owner, outer, query);
            if type_view_contains_unknown(&candidate) {
                return GenericInference::Rejected;
            }
            substitution.push((*parameter, candidate));
        }
        if substitution.len() - outer.len() != signature.declared_type_parameters.len() {
            return GenericInference::Rejected;
        }

        let result =
            self.type_view_from_result_source(signature.result, this_owner, &substitution, query);
        if type_view_contains_unknown(&result) {
            GenericInference::Rejected
        } else {
            GenericInference::Resolved(result)
        }
    }

    pub(super) fn callable_type(
        &self,
        result: Option<ResultSource>,
        this_owner: Option<Owner>,
        substitution: &Substitution,
        query: &TypeQuery<'ast>,
    ) -> TypeView {
        let callable = TypeView::from_summary(TypeSummary::FUNCTION, Cow::Borrowed(substitution));
        let Some(result) = result else {
            return callable;
        };
        let result = self.type_view_from_result_source(result, this_owner, substitution, query);
        callable.with_call_result(result)
    }

    pub(super) fn type_view_from_result_source(
        &self,
        source: ResultSource,
        this_owner: Option<Owner>,
        substitution: &Substitution,
        query: &TypeQuery<'ast>,
    ) -> TypeView {
        if !query.spend_units(SIGNATURE_RESULT_WORK) {
            return TypeView::Unknown;
        }
        match source {
            ResultSource::Type(ty) => self.type_view_from_type(ty, substitution, query),
            ResultSource::Expr(expression) => {
                self.expression_type_with_substitution(expression, this_owner, substitution, query)
            }
            ResultSource::Body(body) => {
                let Some(returns) = self.types.body_returns.get(&body.node_id()) else {
                    return TypeView::Unknown;
                };
                let mut results = Vec::with_capacity(returns.len());
                for expression in returns {
                    results.push(expression.map_or(TypeView::Nullish, |expression| {
                        self.expression_type_with_substitution(
                            expression,
                            this_owner,
                            substitution,
                            query,
                        )
                    }));
                }
                combine_return_types(results)
            }
        }
    }
}

fn is_array_receiver(value: &TypeView) -> bool {
    let mut pending = vec![value];
    let mut found = false;
    while let Some(value) = pending.pop() {
        match value {
            TypeView::Array { .. } | TypeView::Tuple { .. } => found = true,
            TypeView::Constrained(value) => pending.push(value),
            TypeView::Union(types) => pending.extend(types.iter()),
            TypeView::Nullish => {}
            _ => return false,
        }
    }
    found
}

// Return alternatives form a union, not an intersection. Unknown alternatives
// must not establish callability or members. Flattening keeps branch depth out
// of subsequent queries; nested functions are isolated during AST collection.
pub(super) fn combine_return_types(mut pending: Vec<TypeView>) -> TypeView {
    let mut results = Vec::new();
    while let Some(result) = pending.pop() {
        match result {
            TypeView::Unknown => return TypeView::Unknown,
            TypeView::Union(types) => pending.extend(types),
            TypeView::Nullish => {}
            result => results.push(result),
        }
    }
    if results.is_empty() {
        TypeView::Nullish
    } else {
        combine_result_types(results)
    }
}

pub(super) fn function_result_source(ast: &Ast<'_>, function: Function) -> Option<ResultSource> {
    function
        .return_type(ast)
        .map(|annotation| ResultSource::Type(annotation.type_annotation(ast)))
        .or_else(|| {
            (!function.r#async(ast) && !function.generator(ast))
                .then(|| ResultSource::Body(function.body(ast)))
        })
}

#[derive(Clone, Copy)]
pub(super) enum SignatureKind {
    Call,
    Construct,
}

impl<'ast> Analysis<'_, 'ast> {
    fn signature_result(
        &self,
        ty: TypeView,
        kind: SignatureKind,
        query: &TypeQuery<'ast>,
    ) -> TypeView {
        let library_result = match kind {
            SignatureKind::Call => self.builtin_call_result(&ty, query),
            SignatureKind::Construct => self.builtin_construct_result(&ty, query),
        };
        if let Some(result) = library_result {
            return result;
        }
        match ty {
            TypeView::Constrained(value) => self.signature_result(*value, kind, query),
            TypeView::Atomic(mut atomic) => match kind {
                SignatureKind::Call => {
                    if !atomic.callable {
                        return TypeView::Unknown;
                    }
                    combine_result_types(atomic.call_results)
                }
                SignatureKind::Construct => {
                    if !atomic.constructable {
                        return TypeView::Unknown;
                    }
                    if !atomic.construct_results.is_empty() {
                        return combine_result_types(atomic.construct_results);
                    }
                    let Some(instance) = &mut atomic.owner else {
                        return TypeView::Unknown;
                    };
                    if instance.owner.side != OwnerSide::Static {
                        return TypeView::Unknown;
                    }
                    instance.owner.side = OwnerSide::Instance;
                    atomic.callable = false;
                    atomic.constructable = false;
                    atomic.call_results.clear();
                    TypeView::Atomic(atomic)
                }
            },
            TypeView::Union(types) => TypeView::Union(self.signature_results(types, kind, query)),
            TypeView::Intersection(types) => {
                TypeView::Intersection(self.signature_results(types, kind, query))
            }
            TypeView::Unknown
            | TypeView::Nullish
            | TypeView::Tuple { .. }
            | TypeView::Array { .. }
            | TypeView::Mapped(..)
            | TypeView::PropertyKey(_) => TypeView::Unknown,
        }
    }

    fn signature_results(
        &self,
        mut types: Vec<TypeView>,
        kind: SignatureKind,
        query: &TypeQuery<'ast>,
    ) -> Vec<TypeView> {
        for ty in &mut types {
            let input = std::mem::replace(ty, TypeView::Unknown);
            *ty = self.signature_result(input, kind, query);
        }
        types
    }
}
