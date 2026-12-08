//! Source-ordered syntax facts, resolved after AST collection has finished.

use super::facts::{Occurrence, Span};

pub(super) type Candidate = (u8, Occurrence);

/// Only the winning syntax candidate for each span participates in inference.
/// Resolution updates existing AST names; ordinary references are merged last.
pub(super) struct OccurrenceSet {
    candidates: Vec<Candidate>,
}

impl OccurrenceSet {
    pub(super) fn new(mut candidates: Vec<Candidate>) -> Self {
        // Stable sorting keeps the latest equal-priority candidate last.
        candidates.sort_by_key(|(_, occurrence)| occurrence.span);
        candidates.dedup_by(|later, earlier| {
            if later.1.span != earlier.1.span {
                return false;
            }
            if later.0 >= earlier.0 {
                *earlier = *later;
            }
            true
        });
        Self { candidates }
    }

    pub(super) fn iter_mut(&mut self) -> impl Iterator<Item = &mut Occurrence> {
        self.candidates.iter_mut().map(|(_, occurrence)| occurrence)
    }

    pub(super) fn get_mut(&mut self, span: Span) -> Option<&mut Occurrence> {
        let index = self.index(span)?;
        Some(&mut self.candidates[index].1)
    }

    pub(super) fn resolve(&mut self, priority: u8, occurrence: Occurrence) {
        // These member/qualified-name/shorthand nodes were classified during
        // the same AST walk. Resolution cannot introduce a new source span.
        let index = self
            .index(occurrence.span)
            .expect("resolved AST name must have a collected syntax occurrence");
        let candidate = &mut self.candidates[index];
        if priority >= candidate.0 {
            *candidate = (priority, occurrence);
        }
    }

    pub(super) fn finish(mut self, mut references: Vec<Candidate>) -> Vec<Occurrence> {
        self.candidates.append(&mut references);
        finish_occurrences(self.candidates)
    }

    fn index(&self, span: Span) -> Option<usize> {
        self.candidates
            .binary_search_by_key(&span, |(_, occurrence)| occurrence.span)
            .ok()
    }
}

pub(super) fn finish_occurrences(candidates: Vec<Candidate>) -> Vec<Occurrence> {
    OccurrenceSet::new(candidates)
        .candidates
        .into_iter()
        .map(|(_, occurrence)| occurrence)
        .collect()
}
