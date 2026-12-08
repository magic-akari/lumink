//! The type information needed to classify call targets and member names.

use std::borrow::Cow;

use super::builtins::Builtin;

use swc_next_ecma_ast::{
    ArrayExpression, Expr, SymbolId, TsMappedType, TsTupleType, TsType,
    TsTypeParameterInstantiation,
};

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(crate) struct PropertyKeyId(pub(crate) usize);

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(crate) struct AnonymousOwnerId(usize);

impl AnonymousOwnerId {
    pub(crate) const fn from_index(index: usize) -> Self {
        Self(index)
    }
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(crate) enum OwnerIdentity {
    Symbol(SymbolId),
    Anonymous(AnonymousOwnerId),
    Builtin(Builtin),
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(crate) struct Owner {
    pub(crate) identity: OwnerIdentity,
    pub(crate) side: OwnerSide,
}

impl Owner {
    pub(crate) const fn symbol(symbol: SymbolId, side: OwnerSide) -> Self {
        Self {
            identity: OwnerIdentity::Symbol(symbol),
            side,
        }
    }

    pub(crate) const fn anonymous(shape: AnonymousOwnerId, side: OwnerSide) -> Self {
        Self {
            identity: OwnerIdentity::Anonymous(shape),
            side,
        }
    }

    pub(crate) const fn symbol_id(self) -> Option<SymbolId> {
        match self.identity {
            OwnerIdentity::Symbol(symbol) => Some(symbol),
            OwnerIdentity::Anonymous(_) | OwnerIdentity::Builtin(_) => None,
        }
    }

    pub(crate) const fn with_side(self, side: OwnerSide) -> Self {
        Self { side, ..self }
    }
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(crate) enum OwnerSide {
    Namespace,
    Static,
    Instance,
    Object,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct TypeSummary {
    pub(crate) callable: bool,
    pub(crate) constructable: bool,
    pub(crate) has_properties: bool,
    pub(crate) owner: Option<Owner>,
}

impl TypeSummary {
    pub(crate) const FUNCTION: Self = Self {
        callable: true,
        constructable: false,
        has_properties: false,
        owner: None,
    };

    pub(crate) const CLASS: Self = Self {
        callable: false,
        constructable: true,
        has_properties: true,
        owner: None,
    };

    pub(crate) fn union(self, other: Self) -> Self {
        Self {
            callable: self.callable || other.callable,
            constructable: self.constructable || other.constructable,
            has_properties: self.has_properties || other.has_properties,
            owner: (self.owner == other.owner).then_some(self.owner).flatten(),
        }
    }
}

pub(crate) type Substitution = Vec<(SymbolId, TypeView)>;

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub(crate) enum BuiltinArguments {
    Declared(TsTypeParameterInstantiation),
    Resolved(Vec<TypeView>),
}

impl BuiltinArguments {
    pub(crate) fn declared(&self) -> Option<TsTypeParameterInstantiation> {
        match self {
            Self::Declared(arguments) => Some(*arguments),
            Self::Resolved(_) => None,
        }
    }
}

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub(crate) struct OwnerInstance {
    pub(crate) owner: Owner,
    pub(crate) substitution: Substitution,
    /// Library parameter slots retain annotations or resolved values, never binder IDs.
    pub(crate) builtin_arguments: Option<BuiltinArguments>,
}

impl OwnerInstance {
    pub(crate) fn fits_lookup_budget(&self, remaining: &mut usize) -> bool {
        self.substitution
            .iter()
            .all(|(_, argument)| argument.fits_lookup_budget(remaining))
            && match &self.builtin_arguments {
                Some(BuiltinArguments::Resolved(arguments)) => arguments
                    .iter()
                    .all(|argument| argument.fits_lookup_budget(remaining)),
                _ => true,
            }
    }
}

#[derive(Clone, Debug, Default, Eq, Hash, PartialEq)]
pub(crate) struct AtomicType {
    pub(crate) callable: bool,
    pub(crate) constructable: bool,
    pub(crate) has_properties: bool,
    pub(crate) owner: Option<Box<OwnerInstance>>,
    /// Declared or locally inferred results for call signatures.
    ///
    /// Keeping these on the atomic view lets the highlighting checker follow
    /// `factory().member` without modelling argument compatibility or overload
    /// selection.
    pub(crate) call_results: Vec<TypeView>,
    /// Declared results for construct signatures.
    pub(crate) construct_results: Vec<TypeView>,
}

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub(crate) enum TupleSource {
    Annotation(TsTupleType),
    Resolved(Vec<TypeView>),
}

/// Keep source elements lazy so an array's own members do not force its contents.
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub(crate) enum ElementSource {
    Annotation(TsType),
    Literal(ArrayExpression, Option<Owner>),
    Resolved(Box<TypeView>),
}

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub(crate) enum TypeView {
    Unknown,
    Nullish,
    Constrained(Box<TypeView>),
    Atomic(AtomicType),
    Array {
        /// None is a known array whose element type has not been established.
        element: Option<ElementSource>,
        substitution: Substitution,
        readonly: bool,
    },
    Tuple {
        source: TupleSource,
        substitution: Substitution,
        readonly: bool,
    },
    Mapped(TsMappedType, Substitution),
    PropertyKey(PropertyKeyId),
    Union(Vec<TypeView>),
    Intersection(Vec<TypeView>),
}

impl TypeView {
    // Generic bases can repeatedly embed their arguments in larger types.
    // Bound the work before cloning or hashing such an instance as a key.
    pub(super) fn fits_lookup_budget(&self, remaining: &mut usize) -> bool {
        let Some(next) = remaining.checked_sub(1) else {
            return false;
        };
        *remaining = next;
        match self {
            Self::Unknown | Self::Nullish | Self::PropertyKey(_) => true,
            Self::Constrained(value) => value.fits_lookup_budget(remaining),
            Self::Array {
                element,
                substitution,
                ..
            } => {
                element.as_ref().is_none_or(|element| match element {
                    ElementSource::Resolved(value) => value.fits_lookup_budget(remaining),
                    _ => true,
                }) && substitution
                    .iter()
                    .all(|(_, value)| value.fits_lookup_budget(remaining))
            }
            Self::Tuple {
                source,
                substitution,
                ..
            } => {
                let fits = match source {
                    TupleSource::Resolved(elements) => elements
                        .iter()
                        .all(|element| element.fits_lookup_budget(remaining)),
                    TupleSource::Annotation(_) => true,
                };
                fits && substitution
                    .iter()
                    .all(|(_, value)| value.fits_lookup_budget(remaining))
            }
            Self::Mapped(_, substitution) => substitution
                .iter()
                .all(|(_, value)| value.fits_lookup_budget(remaining)),
            Self::Atomic(atomic) => {
                atomic
                    .owner
                    .as_ref()
                    .is_none_or(|owner| owner.fits_lookup_budget(remaining))
                    && atomic
                        .call_results
                        .iter()
                        .chain(&atomic.construct_results)
                        .all(|result| result.fits_lookup_budget(remaining))
            }
            Self::Union(types) | Self::Intersection(types) => {
                types.iter().all(|ty| ty.fits_lookup_budget(remaining))
            }
        }
    }

    pub(crate) fn from_summary(
        shape: TypeSummary,
        substitution: Cow<'_, [(SymbolId, Self)]>,
    ) -> Self {
        let owner = shape.owner.map(|owner| {
            Box::new(OwnerInstance {
                owner,
                substitution: substitution.into_owned(),
                builtin_arguments: None,
            })
        });
        Self::Atomic(AtomicType {
            callable: shape.callable,
            constructable: shape.constructable,
            has_properties: shape.has_properties,
            owner,
            call_results: Vec::new(),
            construct_results: Vec::new(),
        })
    }

    pub(crate) fn with_call_result(mut self, result: Self) -> Self {
        if let Self::Atomic(atomic) = &mut self {
            atomic.call_results.push(result);
        }
        self
    }

    pub(crate) fn with_construct_result(mut self, result: Self) -> Self {
        if let Self::Atomic(atomic) = &mut self {
            atomic.construct_results.push(result);
        }
        self
    }

    pub(crate) fn with_owner_side(mut self, side: OwnerSide) -> Self {
        self.for_each_atomic_mut(&mut |atomic| {
            if let Some(instance) = &mut atomic.owner {
                instance.owner.side = side;
            }
        });
        self
    }

    fn for_each_atomic_mut(&mut self, callback: &mut impl FnMut(&mut AtomicType)) {
        match self {
            Self::Unknown
            | Self::Nullish
            | Self::Tuple { .. }
            | Self::Array { .. }
            | Self::Mapped(..)
            | Self::PropertyKey(_) => {}
            Self::Atomic(atomic) => callback(atomic),
            Self::Constrained(value) => value.for_each_atomic_mut(callback),
            Self::Union(types) | Self::Intersection(types) => {
                for ty in types {
                    ty.for_each_atomic_mut(callback);
                }
            }
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) enum BaseTarget {
    Symbol(SymbolId),
    Builtin(Builtin),
    Qualified(Expr),
    Unresolved,
}

#[derive(Clone, Copy)]
pub(crate) struct BaseSource {
    pub(crate) target: BaseTarget,
    pub(crate) type_arguments: Option<TsTypeParameterInstantiation>,
    pub(crate) target_side: OwnerSide,
}
