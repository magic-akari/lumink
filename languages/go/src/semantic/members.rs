//! Breadth-first promoted-member lookup over the retained type graph.

use std::collections::{BTreeMap, HashMap, HashSet};

use super::{Analysis, SymbolId, Type, TypeId};

impl Analysis<'_> {
    pub(super) fn member(&mut self, typ: TypeId, name: &str) -> Option<(SymbolId, TypeId)> {
        // Only the shallowest matching depth participates. Coalescing identical
        // nodes must retain multiplicity: two paths to one declaration are
        // ambiguous too. Counts above two cannot change that decision.
        let mut level = BTreeMap::from([(typ, 1u8)]);
        // Interface embedding combines method sets. Repeating the same method
        // through compatible interfaces does not introduce struct promotion ambiguity.
        let is_interface = matches!(self.types[self.underlying(typ)], Type::Interface(_));
        let mut visited = HashSet::new();
        while !level.is_empty() {
            let mut next = BTreeMap::<TypeId, u8>::new();
            let mut found = None;
            for (typ, paths) in level {
                if !visited.insert(typ) {
                    continue;
                }
                let (candidate, children) = self.direct_member(typ, name);
                if let Some(candidate) = candidate {
                    if !is_interface && (paths > 1 || found.is_some()) {
                        return None;
                    }
                    found.get_or_insert(candidate);
                }
                for child in children {
                    if !visited.contains(&child) {
                        let count = next.entry(child).or_default();
                        *count = (*count + paths).min(2);
                    }
                }
            }
            if found.is_some() {
                return found;
            }
            level = next;
        }
        None
    }

    fn direct_member(
        &mut self,
        typ: TypeId,
        name: &str,
    ) -> (Option<(SymbolId, TypeId)>, Vec<TypeId>) {
        let mut current = typ;
        let mut substitutions = HashMap::new();
        let mut visited = HashSet::new();
        let symbol = loop {
            current = self.base(current);
            if !visited.insert(current) {
                return (None, Vec::new());
            }
            if let Some(&id) = self.methods.get(&current).and_then(|m| m.get(name)) {
                break id;
            }
            match &self.types[current] {
                Type::Instance { base, arguments } => {
                    let base = self.base(*base);
                    let arguments = arguments.clone();
                    if let Type::Named { params, .. } = &self.types[base] {
                        let params = params.clone();
                        for (param, arg) in params.into_iter().zip(arguments) {
                            let arg = self.substitute(arg, &substitutions);
                            substitutions.insert(param, arg);
                        }
                    }
                    current = base;
                }
                Type::Named { underlying, .. } => current = *underlying,
                Type::Pointer(t) => current = *t,
                Type::Struct(fields) | Type::Interface(fields) | Type::Namespace(fields) => {
                    if let Some(&id) = fields.get(name) {
                        break id;
                    }
                    let children = self.embedded.get(&current).cloned().unwrap_or_default();
                    let children = children
                        .into_iter()
                        .map(|t| self.substitute(t, &substitutions))
                        .collect();
                    return (None, children);
                }
                _ => return (None, Vec::new()),
            }
        };
        (
            Some((
                symbol,
                self.substitute(self.symbols[symbol].typ, &substitutions),
            )),
            Vec::new(),
        )
    }
}
