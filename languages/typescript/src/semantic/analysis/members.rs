//! Resolve member paths and project their highlighting roles.

use super::state::{
    MemberFact, MemberLookup, MemberProjection, MemberQueries, MemberResolution, MemberStep,
    ObjectLookup, ObjectMembers, ObjectOverlay, PendingMemberAccess, QualifiedNameUse, Receiver,
    ReceiverQueries, TypeSource,
};

use super::super::facts::{
    Occurrence, OccurrenceContext, OccurrenceProvenance, OccurrenceRole, SymbolKind,
    SymbolModifiers,
};
use super::super::occurrence_set::OccurrenceSet;
use super::super::type_view::{
    Owner, OwnerInstance, OwnerSide, Substitution, TypeSummary, TypeView,
};
use super::Analysis;
use super::ast_helpers::{inner_expression, unparenthesized};
use super::classify::{
    classify_type_summary, normalize_modifiers, reference_context, reference_kind, symbol_modifiers,
};
use super::narrowing;
use super::query::{COMPOSITE_TYPE_WORK, QueryKey, TypeQuery};
use super::types::{refine_type, summary_from_signatures};
use std::borrow::Cow;
use std::collections::HashSet;
use swc_next_ecma_ast::{
    Expr, ExprData, GetSpan, MemberExpression, NodeKindData, Span as SourceSpan, TsQualifiedName,
};
use swc_next_ecma_semantic::{ReferenceSpace, SymbolFlags};

impl<'semantic, 'ast> Analysis<'semantic, 'ast> {
    pub(super) fn collect_member_access(&mut self, member: MemberExpression) {
        let Some(step) = self.member_step(member) else {
            return;
        };
        let object = member.object(self.ast);
        let name = match step {
            MemberStep::Named(property) => Some(self.ast.get_utf8(property.name(self.ast))),
            MemberStep::TupleIndex(_) | MemberStep::Computed(_)
                if object.as_member_expression(self.ast).is_some() =>
            {
                None
            }
            MemberStep::TupleIndex(_) | MemberStep::Computed(_) => return,
        };
        if let Some(NodeKindData::MemberExpression(parent)) = self.walk.parents.last()
            && parent.object(self.ast).span(self.ast) == member.span(self.ast)
            && self.member_step(*parent).is_some()
        {
            return;
        }
        let called = self.walk.parents.last().copied().is_some_and(|parent| matches!(parent, NodeKindData::CallExpression(call) if call.callee(self.ast).span(self.ast) == member.span(self.ast)));
        let narrowed = self.narrowed_member_root(object);
        self.pending.member_accesses.push(PendingMemberAccess {
            span: member.property(self.ast).span(self.ast),
            object,
            member,
            name,
            called,
            this_owner: self.this_owner(),
            narrowed,
        });
    }

    pub(super) fn member_step(&self, member: MemberExpression) -> Option<MemberStep> {
        let property = member.property(self.ast);
        if !member.computed(self.ast) {
            return property.as_identifier_name(self.ast).map(MemberStep::Named);
        }
        let expression = property.as_expr(self.ast)?;
        let Some(number) = expression.as_numeric_literal(self.ast) else {
            return Some(MemberStep::Computed(expression));
        };
        let value = number.value(self.ast);
        (value >= 0.0 && value <= f64::from(u32::MAX) && value.fract() == 0.0)
            .then_some(MemberStep::TupleIndex(value as usize))
    }

    pub(super) fn narrowed_member_root(&self, mut object: Expr) -> Option<narrowing::BranchId> {
        if !self.narrowing.is_active() {
            return None;
        }
        loop {
            match self.ast.expr_data(unparenthesized(self.ast, object)) {
                ExprData::IdentifierReference(identifier) => {
                    let symbol = self.identifier_symbol(identifier)?;
                    return self.narrowing.member_branch(symbol);
                }
                ExprData::MemberExpression(member) if self.member_step(member).is_some() => {
                    object = member.object(self.ast);
                }
                _ => return None,
            }
        }
    }

    pub(super) fn collect_qualified_name(&mut self, name: TsQualifiedName) {
        // The outermost node owns the walk over the whole left-associative chain.
        let use_kind = match self.walk.parents.last() {
            Some(NodeKindData::TsQualifiedName(_)) => return,
            Some(NodeKindData::TsTypeReference(_)) => QualifiedNameUse::Type,
            Some(NodeKindData::TsTypeQuery(_)) => QualifiedNameUse::Value(self.this_owner()),
            _ => QualifiedNameUse::Value(None),
        };
        self.pending.qualified_names.push((name, use_kind));
    }

    pub(super) fn resolve_member_declarations(&self, occurrences: &mut OccurrenceSet) {
        for member in self.types.members.values().copied() {
            // Parameter properties also have an instance member. Their shared
            // source name is already classified as a parameter declaration.
            if member.kind == SymbolKind::Property && member.symbol.is_some() {
                continue;
            }
            let shape = self.member_summary(member, None);
            let kind = classify_type_summary(member.kind, shape, false);
            let modifiers = self.member_modifiers(member, kind);
            let Some(occurrence) = occurrences.get_mut(member.span.into()) else {
                continue;
            };
            if occurrence.role != OccurrenceRole::Declaration {
                continue;
            }
            if kind != occurrence.kind {
                occurrence.provenance = OccurrenceProvenance::TypeShape;
            }
            occurrence.kind = kind;
            occurrence.modifiers = modifiers;
        }
    }

    pub(super) fn resolve_member_occurrences(&mut self, occurrences: &mut OccurrenceSet) {
        // TypeSummary inference has converged. These answers can now be shared across
        // references with the same receiver and lookup context.
        let mut queries = MemberQueries::default();
        for pending in std::mem::take(&mut self.pending.member_accesses) {
            let this_owner = self.resolved_this_owner(pending.this_owner);
            let narrowed = pending.narrowed.map(|branch| Receiver {
                symbol: self.narrowing.symbol(branch),
                branch: Some(branch),
            });
            if matches!(
                self.ast.expr_data(pending.object),
                ExprData::MemberExpression(_)
            ) {
                self.resolve_member_path(
                    pending.member,
                    this_owner,
                    &Vec::new(),
                    &TypeQuery::new(),
                    narrowed.map(|receiver| self.receiver_view(&mut queries.receivers, receiver).1),
                    |identifier, resolution| {
                        let span = identifier.span(self.ast);
                        if let Some(projection) = self.member_projection(resolution) {
                            self.project_member_reference(
                                occurrences,
                                span,
                                projection,
                                OccurrenceContext::Member,
                                span == pending.span && pending.called,
                            );
                        }
                    },
                );
                continue;
            }
            let Some(name) = pending.name else {
                continue;
            };
            let expression = inner_expression(self.ast, pending.object);
            let receiver = narrowed.or_else(|| {
                expression
                    .as_identifier_reference(self.ast)
                    .and_then(|identifier| self.identifier_symbol(identifier))
                    .filter(|&symbol| self.binder.uses(symbol).len() > 1)
                    .map(|symbol| Receiver {
                        symbol,
                        branch: None,
                    })
            });
            let projection = if let Some(receiver) = receiver {
                let (receiver, object) = self.receiver_view(&mut queries.receivers, receiver);
                if matches!(object, TypeView::Unknown) {
                    None
                } else {
                    *queries
                        .projections
                        .entry((receiver, name, this_owner))
                        .or_insert_with(|| self.lookup_member_projection(object, name, this_owner))
                }
            } else {
                let object = self.expression_type(expression, this_owner);
                self.lookup_member_projection(&object, name, this_owner)
            };
            if let Some(projection) = projection {
                self.project_member_reference(
                    occurrences,
                    pending.span,
                    projection,
                    OccurrenceContext::Member,
                    pending.called,
                );
            }
        }

        for (name, use_kind) in std::mem::take(&mut self.pending.qualified_names) {
            let QualifiedNameUse::Value(owner) = use_kind else {
                let builtin = self.builtin_qualified_type_name(name);
                self.resolve_qualified_type_name(name, |identifier, space, symbol| {
                    let flags = symbol.map_or(SymbolFlags::empty(), |symbol| {
                        self.binder.symbol(symbol).flags
                    });
                    let library_kind = (symbol.is_none() && space == ReferenceSpace::Type)
                        .then(|| builtin.and_then(|builtin| builtin.type_kind()))
                        .flatten();
                    let (kind, modifiers) = if let Some(kind) = library_kind {
                        (kind, SymbolModifiers::DEFAULT_LIBRARY)
                    } else if space == ReferenceSpace::Type || symbol.is_none() {
                        let flags = flags & SymbolFlags::TYPE_SPACE;
                        (
                            reference_kind(flags, ReferenceSpace::Type),
                            symbol_modifiers(flags),
                        )
                    } else {
                        (SymbolKind::Namespace, SymbolModifiers::default())
                    };
                    occurrences.resolve(
                        70,
                        Occurrence {
                            span: identifier.span(self.ast).into(),
                            symbol: symbol.and_then(|symbol| self.symbol_ids.get(symbol).copied()),
                            kind,
                            modifiers,
                            role: OccurrenceRole::Reference,
                            context: reference_context(space),
                            provenance: if library_kind.is_some() {
                                OccurrenceProvenance::TypeShape
                            } else if symbol.is_some() {
                                OccurrenceProvenance::Binding
                            } else {
                                OccurrenceProvenance::Syntax
                            },
                        },
                    );
                });
                continue;
            };
            self.resolve_qualified_value(
                name,
                self.resolved_this_owner(owner),
                &Vec::new(),
                &TypeQuery::new(),
                |identifier, resolution| {
                    if let Some(projection) = self.member_projection(resolution) {
                        self.project_member_reference(
                            occurrences,
                            identifier.span(self.ast),
                            projection,
                            OccurrenceContext::Type,
                            false,
                        );
                    }
                },
            );
        }
    }

    pub(super) fn receiver_view<'query>(
        &self,
        queries: &'query mut ReceiverQueries<'ast>,
        mut receiver: Receiver,
    ) -> (Receiver, &'query TypeView) {
        let base = Receiver {
            branch: receiver
                .branch
                .and_then(|branch| self.narrowing.type_base(branch)),
            ..receiver
        };
        let index = receiver.branch.and_then(|branch| {
            let member = self.narrowing.member(branch)?;
            queries
                .discriminants
                .entry((base, member))
                .or_insert_with(|| {
                    if let Some(branch) = base.branch {
                        let narrowed = self.narrowed_type(branch, &TypeQuery::new());
                        if let Some(index) =
                            self.index_discriminant(&narrowed, member, &TypeQuery::new())
                        {
                            return Some(index);
                        }
                    }
                    let declared = Receiver {
                        branch: None,
                        ..base
                    };
                    let value = queries
                        .values
                        .entry(declared)
                        .or_insert_with(|| self.receiver_base_view(declared));
                    self.index_discriminant(value, member, &TypeQuery::new())
                })
                .as_ref()
                .map(|index| (branch, index))
        });
        if index.is_none() {
            receiver = base;
        }
        let object = queries.values.entry(receiver).or_insert_with(|| {
            if let Some((branch, index)) = index {
                let narrowed = self.narrowing.select(branch, index);
                if base.branch.is_some() {
                    let declared = self.receiver_base_view(Receiver {
                        branch: None,
                        ..base
                    });
                    refine_type(declared, narrowed)
                } else {
                    narrowed
                }
            } else {
                self.receiver_base_view(receiver)
            }
        });
        (receiver, object)
    }

    pub(super) fn receiver_base_view(&self, receiver: Receiver) -> TypeView {
        let declared = self.value_space_view(receiver.symbol, &[], &Vec::new(), &TypeQuery::new());
        if let Some(branch) = receiver.branch {
            let narrowed = self.narrowed_type(branch, &TypeQuery::new());
            return refine_type(declared, narrowed);
        }
        declared
    }

    pub(super) fn lookup_member_projection(
        &self,
        receiver: &TypeView,
        name: &'ast str,
        this_owner: Option<Owner>,
    ) -> Option<MemberProjection> {
        let resolution = self.lookup_member(receiver, name, this_owner, &TypeQuery::new())?;
        self.member_projection(&resolution)
    }

    pub(super) fn member_projection(
        &self,
        resolution: &MemberResolution,
    ) -> Option<MemberProjection> {
        Some(MemberProjection {
            fact: resolution.fact?,
            summary: self.type_summary(&resolution.value),
        })
    }

    pub(super) fn project_member_reference(
        &self,
        occurrences: &mut OccurrenceSet,
        span: SourceSpan,
        projection: MemberProjection,
        context: OccurrenceContext,
        called: bool,
    ) {
        let member = projection.fact;
        let kind = classify_type_summary(member.kind, projection.summary, called);
        let modifiers = self.member_modifiers(member, kind);
        let symbol = member
            .symbol
            .and_then(|symbol| self.symbol_ids.get(symbol).copied());
        let role = OccurrenceRole::Reference;
        occurrences.resolve(
            70,
            Occurrence {
                span: span.into(),
                symbol,
                kind,
                role,
                context,
                provenance: OccurrenceProvenance::TypeShape,
                modifiers,
            },
        );
    }

    pub(super) fn resolved_this_owner(&self, owner: Option<Owner>) -> Option<Owner> {
        let owner = owner?;
        if owner.side != OwnerSide::Object {
            return Some(owner);
        }
        owner
            .symbol_id()
            .and_then(|symbol| self.types.summaries.get(symbol))
            .and_then(|shape| shape.owner)
            .or(Some(owner))
    }

    pub(super) fn lookup_member(
        &self,
        ty: &TypeView,
        name: &'ast str,
        this_owner: Option<Owner>,
        query: &TypeQuery<'ast>,
    ) -> Option<MemberResolution> {
        match ty {
            TypeView::Constrained(value) => self.lookup_member(value, name, this_owner, query),
            TypeView::Unknown | TypeView::Nullish => None,
            TypeView::PropertyKey(_) => self.lookup_member(
                &self.intrinsic_instance(super::super::builtins::Builtin::String),
                name,
                this_owner,
                query,
            ),
            // Tuple length is a synthetic literal property, not a declaration
            // from Array/ReadonlyArray in the standard library.
            TypeView::Tuple { .. } if name == "length" => None,
            TypeView::Tuple { readonly, .. } | TypeView::Array { readonly, .. } => {
                self.builtin_sequence_member(ty, *readonly, name, query)
            }
            TypeView::Mapped(mapped, substitution) => {
                self.mapped_member(*mapped, substitution, name, this_owner, query)
            }
            TypeView::Atomic(atomic) => {
                match self.lookup_atomic_member(atomic, name, this_owner, query) {
                    MemberLookup::Present(resolution) => Some(resolution),
                    MemberLookup::Absent | MemberLookup::Unknown => None,
                }
            }
            TypeView::Union(types) => {
                let mut resolved = Vec::with_capacity(types.len());
                // Nullish constituents do not contribute a member declaration.
                // An unknown constituent can still change which declaration wins.
                for ty in types.iter().filter(|ty| !matches!(ty, TypeView::Nullish)) {
                    if !query.spend() {
                        return None;
                    }
                    resolved.push(self.lookup_member(ty, name, this_owner, query)?);
                }
                combine_member_resolutions(resolved, true)
            }
            TypeView::Intersection(types) => {
                let mut resolved = Vec::new();
                for ty in types {
                    if !query.spend() {
                        return None;
                    }
                    resolved.extend(self.lookup_member(ty, name, this_owner, query));
                }
                combine_member_resolutions(resolved, false)
            }
        }
    }

    pub(super) fn lookup_object_member(
        &self,
        members: &ObjectMembers<'ast>,
        instance: &OwnerInstance,
        name: &'ast str,
        this_owner: Option<Owner>,
        query: &TypeQuery<'ast>,
    ) -> MemberLookup {
        let mut current = ObjectLookup::new(Cow::Borrowed(instance), members, name, None);
        let mut pending = Vec::new();
        let mut absent = HashSet::new();
        loop {
            let Some((&(_, overlay), earlier)) = current.overlays.split_last() else {
                if current.own {
                    let Some(fact) = self.member_fact_for_owner(current.instance.owner, name)
                    else {
                        return MemberLookup::Unknown;
                    };
                    let value =
                        self.member_value(fact, &current.instance.substitution, this_owner, query);
                    let member = MemberResolution {
                        fact: Some(fact),
                        value,
                    };
                    return MemberLookup::Present(if pending.is_empty() {
                        member
                    } else {
                        copied_spread_member_resolution(member)
                    });
                }
                let Some(parent) = pending.pop() else {
                    return MemberLookup::Absent;
                };
                if current.instance.substitution.is_empty() {
                    absent.insert(current.instance.owner);
                }
                current = parent;
                continue;
            };
            current.overlays = earlier;

            let ObjectOverlay::Spread(expression) = overlay else {
                return MemberLookup::Unknown;
            };
            let mut source = self.expression_type_with_substitution(
                expression,
                this_owner,
                &current.instance.substitution,
                query,
            );
            // Keep the continuation for an absent member on the heap. A wide
            // or deeply nested chain of object spreads can resume earlier writes.
            if let TypeView::Atomic(atomic) = &mut source
                && let Some(instance) = &atomic.owner
                && instance.owner.side == OwnerSide::Object
                && let Some(members) = self.types.object_members.get(&instance.owner)
                && let Some(instance) = atomic.owner.take()
            {
                if instance.substitution.is_empty() {
                    if absent.contains(&instance.owner) {
                        continue;
                    }
                } else if !query.spend() {
                    return MemberLookup::Unknown;
                }
                let Some(active) = query.enter(QueryKey::Member(instance.owner, name, this_owner))
                else {
                    return MemberLookup::Unknown;
                };
                pending.push(current);
                current = ObjectLookup::new(Cow::Owned(*instance), members, name, Some(active));
                continue;
            }
            match self.lookup_spread_member(&source, name, this_owner, query) {
                MemberLookup::Present(resolution) => {
                    return MemberLookup::Present(copied_spread_member_resolution(resolution));
                }
                MemberLookup::Absent => {}
                MemberLookup::Unknown => return MemberLookup::Unknown,
            }
        }
    }

    pub(super) fn lookup_spread_member(
        &self,
        ty: &TypeView,
        name: &'ast str,
        this_owner: Option<Owner>,
        query: &TypeQuery<'ast>,
    ) -> MemberLookup {
        if !query.spend() {
            return MemberLookup::Unknown;
        }
        match ty {
            TypeView::Constrained(value) => {
                self.lookup_spread_member(value, name, this_owner, query)
            }
            TypeView::Unknown
            | TypeView::Tuple { .. }
            | TypeView::Array { .. }
            | TypeView::Mapped(..)
            | TypeView::PropertyKey(_) => MemberLookup::Unknown,
            TypeView::Nullish => MemberLookup::Absent,
            TypeView::Atomic(atomic) => self.lookup_atomic_member(atomic, name, this_owner, query),
            TypeView::Union(types) => {
                if !query.spend_units(COMPOSITE_TYPE_WORK) {
                    return MemberLookup::Unknown;
                }
                let mut resolutions = Vec::with_capacity(types.len());
                let mut absent = 0usize;
                for ty in types {
                    match self.lookup_spread_member(ty, name, this_owner, query) {
                        MemberLookup::Present(resolution) => {
                            resolutions.push(resolution);
                        }
                        MemberLookup::Absent => absent += 1,
                        MemberLookup::Unknown => {
                            return MemberLookup::Unknown;
                        }
                    }
                }
                if absent == types.len() {
                    MemberLookup::Absent
                } else if absent > 0 {
                    MemberLookup::Unknown
                } else {
                    combine_member_resolutions(resolutions, true)
                        .map_or(MemberLookup::Unknown, MemberLookup::Present)
                }
            }
            TypeView::Intersection(types) => {
                if !query.spend_units(COMPOSITE_TYPE_WORK) {
                    return MemberLookup::Unknown;
                }
                let mut resolutions = Vec::with_capacity(types.len());
                for ty in types {
                    match self.lookup_spread_member(ty, name, this_owner, query) {
                        MemberLookup::Present(resolution) => {
                            resolutions.push(resolution);
                        }
                        MemberLookup::Absent => {}
                        MemberLookup::Unknown => {
                            return MemberLookup::Unknown;
                        }
                    }
                }
                combine_member_resolutions(resolutions, false)
                    .map_or(MemberLookup::Absent, MemberLookup::Present)
            }
        }
    }

    pub(super) fn member_fact_for_owner(&self, owner: Owner, name: &str) -> Option<MemberFact> {
        self.types
            .members
            .get(&(owner, name))
            .or_else(|| {
                (owner.side == OwnerSide::Static).then(|| {
                    self.types
                        .members
                        .get(&(owner.with_side(OwnerSide::Namespace), name))
                })?
            })
            .copied()
    }

    pub(super) fn member_value(
        &self,
        member: MemberFact,
        substitution: &Substitution,
        this_owner: Option<Owner>,
        query: &TypeQuery<'ast>,
    ) -> TypeView {
        if let Some(symbol) = member.symbol {
            return self.value_space_view(symbol, &[], substitution, query);
        }
        let mut value = if let Some(source) = member.source {
            match source {
                TypeSource::Expr(expression) => {
                    if !query.spend_units(COMPOSITE_TYPE_WORK) {
                        return TypeView::Unknown;
                    }
                    self.expression_type_with_substitution(
                        expression,
                        this_owner,
                        substitution,
                        query,
                    )
                }
                TypeSource::This(owner) => {
                    query.observes_summary();
                    Self::this_expression_type(self.resolved_this_owner(Some(owner)), substitution)
                }
                TypeSource::Type(ty) => self.type_view_from_type(ty, substitution, query),
                TypeSource::ContextualType(ty, index) => self.contextual_type(ty, index, query),
                TypeSource::Projection(index) => self.projection_type(index, substitution, query),
                TypeSource::Signatures(signatures) => self.type_view_from_signatures(
                    signatures,
                    summary_from_signatures(self.ast, signatures),
                    substitution,
                    query,
                ),
            }
        } else {
            match member.kind {
                SymbolKind::Method | SymbolKind::Function => {
                    TypeView::from_summary(TypeSummary::FUNCTION, Cow::Borrowed(substitution))
                }
                SymbolKind::Class => {
                    TypeView::from_summary(TypeSummary::CLASS, Cow::Borrowed(substitution))
                }
                _ => TypeView::Unknown,
            }
        };
        if let Some(result) = member.call_result {
            let result = self.type_view_from_result_source(result, this_owner, substitution, query);
            value = value.with_call_result(result);
        }
        value
    }

    pub(super) fn member_summary(
        &self,
        member: MemberFact,
        this_owner: Option<Owner>,
    ) -> TypeSummary {
        self.type_summary(&self.member_value(member, &Vec::new(), this_owner, &TypeQuery::new()))
    }

    pub(super) fn member_modifiers(&self, member: MemberFact, kind: SymbolKind) -> SymbolModifiers {
        let modifiers = member
            .symbol
            .and_then(|symbol| self.symbol_ids.get(symbol).copied())
            .map_or(member.modifiers, |symbol| {
                self.symbols[symbol.index()].modifiers
            });
        normalize_modifiers(kind, modifiers)
    }
}

pub(super) fn combine_member_resolutions(
    mut resolutions: Vec<MemberResolution>,
    union: bool,
) -> Option<MemberResolution> {
    if resolutions.is_empty() {
        return None;
    }
    if resolutions.len() == 1 {
        return resolutions.pop();
    }
    let mut fact = resolutions.iter().find_map(|resolution| resolution.fact)?;
    let same_declaration = resolutions.iter().all(|resolution| {
        resolution.fact.is_some_and(|other| {
            other.span == fact.span
                && other.symbol == fact.symbol
                && other.kind == fact.kind
                && other.modifiers == fact.modifiers
        })
    });
    if !same_declaration {
        fact.symbol = None;
        fact.modifiers = SymbolModifiers::default();
        fact.kind = if resolutions.iter().all(|resolution| {
            resolution
                .fact
                .is_some_and(|fact| fact.kind == SymbolKind::Method)
        }) {
            SymbolKind::Method
        } else {
            SymbolKind::Property
        };
    }
    let values = resolutions
        .into_iter()
        .map(|resolution| resolution.value)
        .collect();
    let value = if union {
        TypeView::Union(values)
    } else {
        TypeView::Intersection(values)
    };
    Some(MemberResolution {
        fact: Some(fact),
        value,
    })
}

pub(super) fn copied_spread_member_resolution(
    mut resolution: MemberResolution,
) -> MemberResolution {
    if let Some(fact) = &mut resolution.fact {
        fact.symbol = None;
        fact.kind = SymbolKind::Property;
        fact.modifiers = if fact.modifiers.contains(SymbolModifiers::ASYNC) {
            SymbolModifiers::ASYNC
        } else {
            SymbolModifiers::default()
        };
    }
    resolution
}
