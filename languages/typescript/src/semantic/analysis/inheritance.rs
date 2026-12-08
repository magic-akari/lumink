//! On-demand queries over the base types of a single parsed document.

use super::super::type_view::{
    AtomicType, BaseSource, BaseTarget, Owner, OwnerIdentity, OwnerInstance, OwnerSide,
    Substitution, TypeSummary, TypeView,
};
use super::Analysis;
use super::ast_helpers::inner_expression;
use super::members::combine_member_resolutions;
use super::query::{QueryKey, TypeQuery};
use super::state::{MemberLookup, MemberResolution};
use std::collections::{HashMap, HashSet};
use swc_next_ecma_ast::{Expr, ExprData};

// Heritage traversal has its own budget. It does not consume the work allowed
// for expanding a type expression or evaluating a member value.
const MAX_ACTIVE_BASES: usize = 128;
const MAX_BASE_VISITS: usize = 4_096;
const MAX_KEY_NODES: usize = 256;

struct Resolution<T> {
    value: T,
    complete: bool,
}

impl<T> Resolution<T> {
    fn known(value: T) -> Self {
        Self {
            value,
            complete: true,
        }
    }
}

impl<T: Default> Resolution<T> {
    fn unresolved() -> Self {
        Self {
            value: T::default(),
            complete: false,
        }
    }
}

struct Query<T> {
    active: HashSet<Owner>,
    completed: HashMap<OwnerInstance, T>,
    remaining: usize,
}

impl<T: Clone + Default> Query<T> {
    fn new() -> Self {
        Self {
            active: HashSet::new(),
            completed: HashMap::new(),
            remaining: MAX_BASE_VISITS,
        }
    }

    fn visit(
        &mut self,
        instance: &OwnerInstance,
        resolve: impl FnOnce(&mut Self) -> Resolution<T>,
    ) -> Resolution<T> {
        // A repeated declaration on the active path is cyclic even if it
        // supplies new type arguments. Completed answers depend on the full
        // instance, including its substitutions and its static/instance side.
        let mut key_budget = MAX_KEY_NODES;
        if self.active.contains(&instance.owner) || !instance.fits_lookup_budget(&mut key_budget) {
            return Resolution::unresolved();
        }
        if let Some(value) = self.completed.get(instance) {
            return Resolution::known(value.clone());
        }
        if self.remaining == 0 || self.active.len() >= MAX_ACTIVE_BASES {
            return Resolution::unresolved();
        }
        self.remaining -= 1;
        self.active.insert(instance.owner);
        let result = resolve(self);
        self.active.remove(&instance.owner);
        if result.complete {
            self.completed
                .insert(instance.clone(), result.value.clone());
        }
        result
    }
}

type MemberAnswer = Resolution<Option<MemberResolution>>;

impl<'ast> Analysis<'_, 'ast> {
    pub(super) fn base_target(&self, expression: Expr) -> BaseTarget {
        match self.ast.expr_data(inner_expression(self.ast, expression)) {
            ExprData::IdentifierReference(identifier) => self
                .binder
                .reference_of(identifier.node_id())
                .and_then(|reference| self.binder.reference(reference).resolution().symbol())
                .map_or_else(
                    || {
                        self.builtin_identifier(identifier)
                            .map_or(BaseTarget::Unresolved, BaseTarget::Builtin)
                    },
                    BaseTarget::Symbol,
                ),
            ExprData::MemberExpression(_) => BaseTarget::Qualified(expression),
            _ => BaseTarget::Unresolved,
        }
    }

    pub(super) fn resolve_base(
        &self,
        base: BaseSource,
        substitution: &Substitution,
        type_query: &TypeQuery<'ast>,
    ) -> TypeView {
        let symbol = match base.target {
            BaseTarget::Builtin(builtin) => {
                return if base.target_side == OwnerSide::Instance {
                    self.builtin_instance_view(
                        builtin,
                        base.type_arguments,
                        substitution,
                        type_query,
                    )
                } else {
                    Self::builtin_value_applied(
                        builtin,
                        base.type_arguments,
                        type_query.clone_substitution(substitution),
                    )
                };
            }
            BaseTarget::Symbol(symbol) => symbol,
            BaseTarget::Qualified(expression) => {
                let Some(symbol) =
                    self.symbol_from_expression(expression, substitution, type_query)
                else {
                    return TypeView::Unknown;
                };
                symbol
            }
            BaseTarget::Unresolved => return TypeView::Unknown,
        };
        let arguments = base.type_arguments.map_or_else(Vec::new, |arguments| {
            arguments
                .params(self.ast)
                .iter()
                .map(|index| {
                    self.type_view_from_type(
                        self.ast.get_node_in_sub_range(index),
                        substitution,
                        type_query,
                    )
                })
                .collect()
        });
        if base.target_side == OwnerSide::Instance {
            self.type_space_view(symbol, &arguments, substitution, type_query)
        } else {
            self.value_space_view(symbol, &arguments, substitution, type_query)
                .with_owner_side(base.target_side)
        }
    }

    pub(super) fn type_summary(&self, ty: &TypeView) -> TypeSummary {
        let result = self.summarize(ty, false, &mut Query::new());
        let mut shape = result.value;
        // Unknown bases cannot establish that a callable has no properties.
        shape.has_properties |= !result.complete;
        shape
    }

    fn summarize(
        &self,
        ty: &TypeView,
        in_heritage: bool,
        query: &mut Query<TypeSummary>,
    ) -> Resolution<TypeSummary> {
        match ty {
            TypeView::Constrained(value) => self.summarize(value, in_heritage, query),
            TypeView::Unknown | TypeView::Nullish | TypeView::PropertyKey(_) if in_heritage => {
                Resolution::unresolved()
            }
            TypeView::Unknown | TypeView::Nullish | TypeView::PropertyKey(_) => {
                Resolution::known(TypeSummary::default())
            }
            TypeView::Tuple { .. } | TypeView::Array { .. } | TypeView::Mapped(..)
                if in_heritage =>
            {
                Resolution::unresolved()
            }
            TypeView::Tuple { .. } | TypeView::Array { .. } | TypeView::Mapped(..) => {
                Resolution::known(TypeSummary {
                    has_properties: true,
                    ..TypeSummary::default()
                })
            }
            TypeView::Atomic(atomic) => {
                let mut shape = TypeSummary {
                    callable: atomic.callable,
                    constructable: atomic.constructable,
                    has_properties: atomic.has_properties,
                    owner: atomic.owner.as_ref().map(|instance| instance.owner),
                };
                let Some(instance) = &atomic.owner else {
                    return Resolution::known(shape);
                };
                let Some(bases) = self.types.bases.get(&instance.owner) else {
                    return Resolution::known(shape);
                };
                let inherited = query.visit(instance, |query| {
                    let mut result = Resolution::known(TypeSummary::default());
                    for base in bases {
                        let ty =
                            self.resolve_base(*base, &instance.substitution, &TypeQuery::new());
                        let next = self.summarize(&ty, true, query);
                        result.value = result.value.union(next.value);
                        result.complete &= next.complete;
                    }
                    result
                });
                shape.callable |= inherited.value.callable;
                shape.constructable |= inherited.value.constructable;
                shape.has_properties |= inherited.value.has_properties;
                Resolution {
                    value: shape,
                    complete: inherited.complete,
                }
            }
            TypeView::Union(types) | TypeView::Intersection(types) => {
                let mut result = Resolution::known(TypeSummary::default());
                for ty in types {
                    let next = self.summarize(ty, in_heritage, query);
                    result.value = result.value.union(next.value);
                    result.complete &= next.complete;
                }
                if !in_heritage && result.value.callable && matches!(ty, TypeView::Intersection(_))
                {
                    result.value.has_properties = false;
                }
                result
            }
        }
    }

    pub(super) fn lookup_atomic_member(
        &self,
        atomic: &AtomicType,
        name: &'ast str,
        this_owner: Option<Owner>,
        type_query: &TypeQuery<'ast>,
    ) -> MemberLookup {
        let result =
            self.find_atomic_member(atomic, name, this_owner, type_query, &mut Query::new());
        match result.value {
            Some(member) => MemberLookup::Present(member),
            None if result.complete => MemberLookup::Absent,
            None => MemberLookup::Unknown,
        }
    }

    fn find_atomic_member(
        &self,
        atomic: &AtomicType,
        name: &'ast str,
        this_owner: Option<Owner>,
        type_query: &TypeQuery<'ast>,
        query: &mut Query<Option<MemberResolution>>,
    ) -> MemberAnswer {
        let Some(instance) = atomic.owner.as_ref() else {
            return if atomic.has_properties {
                Resolution::unresolved()
            } else {
                Resolution::known(None)
            };
        };
        let Some(_active) = type_query.enter(QueryKey::Member(instance.owner, name, this_owner))
        else {
            return Resolution::unresolved();
        };
        if instance.owner.side == OwnerSide::Object
            && let Some(members) = self.types.object_members.get(&instance.owner)
        {
            return match self.lookup_object_member(members, instance, name, this_owner, type_query)
            {
                MemberLookup::Present(member) => Resolution::known(Some(member)),
                MemberLookup::Absent => Resolution::known(None),
                MemberLookup::Unknown => Resolution::unresolved(),
            };
        }
        if let OwnerIdentity::Builtin(_) = instance.owner.identity {
            return self
                .builtin_member(instance, name, type_query)
                .map_or_else(Resolution::unresolved, |member| {
                    Resolution::known(Some(member))
                });
        }
        if instance.owner.side == OwnerSide::Static && name == "prototype" {
            let value = TypeView::Atomic(AtomicType {
                has_properties: true,
                owner: Some(Box::new(OwnerInstance {
                    owner: instance.owner.with_side(OwnerSide::Instance),
                    substitution: instance.substitution.clone(),
                    builtin_arguments: instance.builtin_arguments.clone(),
                })),
                ..AtomicType::default()
            });
            return Resolution::known(Some(MemberResolution { fact: None, value }));
        }
        if let Some(fact) = self.member_fact_for_owner(instance.owner, name) {
            let value = self.member_value(fact, &instance.substitution, this_owner, type_query);
            return Resolution::known(Some(MemberResolution {
                fact: Some(fact),
                value,
            }));
        }

        let Some(bases) = self.types.bases.get(&instance.owner) else {
            return Resolution::known(None);
        };
        query.visit(instance, |query| {
            for base in bases {
                let ty = self.resolve_base(*base, &instance.substitution, type_query);
                let result = self.find_base_member(&ty, name, this_owner, type_query, query);
                if !result.complete || result.value.is_some() {
                    return result;
                }
            }
            Resolution::known(None)
        })
    }

    fn find_base_member(
        &self,
        ty: &TypeView,
        name: &'ast str,
        this_owner: Option<Owner>,
        type_query: &TypeQuery<'ast>,
        query: &mut Query<Option<MemberResolution>>,
    ) -> MemberAnswer {
        match ty {
            TypeView::Constrained(value) => {
                self.find_base_member(value, name, this_owner, type_query, query)
            }
            TypeView::Unknown
            | TypeView::Nullish
            | TypeView::PropertyKey(_)
            | TypeView::Tuple { .. }
            | TypeView::Array { .. }
            | TypeView::Mapped(..) => Resolution::unresolved(),
            TypeView::Atomic(atomic) => {
                self.find_atomic_member(atomic, name, this_owner, type_query, query)
            }
            TypeView::Union(types) | TypeView::Intersection(types) => {
                let is_union = matches!(ty, TypeView::Union(_));
                let mut members = Vec::new();
                for ty in types {
                    let result = self.find_base_member(ty, name, this_owner, type_query, query);
                    if !result.complete {
                        return Resolution::unresolved();
                    }
                    match result.value {
                        Some(member) => members.push(member),
                        None if is_union => return Resolution::known(None),
                        None => {}
                    }
                }
                Resolution::known(combine_member_resolutions(members, is_union))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use swc_next_allocator::Allocator;
    use swc_next_ecma_ast::SourceType;
    use swc_next_ecma_parser::{Lang, NoTokenParserConfig, Options, Parser};
    use swc_next_ecma_semantic::AnalyzeOptions;

    use super::*;

    fn lookup_missing_member(source: &str) -> (MemberAnswer, usize) {
        let allocator = Allocator::default();
        let options = Options {
            lang: Lang::Ts,
            source_type: SourceType::Module,
            ..Options::default()
        };
        let parsed = Parser::init(&allocator, source, options, NoTokenParserConfig).parse();
        let binding =
            swc_next_ecma_semantic::analyze(&parsed.ast, AnalyzeOptions::default()).semantic;
        let ast = crate::ast::read(binding.ctx());
        let mut analyzer = Analysis::new(ast, binding.semantic(), true);
        crate::walk::collect(ast, &mut analyzer);
        let pending = analyzer
            .pending
            .member_accesses
            .iter()
            .find(|pending| pending.name == Some("missing"))
            .unwrap();
        let TypeView::Atomic(atomic) = analyzer.expression_type(pending.object, None) else {
            panic!("the receiver must have an interface type");
        };
        let mut query = Query::new();
        let result =
            analyzer.find_atomic_member(&atomic, "missing", None, &TypeQuery::new(), &mut query);
        (result, MAX_BASE_VISITS - query.remaining)
    }

    #[test]
    fn missing_member_visits_shared_bases_once() {
        use std::fmt::Write;

        let mut source = String::from("interface Root { callback: () => void }\n");
        let mut base = String::from("Root");
        for level in 0..6 {
            writeln!(
                source,
                "interface A{level} extends {base} {{}}\n\
                interface B{level} extends {base} {{}}\n\
                interface Join{level} extends A{level}, B{level} {{}}"
            )
            .unwrap();
            base = format!("Join{level}");
        }
        writeln!(source, "declare const obj: {base}; obj.missing;").unwrap();
        let (result, visits) = lookup_missing_member(&source);
        assert!(result.complete && result.value.is_none());
        // Six diamonds with three non-leaf interfaces each. The leaf has
        // no bases and needs no cache entry.
        assert_eq!(visits, 18);
    }

    #[test]
    fn circular_heritage_does_not_prove_absence() {
        let source = "interface A extends B {} interface B extends A {}
                      declare const object: A; object.missing;";
        let (result, _) = lookup_missing_member(source);
        assert!(!result.complete && result.value.is_none());
    }
}
