//! Bind builtin identities and adapt declaration facts to local shape queries.

use std::borrow::Cow;

use swc_next_ecma_ast::{
    IdentifierReference, ReferenceId, Span, TsQualifiedName, TsQualifiedNameLeftData, TsTypeData,
    TsTypeName, TsTypeNameData, TsTypeParameterInstantiation, TsTypeReference,
};
use swc_next_ecma_semantic::ReferenceSpace;

use super::super::builtins::{
    Builtin, CallbackParameter, IteratorElement, MemberValue, ResultShape,
};
use super::super::facts::{SymbolKind, SymbolModifiers};
use super::super::type_view::{
    BuiltinArguments, ElementSource, Owner, OwnerIdentity, OwnerInstance, OwnerSide, Substitution,
    TupleSource, TypeSummary, TypeView,
};
use super::Analysis;
use super::calls::combine_return_types;
use super::classify::classify_type_summary;
use super::query::TypeQuery;
use super::state::{MemberFact, MemberResolution};

impl<'ast> Analysis<'_, 'ast> {
    pub(super) fn builtin_type_argument(
        &self,
        instance: &OwnerInstance,
        index: usize,
        query: &TypeQuery<'ast>,
    ) -> TypeView {
        match &instance.builtin_arguments {
            Some(BuiltinArguments::Declared(arguments)) => arguments
                .params(self.ast)
                .get_node(self.ast, index)
                .map_or(TypeView::Unknown, |ty| {
                    self.type_view_from_type(ty, &instance.substitution, query)
                }),
            Some(BuiltinArguments::Resolved(arguments)) => arguments
                .get(index)
                .map_or(TypeView::Unknown, |value| query.clone_view(value)),
            None => TypeView::Unknown,
        }
    }

    fn resolved_builtin_instance(builtin: Builtin, arguments: Vec<TypeView>) -> TypeView {
        let mut value = Self::builtin_instance(builtin, None, Vec::new());
        if let TypeView::Atomic(atomic) = &mut value
            && let Some(owner) = &mut atomic.owner
        {
            owner.builtin_arguments = Some(BuiltinArguments::Resolved(arguments));
        }
        value
    }

    pub(super) fn builtin_iteration_element(
        &self,
        instance: &OwnerInstance,
        query: &TypeQuery<'ast>,
    ) -> Option<TypeView> {
        if instance.owner.side != OwnerSide::Instance {
            return None;
        }
        match instance.owner.identity {
            OwnerIdentity::Builtin(Builtin::Map | Builtin::ReadonlyMap) => {
                Some(self.builtin_entry(instance, query))
            }
            OwnerIdentity::Builtin(
                Builtin::Set | Builtin::Iterable | Builtin::IterableIterator | Builtin::Iterator,
            ) => Some(self.builtin_type_argument(instance, 0, query)),
            _ => None,
        }
    }

    fn builtin_entry(&self, instance: &OwnerInstance, query: &TypeQuery<'ast>) -> TypeView {
        let key = self.builtin_type_argument(instance, 0, query);
        let value = if instance.owner.identity == OwnerIdentity::Builtin(Builtin::Set) {
            query.clone_view(&key)
        } else {
            self.builtin_type_argument(instance, 1, query)
        };
        TypeView::Tuple {
            source: TupleSource::Resolved(vec![key, value]),
            substitution: Vec::new(),
            readonly: false,
        }
    }

    pub(super) fn library_callback_parameter(
        &self,
        receiver: &TypeView,
        method: &str,
        argument: usize,
        parameter: usize,
        query: &TypeQuery<'ast>,
    ) -> Option<TypeView> {
        if !self.builtins_enabled || !query.spend() {
            return None;
        }
        match receiver {
            TypeView::Array { .. } | TypeView::Tuple { .. } => {
                match Builtin::Array.callback_parameter(method, argument, parameter)? {
                    CallbackParameter::Element => self.sequence_element(receiver, query),
                    CallbackParameter::Index => Some(self.intrinsic_instance(Builtin::Number)),
                    CallbackParameter::Receiver => Some(query.clone_view(receiver)),
                    CallbackParameter::TypeArgument(_) => None,
                }
            }
            TypeView::Constrained(value) => {
                self.library_callback_parameter(value, method, argument, parameter, query)
            }
            TypeView::Atomic(atomic) => {
                let instance = atomic.owner.as_ref()?;
                if instance.owner.side != OwnerSide::Instance {
                    return None;
                }
                let OwnerIdentity::Builtin(builtin) = instance.owner.identity else {
                    return None;
                };
                match builtin.callback_parameter(method, argument, parameter)? {
                    CallbackParameter::TypeArgument(index) => {
                        Some(self.builtin_type_argument(instance, index, query))
                    }
                    CallbackParameter::Receiver => Some(query.clone_view(receiver)),
                    _ => None,
                }
            }
            TypeView::Union(types) => {
                let values = types
                    .iter()
                    .filter(|value| !matches!(value, TypeView::Nullish))
                    .map(|value| {
                        self.library_callback_parameter(value, method, argument, parameter, query)
                    })
                    .collect::<Option<Vec<_>>>()?;
                Some(super::types::combine_result_types(values))
            }
            _ => None,
        }
    }

    pub(super) fn builtin_reference(&self, id: ReferenceId) -> Option<Builtin> {
        if !self.builtins_enabled {
            return None;
        }
        let reference = self.binder.reference(id);
        if reference.resolution().candidate().is_some() {
            return None;
        }
        let builtin = Builtin::named(self.ast.get_utf8(reference.name))?;
        match reference.flags.space {
            ReferenceSpace::Type if builtin.type_kind().is_some() => Some(builtin),
            ReferenceSpace::Namespace if builtin.is_namespace() => Some(builtin),
            ReferenceSpace::Value | ReferenceSpace::Typeof if builtin.has_value() => Some(builtin),
            _ => None,
        }
    }

    pub(super) fn builtin_identifier(&self, identifier: IdentifierReference) -> Option<Builtin> {
        self.builtin_reference(self.binder.reference_of(identifier.node_id())?)
    }

    pub(super) fn builtin_type_name(&self, name: TsTypeName) -> Option<Builtin> {
        match self.ast.ts_type_name_data(name) {
            TsTypeNameData::IdentifierReference(identifier) => self.builtin_identifier(identifier),
            TsTypeNameData::TsQualifiedName(name) => self.builtin_qualified_type_name(name),
        }
    }

    pub(super) fn builtin_qualified_type_name(&self, name: TsQualifiedName) -> Option<Builtin> {
        let (left, prefixes) = self.qualified_name_parts(name);
        let TsQualifiedNameLeftData::IdentifierReference(identifier) =
            self.ast.ts_qualified_name_left_data(left)
        else {
            return None;
        };
        let mut namespace = self.builtin_identifier(identifier)?;
        for prefix in prefixes.into_iter().rev() {
            namespace = namespace.namespace_member(self.ast.get_utf8(prefix.name(self.ast)))?;
            if !namespace.is_namespace() {
                return None;
            }
        }
        namespace
            .namespace_member(self.ast.get_utf8(name.right(self.ast).name(self.ast)))
            .filter(|member| member.type_kind().is_some())
    }

    pub(super) fn builtin_reference_kind(
        &self,
        builtin: Builtin,
        space: ReferenceSpace,
        called: bool,
    ) -> Option<SymbolKind> {
        if space == ReferenceSpace::Type {
            return builtin.type_kind();
        }
        builtin
            .value_kind()
            .map(|kind| classify_type_summary(kind, Self::builtin_value_shape(builtin), called))
    }

    fn builtin_value_shape(builtin: Builtin) -> TypeSummary {
        TypeSummary {
            callable: builtin.callable(),
            constructable: builtin.constructable(),
            has_properties: true,
            owner: Some(Owner {
                identity: OwnerIdentity::Builtin(builtin),
                side: if builtin.is_namespace() {
                    OwnerSide::Namespace
                } else if builtin.callable() || builtin.constructable() {
                    OwnerSide::Static
                } else {
                    OwnerSide::Instance
                },
            }),
        }
    }

    fn builtin_instance(
        builtin: Builtin,
        arguments: Option<TsTypeParameterInstantiation>,
        substitution: Substitution,
    ) -> TypeView {
        let mut value = TypeView::from_summary(
            TypeSummary {
                has_properties: true,
                owner: Some(Owner {
                    identity: OwnerIdentity::Builtin(builtin),
                    side: OwnerSide::Instance,
                }),
                ..TypeSummary::default()
            },
            Cow::Owned(substitution),
        );
        if let TypeView::Atomic(atomic) = &mut value
            && let Some(instance) = &mut atomic.owner
        {
            instance.builtin_arguments = arguments.map(BuiltinArguments::Declared);
        }
        value
    }

    pub(super) fn builtin_type_reference(
        &self,
        builtin: Builtin,
        reference: TsTypeReference,
        substitution: &Substitution,
        query: &TypeQuery<'ast>,
    ) -> TypeView {
        if builtin != Builtin::ReturnType {
            return self.builtin_instance_view(
                builtin,
                reference.type_arguments(self.ast),
                substitution,
                query,
            );
        }
        // Peel consecutive projections without growing the Rust call stack.
        let mut current = reference;
        let mut projections = 0;
        let argument = loop {
            if !query.spend() {
                return TypeView::Unknown;
            }
            projections += 1;
            let Some(argument) = current
                .type_arguments(self.ast)
                .and_then(|args| args.params(self.ast).get_node(self.ast, 0))
            else {
                return TypeView::Unknown;
            };
            let mut inner = argument;
            while let TsTypeData::TsParenthesizedType(node) = self.ast.ts_type_data(inner) {
                inner = node.type_annotation(self.ast);
            }
            if let TsTypeData::TsTypeReference(next) = self.ast.ts_type_data(inner)
                && self.builtin_type_name(next.type_name(self.ast)) == Some(Builtin::ReturnType)
            {
                current = next;
                continue;
            }
            break inner;
        };
        let mut value = self.type_view_from_type(argument, substitution, query);
        for _ in 0..projections {
            value = return_type(value).unwrap_or(TypeView::Unknown);
        }
        value
    }

    pub(super) fn builtin_instance_view(
        &self,
        builtin: Builtin,
        arguments: Option<TsTypeParameterInstantiation>,
        substitution: &Substitution,
        query: &TypeQuery<'ast>,
    ) -> TypeView {
        if matches!(builtin, Builtin::Array | Builtin::ReadonlyArray) {
            return TypeView::Array {
                element: arguments
                    .and_then(|args| args.params(self.ast).get_node(self.ast, 0))
                    .map(ElementSource::Annotation),
                substitution: query.clone_substitution(substitution),
                readonly: builtin == Builtin::ReadonlyArray,
            };
        }
        Self::builtin_instance(builtin, arguments, query.clone_substitution(substitution))
    }

    /// Intrinsic literals and keyword types use their global apparent type,
    /// independently of local bindings with the same constructor spelling.
    pub(super) fn intrinsic_instance(&self, builtin: Builtin) -> TypeView {
        if !self.builtins_enabled {
            return TypeView::Unknown;
        }
        Self::builtin_instance(builtin, None, Vec::new())
    }

    pub(super) fn builtin_value(builtin: Builtin) -> TypeView {
        Self::builtin_value_applied(builtin, None, Vec::new())
    }

    pub(super) fn builtin_value_applied(
        builtin: Builtin,
        arguments: Option<TsTypeParameterInstantiation>,
        substitution: Substitution,
    ) -> TypeView {
        let mut value =
            TypeView::from_summary(Self::builtin_value_shape(builtin), Cow::Owned(substitution));
        if let TypeView::Atomic(atomic) = &mut value
            && let Some(instance) = &mut atomic.owner
        {
            instance.builtin_arguments = arguments.map(BuiltinArguments::Declared);
        }
        // Preserve the constructor identity and its arguments until construction.
        value
    }

    pub(super) fn builtin_construct_result(
        &self,
        value: &TypeView,
        query: &TypeQuery<'ast>,
    ) -> Option<TypeView> {
        let TypeView::Atomic(atomic) = value else {
            return None;
        };
        let instance = atomic.owner.as_ref()?;
        let OwnerIdentity::Builtin(builtin) = instance.owner.identity else {
            return None;
        };
        if instance.owner.side != OwnerSide::Static || !builtin.constructable() {
            return None;
        }
        Some(
            self.builtin_instance_view(
                builtin,
                instance
                    .builtin_arguments
                    .as_ref()
                    .and_then(BuiltinArguments::declared),
                &instance.substitution,
                query,
            ),
        )
    }

    pub(super) fn builtin_call_result(
        &self,
        value: &TypeView,
        query: &TypeQuery<'ast>,
    ) -> Option<TypeView> {
        let TypeView::Atomic(atomic) = value else {
            return None;
        };
        let instance = atomic.owner.as_ref()?;
        let OwnerIdentity::Builtin(builtin) = instance.owner.identity else {
            return None;
        };
        if instance.owner.side != OwnerSide::Static || !builtin.callable() {
            return None;
        }
        Some(match builtin {
            Builtin::Array
            | Builtin::Error
            | Builtin::RegExp
            | Builtin::String
            | Builtin::Number
            | Builtin::BigInt
            | Builtin::Symbol => self.builtin_instance_view(
                builtin,
                instance
                    .builtin_arguments
                    .as_ref()
                    .and_then(BuiltinArguments::declared),
                &instance.substitution,
                query,
            ),
            // Object(value) returns any; predicate results do not establish members.
            _ => TypeView::Unknown,
        })
    }

    pub(super) fn builtin_sequence_member(
        &self,
        receiver: &TypeView,
        readonly: bool,
        name: &str,
        query: &TypeQuery<'ast>,
    ) -> Option<MemberResolution> {
        let builtin = if readonly {
            Builtin::ReadonlyArray
        } else {
            Builtin::Array
        };
        let mut member = self.builtin_member(
            &OwnerInstance {
                owner: Owner {
                    identity: OwnerIdentity::Builtin(builtin),
                    side: OwnerSide::Instance,
                },
                substitution: Vec::new(),
                builtin_arguments: None,
            },
            name,
            query,
        )?;
        let result = match builtin.instance_member(name)?.value {
            MemberValue::Callable(ResultShape::Receiver) => query.clone_view(receiver),
            MemberValue::Callable(ResultShape::Element) => TypeView::Union(vec![
                self.sequence_element(receiver, query)
                    .unwrap_or(TypeView::Unknown),
                TypeView::Nullish,
            ]),
            MemberValue::Callable(ResultShape::ElementArray) => match receiver {
                TypeView::Array { .. } => {
                    let mut result = query.clone_view(receiver);
                    if let TypeView::Array { readonly, .. } = &mut result {
                        *readonly = false;
                    }
                    result
                }
                _ => TypeView::Array {
                    element: self
                        .sequence_element(receiver, query)
                        .map(|value| ElementSource::Resolved(Box::new(value))),
                    substitution: Vec::new(),
                    readonly: false,
                },
            },
            _ => return Some(member),
        };
        member.value = TypeView::from_summary(TypeSummary::FUNCTION, Cow::Borrowed(&[]))
            .with_call_result(result);
        Some(member)
    }

    pub(super) fn builtin_member(
        &self,
        instance: &OwnerInstance,
        name: &str,
        query: &TypeQuery<'ast>,
    ) -> Option<MemberResolution> {
        if !self.builtins_enabled {
            return None;
        }
        let OwnerIdentity::Builtin(builtin) = instance.owner.identity else {
            return None;
        };
        let (kind, readonly, value) =
            if builtin == Builtin::GlobalThis && instance.owner.side == OwnerSide::Namespace {
                // Only an established globalThis identity exposes global library values.
                let target = builtin
                    .namespace_member(name)
                    .filter(|builtin| builtin.has_value())?;
                (target.value_kind()?, false, Self::builtin_value(target))
            } else {
                let member = match instance.owner.side {
                    OwnerSide::Static | OwnerSide::Namespace => builtin.static_member(name),
                    OwnerSide::Instance => builtin.instance_member(name),
                    _ => None,
                }?;
                let value = match member.value {
                    MemberValue::Unknown => TypeView::Unknown,
                    MemberValue::Number => self.intrinsic_instance(Builtin::Number),
                    MemberValue::IteratorValue => super::types::combine_result_types(vec![
                        self.builtin_type_argument(instance, 0, query),
                        self.builtin_type_argument(instance, 1, query),
                    ]),
                    MemberValue::Instance => {
                        self.builtin_instance_view(builtin, None, &Vec::new(), query)
                    }
                    MemberValue::Callable(result) => {
                        let result = match result {
                            ResultShape::Iterator(element) => {
                                let element = match element {
                                    IteratorElement::Keys => {
                                        self.builtin_type_argument(instance, 0, query)
                                    }
                                    IteratorElement::Values => self.builtin_type_argument(
                                        instance,
                                        usize::from(builtin != Builtin::Set),
                                        query,
                                    ),
                                    IteratorElement::Entries => self.builtin_entry(instance, query),
                                };
                                Self::resolved_builtin_instance(
                                    Builtin::IterableIterator,
                                    vec![element, TypeView::Nullish],
                                )
                            }
                            ResultShape::IteratorResult => Self::resolved_builtin_instance(
                                Builtin::IteratorResult,
                                vec![
                                    self.builtin_type_argument(instance, 0, query),
                                    self.builtin_type_argument(instance, 1, query),
                                ],
                            ),
                            ResultShape::Unknown
                            | ResultShape::Receiver
                            | ResultShape::Element
                            | ResultShape::ElementArray => TypeView::Unknown,
                            ResultShape::Array | ResultShape::CallbackArray { .. } => {
                                self.builtin_instance_view(Builtin::Array, None, &Vec::new(), query)
                            }
                            ResultShape::Instance(builtin) => {
                                self.builtin_instance_view(builtin, None, &Vec::new(), query)
                            }
                            ResultShape::TypeArgument { index, nullable } => {
                                let value = self.builtin_type_argument(instance, index, query);
                                if nullable {
                                    TypeView::Union(vec![value, TypeView::Nullish])
                                } else {
                                    value
                                }
                            }
                        };
                        TypeView::from_summary(TypeSummary::FUNCTION, Cow::Borrowed(&[]))
                            .with_call_result(result)
                    }
                };
                (member.kind, member.readonly, value)
            };
        let mut modifiers = SymbolModifiers::DEFAULT_LIBRARY;
        if readonly {
            modifiers |= SymbolModifiers::READONLY;
        }
        Some(MemberResolution {
            fact: Some(MemberFact {
                span: Span::new(0, 0),
                symbol: None,
                kind,
                modifiers,
                source: None,
                call_result: None,
            }),
            value,
        })
    }
}

/// ReturnType distributes over unions; an overload set uses its final signature.
/// This projects retained signature results without testing assignability.
fn return_type(value: TypeView) -> Option<TypeView> {
    match value {
        TypeView::Constrained(value) => return_type(*value),
        TypeView::Atomic(mut atomic) if atomic.callable => {
            Some(atomic.call_results.pop().unwrap_or(TypeView::Unknown))
        }
        TypeView::Union(types) => Some(combine_return_types(
            types
                .into_iter()
                .map(|ty| return_type(ty).unwrap_or(TypeView::Unknown))
                .collect(),
        )),
        TypeView::Intersection(types) => types.into_iter().rev().find_map(return_type),
        _ => None,
    }
}
