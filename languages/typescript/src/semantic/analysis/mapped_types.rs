//! Resolve literal property keys, finite mapped domains, and indexed access.

use super::super::facts::{SymbolKind, SymbolModifiers};
use super::super::type_view::{Owner, PropertyKeyId, Substitution, TypeView};
use super::Analysis;
use super::query::{COMPOSITE_TYPE_WORK, QueryKey, TypeQuery};
use super::state::{MemberFact, MemberResolution};
use super::types::combine_result_types;
use std::collections::{HashMap, HashSet};
use swc_next_ecma_ast::{self as ast, GetSpan};

/// Intern only queried keys; substitutions retain a small identity, not owned text.
#[derive(Default)]
pub(super) struct PropertyKeys<'ast> {
    names: Vec<&'ast str>,
    ids: HashMap<&'ast str, PropertyKeyId>,
    domains: HashMap<ast::NodeId, HashSet<PropertyKeyId>>,
    #[cfg(test)]
    pub(super) domain_builds: usize,
}

impl<'ast> PropertyKeys<'ast> {
    fn intern(&mut self, name: &'ast str) -> PropertyKeyId {
        *self.ids.entry(name).or_insert_with(|| {
            let id = PropertyKeyId(self.names.len());
            self.names.push(name);
            id
        })
    }
}

impl<'ast> Analysis<'_, 'ast> {
    pub(super) fn string_literal_type(&self, literal: ast::StringLiteral) -> TypeView {
        self.ast
            .get_wtf8(literal.value(self.ast))
            .as_str()
            .map_or_else(
                || self.intrinsic_instance(super::super::builtins::Builtin::String),
                |name| TypeView::PropertyKey(self.types.property_keys.borrow_mut().intern(name)),
            )
    }

    pub(super) fn keyed_member_value(
        &self,
        receiver: &TypeView,
        key: &TypeView,
        owner: Option<Owner>,
        query: &TypeQuery<'ast>,
    ) -> Option<TypeView> {
        if !query.spend() {
            return None;
        }
        match key {
            TypeView::PropertyKey(key) => {
                let name = self.types.property_keys.borrow().names[key.0];
                self.lookup_member(receiver, name, owner, query)
                    .map(|member| member.value)
            }
            TypeView::Union(keys) => Some(combine_result_types(
                keys.iter()
                    .map(|key| self.keyed_member_value(receiver, key, owner, query))
                    .collect::<Option<Vec<_>>>()?,
            )),
            TypeView::Constrained(key) => self.keyed_member_value(receiver, key, owner, query),
            _ => None,
        }
    }

    fn mapped_key_exists(
        &self,
        mapped: ast::TsMappedType,
        substitution: &Substitution,
        key: PropertyKeyId,
        query: &TypeQuery<'ast>,
    ) -> bool {
        let shared = self.declarations_complete && substitution.is_empty();
        if shared
            && let Some(keys) = self
                .types
                .property_keys
                .borrow()
                .domains
                .get(&mapped.node_id())
        {
            return keys.contains(&key);
        }
        let value = self.type_view_from_type(mapped.constraint(self.ast), substitution, query);
        let mut pending = vec![&value];
        let mut keys = (shared && query.can_cache()).then(HashSet::new);
        let mut found = false;
        while let Some(value) = pending.pop() {
            match value {
                TypeView::PropertyKey(candidate) => {
                    found |= *candidate == key;
                    if let Some(keys) = &mut keys {
                        keys.insert(*candidate);
                    } else if found {
                        return true;
                    }
                }
                TypeView::Union(types) => pending.extend(types),
                TypeView::Constrained(value) => pending.push(value),
                _ => {}
            }
        }
        if let Some(keys) = keys {
            let mut property_keys = self.types.property_keys.borrow_mut();
            #[cfg(test)]
            {
                property_keys.domain_builds += 1;
            }
            property_keys.domains.insert(mapped.node_id(), keys);
        }
        found
    }

    pub(super) fn mapped_member(
        &self,
        mapped: ast::TsMappedType,
        substitution: &Substitution,
        name: &'ast str,
        this_owner: Option<Owner>,
        query: &TypeQuery<'ast>,
    ) -> Option<MemberResolution> {
        if mapped.name_type(self.ast).is_some() || !query.spend_units(COMPOSITE_TYPE_WORK) {
            return None;
        }
        let key = self.types.property_keys.borrow_mut().intern(name);
        let arguments = query.clone_substitution(substitution);
        if !query.has_work() {
            return None;
        }
        let _active = query.enter(QueryKey::Mapped(mapped.node_id(), key, arguments))?;
        let inherited_readonly = match self.ast.ts_type_data(mapped.constraint(self.ast)) {
            ast::TsTypeData::TsTypeOperator(keys)
                if keys.operator(self.ast) == ast::TsTypeOperatorKind::Keyof =>
            {
                let source =
                    self.type_view_from_type(keys.type_annotation(self.ast), substitution, query);
                let original = self.lookup_member(&source, name, this_owner, query)?;
                !matches!(source, TypeView::Constrained(_))
                    && original.fact.is_some_and(|fact| {
                        self.member_modifiers(fact, fact.kind)
                            .contains(SymbolModifiers::READONLY)
                    })
            }
            _ => {
                if !self.mapped_key_exists(mapped, substitution, key, query) {
                    return None;
                }
                false
            }
        };
        let key_symbol = self.binder.symbol_of(mapped.key(self.ast).node_id())?;
        let mut bindings = query.clone_substitution(substitution);
        bindings.push((key_symbol, TypeView::PropertyKey(key)));
        let value = mapped
            .type_annotation(self.ast)
            .map_or(TypeView::Unknown, |ty| {
                self.type_view_from_type(ty, &bindings, query)
            });
        let readonly = match mapped.readonly(self.ast) {
            ast::TsMappedTypeModifier::True | ast::TsMappedTypeModifier::Plus => true,
            ast::TsMappedTypeModifier::Minus => false,
            ast::TsMappedTypeModifier::None => inherited_readonly,
        };
        Some(MemberResolution {
            fact: Some(MemberFact {
                span: mapped.key(self.ast).span(self.ast),
                symbol: None,
                kind: SymbolKind::Property,
                modifiers: if readonly {
                    SymbolModifiers::READONLY
                } else {
                    SymbolModifiers::default()
                },
                source: None,
                call_result: None,
            }),
            value,
        })
    }

    pub(super) fn indexed_access_type(
        &self,
        indexed: ast::TsIndexedAccessType,
        substitution: &Substitution,
        query: &TypeQuery<'ast>,
    ) -> TypeView {
        if !query.spend_units(COMPOSITE_TYPE_WORK) {
            return TypeView::Unknown;
        }
        let key = self.type_view_from_type(indexed.index_type(self.ast), substitution, query);
        let object = self.type_view_from_type(indexed.object_type(self.ast), substitution, query);
        self.keyed_member_value(&object, &key, None, query)
            .unwrap_or(TypeView::Unknown)
    }
}
