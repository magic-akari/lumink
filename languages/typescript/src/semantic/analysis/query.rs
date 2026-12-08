//! Track active type queries and their speculative work.

use super::super::type_view::{Owner, PropertyKeyId, Substitution, TypeView};
use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use swc_next_ecma_ast::{self as ast};

// Limit speculative expansion work, including branching types and substitution.
pub(super) const MAX_TYPE_QUERY_WORK: usize = 2_048;
pub(super) const ALIAS_EXPANSION_WORK: usize = 4;
pub(super) const SIGNATURE_RESULT_WORK: usize = 8;
// Composite dependencies also evaluate receivers or operands and build results.
pub(super) const COMPOSITE_TYPE_WORK: usize = 16;

#[derive(Clone, Eq, Hash, PartialEq)]
pub(super) enum QueryKey<'ast> {
    Value(ast::SymbolId),
    Type(ast::SymbolId),
    Constraint(ast::SymbolId),
    Member(Owner, &'ast str, Option<Owner>),
    Mapped(ast::NodeId, PropertyKeyId, Substitution),
    Projection(usize),
    ArrayElement(ast::NodeId),
}

pub(super) struct TypeQuery<'ast> {
    remaining: Cell<usize>,
    cacheable: Cell<bool>,
    active: RefCell<HashSet<QueryKey<'ast>>>,
}

impl<'ast> TypeQuery<'ast> {
    pub(super) fn new() -> Self {
        Self {
            remaining: Cell::new(MAX_TYPE_QUERY_WORK),
            cacheable: Cell::new(true),
            active: RefCell::default(),
        }
    }

    pub(super) fn spend(&self) -> bool {
        self.spend_units(1)
    }

    /// Only complete declaration-based answers can outlive the current query.
    pub(super) fn can_cache(&self) -> bool {
        self.cacheable.get() && self.has_work()
    }

    pub(super) fn observes_summary(&self) {
        self.cacheable.set(false);
    }

    /// A separately budgeted query can still make its caller's result transient.
    pub(super) fn depend_on(&self, dependency: &Self) {
        if !dependency.can_cache() {
            self.cacheable.set(false);
        }
    }

    pub(super) fn is_root(&self) -> bool {
        self.active.borrow().is_empty()
    }

    pub(super) fn has_work(&self) -> bool {
        self.remaining.get() != 0
    }

    pub(super) fn spend_units(&self, units: usize) -> bool {
        let Some(remaining) = self.remaining.get().checked_sub(units) else {
            self.remaining.set(0);
            self.cacheable.set(false);
            return false;
        };
        self.remaining.set(remaining);
        true
    }

    pub(super) fn clone_view(&self, view: &TypeView) -> TypeView {
        let mut remaining = self.remaining.get();
        let fits = view.fits_lookup_budget(&mut remaining);
        self.remaining.set(remaining);
        if fits {
            view.clone()
        } else {
            self.cacheable.set(false);
            TypeView::Unknown
        }
    }

    pub(super) fn clone_substitution(
        &self,
        substitution: &[(ast::SymbolId, TypeView)],
    ) -> Substitution {
        substitution
            .iter()
            .map(|(parameter, value)| (*parameter, self.clone_view(value)))
            .collect()
    }

    pub(super) fn enter(&self, goal: QueryKey<'ast>) -> Option<ActiveQuery<'_, 'ast>> {
        if !self.active.borrow_mut().insert(goal.clone()) {
            self.cacheable.set(false);
            return None;
        }
        Some(ActiveQuery { query: self, goal })
    }
}

pub(super) struct ActiveQuery<'query, 'ast> {
    query: &'query TypeQuery<'ast>,
    goal: QueryKey<'ast>,
}

impl Drop for ActiveQuery<'_, '_> {
    fn drop(&mut self) {
        self.query.active.borrow_mut().remove(&self.goal);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_complete_stable_queries_can_be_shared() {
        let summary = TypeQuery::new();
        summary.observes_summary();
        assert!(!summary.can_cache());

        let exhausted = TypeQuery::new();
        assert!(!exhausted.spend_units(MAX_TYPE_QUERY_WORK + 1));
        assert!(!exhausted.can_cache());

        let cyclic = TypeQuery::new();
        let _guard = cyclic.enter(QueryKey::Projection(0)).unwrap();
        assert!(cyclic.enter(QueryKey::Projection(0)).is_none());
        assert!(!cyclic.can_cache());

        let parent = TypeQuery::new();
        parent.depend_on(&summary);
        assert!(!parent.can_cache());
        assert!(parent.has_work());

        let complete = TypeQuery::new();
        {
            let _guard = complete.enter(QueryKey::Projection(0)).unwrap();
        }
        assert!(complete.can_cache());
    }
}
