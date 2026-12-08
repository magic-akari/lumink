//! Resolve deferred destructuring and callback paths, sharing completed prefixes.

use super::super::type_view::{Owner, Substitution, TypeView};
use super::Analysis;
use super::query::{COMPOSITE_TYPE_WORK, QueryKey, TypeQuery};
use super::state::TypeSource;
use std::cell::{Cell, RefCell};

#[derive(Clone, Copy)]
pub(super) enum ProjectionStep<'ast> {
    Member(&'ast str),
    Index(usize),
    Element,
    LibraryCallback {
        method: &'ast str,
        argument: usize,
        parameter: usize,
    },
}

#[derive(Clone, Copy)]
struct Projection<'ast> {
    source: TypeSource,
    step: ProjectionStep<'ast>,
    this_owner: Option<Owner>,
}

#[derive(Default)]
pub(super) struct Projections<'ast> {
    entries: Vec<Projection<'ast>>,
    cached: RefCell<Vec<Option<TypeView>>>,
    cache_enabled: Cell<bool>,
    #[cfg(test)]
    pub(super) evaluations: Cell<usize>,
}

impl<'ast> Projections<'ast> {
    pub(super) fn add(
        &mut self,
        source: TypeSource,
        step: ProjectionStep<'ast>,
        this_owner: Option<Owner>,
    ) -> TypeSource {
        let index = self.entries.len();
        self.entries.push(Projection {
            source,
            step,
            this_owner,
        });
        self.cached.get_mut().push(None);
        TypeSource::Projection(index)
    }

    pub(super) fn reset_cache(&self) {
        self.cached.borrow_mut().fill(None);
        self.cache_enabled.set(true);
    }
}

impl<'ast> Analysis<'_, 'ast> {
    pub(super) fn projection_type(
        &self,
        index: usize,
        substitution: &Substitution,
        query: &TypeQuery<'ast>,
    ) -> TypeView {
        // Projection results can depend on the summaries of the current pass.
        // They may be reused here but cannot seed a declaration-lifetime cache.
        query.observes_summary();
        let shared = substitution.is_empty() && self.types.projections.cache_enabled.get();
        let cache_result = shared && query.is_root();
        let Some(_active) = query.enter(QueryKey::Projection(index)) else {
            return TypeView::Unknown;
        };
        let mut source = TypeSource::Projection(index);
        let mut steps = Vec::new();
        let mut this_owner = None;
        let mut cached = None;
        while let TypeSource::Projection(index) = source {
            if !query.spend() {
                return TypeView::Unknown;
            }
            if shared && let Some(value) = &self.types.projections.cached.borrow()[index] {
                cached = Some(query.clone_view(value));
                break;
            }
            let projection = self.types.projections.entries[index];
            steps.push((index, projection));
            this_owner = projection.this_owner;
            source = projection.source;
        }
        if !query.spend_units(COMPOSITE_TYPE_WORK) {
            return TypeView::Unknown;
        }
        let mut value = cached.unwrap_or_else(|| match source {
            TypeSource::Expr(expression) => {
                self.expression_type_with_substitution(expression, this_owner, substitution, query)
            }
            _ => self.type_view_from_source(source, substitution, query),
        });
        for (index, projection) in steps.into_iter().rev() {
            #[cfg(test)]
            self.types
                .projections
                .evaluations
                .set(self.types.projections.evaluations.get() + 1);
            value = match projection.step {
                ProjectionStep::Member(name) => self
                    .lookup_member(&value, name, projection.this_owner, query)
                    .map(|member| member.value),
                ProjectionStep::Index(index) => self.indexed_element(&value, index, query),
                ProjectionStep::Element => self.sequence_element(&value, query),
                ProjectionStep::LibraryCallback {
                    method,
                    argument,
                    parameter,
                } => self.library_callback_parameter(&value, method, argument, parameter, query),
            }
            .unwrap_or(TypeView::Unknown);
            // Cache only a complete root query with no caller substitution.
            // Cycles and budget exhaustion in a nested query must not poison
            // a later lookup from another caller.
            if cache_result && query.has_work() {
                let cached = query.clone_view(&value);
                if query.has_work() {
                    self.types.projections.cached.borrow_mut()[index] = Some(cached);
                }
            }
        }
        value
    }
}
