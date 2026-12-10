//! Resolve a TextMate scope stack against a prepared theme.

use std::{cmp::Ordering, collections::BTreeMap};

use crate::{StylePatch, VscodeSelector};

#[derive(Default)]
pub(super) struct ScopeTheme {
    // One copy of each parent path, shared by rules and inherited snapshots.
    parents: Vec<Box<[Box<str>]>>,
    leaves: BTreeMap<Box<str>, Vec<Rule>>,
}

#[derive(Clone, Copy, Default)]
struct Rule {
    depth: usize,
    // Nearest ancestor first. A ">" requires the next name to match immediately.
    parents: usize,
    style: StylePatch,
}

impl Rule {
    fn specificity(&self, other: &Self, paths: &[Box<[Box<str>]>]) -> Ordering {
        self.depth.cmp(&other.depth).then_with(|| {
            fn lengths(parents: &[Box<str>]) -> impl Iterator<Item = usize> {
                parents
                    .iter()
                    .filter(|s| s.as_ref() != ">")
                    .map(|s| s.len())
            }
            let left = lengths(&paths[self.parents]);
            let right = lengths(&paths[other.parents]);
            left.zip(right)
                .map(|(a, b)| a.cmp(&b))
                .find(|order| !order.is_eq())
                .unwrap_or_else(|| paths[self.parents].len().cmp(&paths[other.parents].len()))
        })
    }

    fn matches<'s>(
        &self,
        mut ancestors: impl Iterator<Item = &'s str>,
        paths: &[Box<[Box<str>]>],
    ) -> bool {
        let mut immediate = false;
        for parent in &paths[self.parents] {
            if parent.as_ref() == ">" {
                immediate = true;
                continue;
            }
            let matches = |scope: &str| {
                scope
                    .strip_prefix(parent.as_ref())
                    .is_some_and(|rest| rest.is_empty() || rest.starts_with('.'))
            };
            let found = if immediate {
                ancestors.next().is_some_and(matches)
            } else {
                ancestors.any(matches)
            };
            if !found {
                return false;
            }
            immediate = false;
        }
        true
    }
}

impl ScopeTheme {
    pub(super) fn new(entries: &[(VscodeSelector<'_>, StylePatch)]) -> Self {
        // Sort by leaf and parent path as vscode-textmate does before building its trie.
        // Identical paths merge in the original theme order, including comma alternatives.
        let mut theme = Self {
            parents: vec![Box::new([])],
            ..Self::default()
        };
        let mut parent_ids = BTreeMap::from([(Vec::new(), 0)]);
        let mut parsed = Vec::new();
        for &(selector, style) in entries {
            for path in selector.as_str().split(',') {
                let mut names = path.trim().rsplit(' ');
                let leaf = names.next().expect("validated scope selector");
                let parents = names.collect::<Vec<_>>();
                let parent = *parent_ids.entry(parents).or_insert_with_key(|parents| {
                    let id = theme.parents.len();
                    theme
                        .parents
                        .push(parents.iter().copied().map(Into::into).collect());
                    id
                });
                parsed.push((leaf, parent, style));
            }
        }
        parsed.sort_by(|(a, ap, _), (b, bp, _)| {
            let ap = &theme.parents[*ap];
            let bp = &theme.parents[*bp];
            a.cmp(b).then(ap.len().cmp(&bp.len())).then(ap.cmp(bp))
        });

        for group in parsed.chunk_by(|a, b| a.0 == b.0) {
            let leaf = group[0].0;
            // Each leaf starts with a snapshot of its nearest dotted prefix.
            // Index zero holds the unconditional rule until preparation finishes.
            let mut rules = leaf
                .rsplit_once('.')
                .and_then(|(prefix, _)| theme.rules(prefix))
                .map_or_else(|| vec![Rule::default()], <[Rule]>::to_vec);
            let depth = leaf.split('.').count();
            let mut by_parent: BTreeMap<_, _> = rules
                .iter()
                .enumerate()
                .map(|(index, rule)| (rule.parents, index))
                .collect();
            for (_, parents, style) in group {
                if let Some(&index) = by_parent.get(parents) {
                    let rule = &mut rules[index];
                    rule.depth = depth;
                    rule.style = rule.style.overlay(*style);
                } else {
                    by_parent.insert(*parents, rules.len());
                    rules.push(Rule {
                        depth,
                        parents: *parents,
                        style: rules[0].style.overlay(*style),
                    });
                }
            }
            theme.leaves.insert(leaf.into(), rules);
        }
        for rules in theme.leaves.values_mut() {
            rules.sort_by(|a, b| b.specificity(a, &theme.parents));
        }
        theme
    }

    fn rules(&self, scope: &str) -> Option<&[Rule]> {
        let mut name = scope;
        loop {
            if let Some(rules) = self.leaves.get(name) {
                return Some(rules);
            }
            name = name.rsplit_once('.')?.0;
        }
    }

    pub(super) fn step<'s>(
        &self,
        inherited: StylePatch,
        scope: &str,
        ancestors: impl Iterator<Item = &'s str> + Clone,
    ) -> StylePatch {
        self.rules(scope)
            .and_then(|rules| {
                rules
                    .iter()
                    .find(|rule| rule.matches(ancestors.clone(), &self.parents))
            })
            .map_or(inherited, |rule| inherited.overlay(rule.style))
    }

    pub(super) fn style(&self, stack: &[&str]) -> StylePatch {
        stack
            .iter()
            .enumerate()
            .fold(StylePatch::default(), |style, (index, name)| {
                self.step(style, name, stack[..index].iter().rev().copied())
            })
    }
}

#[cfg(test)]
mod tests;
