//! Local branch facts that are sufficient to refine a highlighting query.

use super::super::facts::SymbolModifiers;
use super::super::type_view::{Substitution, TypeView};
use super::Analysis;
use super::ast_helpers::{nodes, unparenthesized};
use super::query::TypeQuery;
use super::state::{ResultSource, TypeSource};
use super::types::combine_result_types;
use std::cell::RefCell;
use std::collections::HashMap;
use std::ops::Range;
use swc_next_ecma_ast::{
    self as ast, AssignmentExpression, AssignmentOperator, BinaryOperator, CallExpression, Expr,
    ExprData, IdentifierReference, NodeKindData, StmtData, SwitchStatement, TsLiteralData, TsType,
    TsTypeData, UnaryOperator,
};
use swc_next_ecma_semantic::SymbolFlags;

#[derive(Clone, Copy, Eq, Hash, PartialEq)]
pub(super) struct BranchId(usize);

enum Constraint<'ast> {
    Tag {
        member: &'ast str,
        values: Range<usize>,
    },
    NonCallable,
    Predicate(ast::SymbolId),
    InstanceOf(ast::SymbolId),
}

#[derive(Clone, Copy, Default, Eq, PartialEq)]
struct ScopeDepth {
    function: usize,
    repetition: usize,
}

struct Branch<'ast> {
    symbol: ast::SymbolId,
    constraint: Constraint<'ast>,
    base: Option<BranchId>,
    version: usize,
    depth: ScopeDepth,
}

#[derive(Default)]
pub(super) struct Branches<'ast> {
    constraints: Vec<Branch<'ast>>,
    tags: Vec<&'ast str>,
    regions: HashMap<ast::NodeId, BranchId>,
    references: HashMap<ast::NodeId, BranchId>,
    active: HashMap<ast::SymbolId, BranchId>,
    scopes: Vec<(ast::NodeId, ast::SymbolId, Option<BranchId>)>,
    stable_bindings: HashMap<ast::SymbolId, bool>,
    versions: HashMap<ast::SymbolId, usize>,
    depth: ScopeDepth,
    declared_discriminants: RefCell<HashMap<(ast::SymbolId, &'ast str), Discriminants<'ast>>>,
    #[cfg(test)]
    pub(super) index_builds: std::cell::Cell<usize>,
}

impl<'ast> Branches<'ast> {
    pub(super) fn record_reference(&mut self, node: ast::NodeId, symbol: ast::SymbolId) {
        if let Some(branch) = self.member_branch(symbol) {
            self.references.insert(node, branch);
        }
    }

    fn add(&mut self, region: ast::NodeId, symbol: ast::SymbolId, constraint: Constraint<'ast>) {
        let id = BranchId(self.constraints.len());
        if matches!(constraint, Constraint::InstanceOf(_)) {
            self.versions.entry(symbol).or_default();
        }
        self.constraints.push(Branch {
            symbol,
            constraint,
            base: None,
            version: 0,
            depth: self.depth,
        });
        self.regions.insert(region, id);
    }

    pub(super) fn enter(&mut self, kind: NodeKindData) {
        if let Some(depth) = self.depth_counter(kind) {
            *depth += 1;
        }
        let node = kind.node_id();
        if let Some(id) = self.regions.remove(&node) {
            let symbol = self.constraints[id.0].symbol;
            let parent = self.active.insert(symbol, id);
            let base = parent.and_then(|parent| self.type_base(parent));
            let branch = &mut self.constraints[id.0];
            branch.base = base;
            branch.version = self.versions.get(&symbol).copied().unwrap_or_default();
            branch.depth = self.depth;
            self.scopes.push((node, symbol, parent));
        }
    }

    pub(super) fn leave(&mut self, kind: NodeKindData) {
        if let Some(&(region, symbol, parent)) = self.scopes.last()
            && kind.node_id() == region
        {
            self.scopes.pop();
            if let Some(parent) = parent {
                self.active.insert(symbol, parent);
            } else {
                self.active.remove(&symbol);
            }
        }
        if let Some(depth) = self.depth_counter(kind) {
            *depth -= 1;
        }
    }

    fn depth_counter(&mut self, kind: NodeKindData) -> Option<&mut usize> {
        match kind {
            NodeKindData::Function(_)
            | NodeKindData::TsFunction(_)
            | NodeKindData::ArrowFunctionExpression(_) => Some(&mut self.depth.function),
            NodeKindData::WhileStatement(_)
            | NodeKindData::DoWhileStatement(_)
            | NodeKindData::ForStatement(_)
            | NodeKindData::ForInStatement(_)
            | NodeKindData::ForOfStatement(_) => Some(&mut self.depth.repetition),
            _ => None,
        }
    }

    pub(super) fn is_active(&self) -> bool {
        !self.active.is_empty()
    }

    pub(super) fn member_branch(&self, symbol: ast::SymbolId) -> Option<BranchId> {
        let &id = self.active.get(&symbol)?;
        let branch = &self.constraints[id.0];
        match branch.constraint {
            Constraint::Tag { .. } | Constraint::Predicate(_) => Some(id),
            Constraint::InstanceOf(_)
                if branch.depth == self.depth
                    && self.versions.get(&symbol) == Some(&branch.version) =>
            {
                Some(id)
            }
            _ => None,
        }
    }

    pub(super) fn tracks_writes(&self) -> bool {
        !self.versions.is_empty() && self.is_active()
    }

    fn write(&mut self, symbol: ast::SymbolId) {
        if let Some(version) = self.versions.get_mut(&symbol) {
            *version += 1;
        }
    }

    pub(super) fn is_non_callable(&self, symbol: ast::SymbolId) -> bool {
        self.active
            .get(&symbol)
            .is_some_and(|id| matches!(self.constraints[id.0].constraint, Constraint::NonCallable))
    }

    pub(super) fn member(&self, id: BranchId) -> Option<&'ast str> {
        match self.constraints[id.0].constraint {
            Constraint::Tag { member, .. } => Some(member),
            _ => None,
        }
    }

    pub(super) fn symbol(&self, id: BranchId) -> ast::SymbolId {
        self.constraints[id.0].symbol
    }

    pub(super) fn type_base(&self, id: BranchId) -> Option<BranchId> {
        let branch = &self.constraints[id.0];
        match branch.constraint {
            Constraint::Predicate(_) | Constraint::InstanceOf(_) => Some(id),
            _ => branch.base,
        }
    }

    pub(super) fn select(&self, id: BranchId, index: &Discriminants<'ast>) -> TypeView {
        let Constraint::Tag { ref values, .. } = self.constraints[id.0].constraint else {
            return TypeView::Unknown;
        };
        let query = TypeQuery::new();
        let types = self.tags[values.clone()]
            .iter()
            .filter_map(|tag| index.get(tag))
            .flatten()
            .map(|ty| query.clone_view(ty))
            .collect();
        combine_result_types(types)
    }
}

pub(super) type Discriminants<'ast> = HashMap<&'ast str, Vec<TypeView>>;

impl<'ast> Analysis<'_, 'ast> {
    pub(super) fn reference_type(
        &self,
        identifier: IdentifierReference,
        symbol: ast::SymbolId,
        substitution: &Substitution,
        query: &TypeQuery<'ast>,
    ) -> TypeView {
        let branch = self
            .narrowing
            .references
            .get(&identifier.node_id())
            .copied();
        let shared = branch.filter(|&branch| {
            self.declarations_complete
                && substitution.is_empty()
                && self.narrowing.type_base(branch).is_none()
        });
        let key =
            shared.and_then(|branch| self.narrowing.member(branch).map(|name| (symbol, name)));
        if let (Some(branch), Some(key)) = (branch, key)
            && let Some(index) = self.narrowing.declared_discriminants.borrow().get(&key)
        {
            return self.narrowing.select(branch, index);
        }
        let declared = self.value_space_view(symbol, &[], substitution, query);
        let Some(branch) = branch else {
            return declared;
        };
        let base = self
            .narrowing
            .type_base(branch)
            .map(|base| self.narrowed_type(base, query));
        if let Some(member) = self.narrowing.member(branch)
            && let Some(index) = base
                .as_ref()
                .and_then(|base| self.index_discriminant(base, member, query))
                .or_else(|| self.index_discriminant(&declared, member, query))
        {
            let narrowed = self.narrowing.select(branch, &index);
            // The index owns declaration facts, never a summary still being inferred.
            // Generic instantiations keep their caller's substitution and bypass it.
            if let Some(key) = key
                && query.can_cache()
            {
                self.narrowing
                    .declared_discriminants
                    .borrow_mut()
                    .insert(key, index);
            }
            return if base.is_some() {
                super::types::refine_type(declared, narrowed)
            } else {
                narrowed
            };
        }
        match base {
            Some(base) => super::types::refine_type(declared, base),
            None => declared,
        }
    }

    fn stable_binding(&mut self, expression: Expr) -> Option<ast::SymbolId> {
        let identifier = unparenthesized(self.ast, expression).as_identifier_reference(self.ast)?;
        let symbol = self.identifier_symbol(identifier)?;
        let stable = *self
            .narrowing
            .stable_bindings
            .entry(symbol)
            .or_insert_with(|| {
                self.binder
                    .uses(symbol)
                    .iter()
                    .all(|&reference| !self.binder.reference(reference).flags.is_write())
            });
        stable.then_some(symbol)
    }

    fn discriminant(&mut self, expression: Expr) -> Option<(ast::SymbolId, &'ast str)> {
        let member = unparenthesized(self.ast, expression).as_member_expression(self.ast)?;
        if member.computed(self.ast) || member.optional(self.ast) {
            return None;
        }
        let name = member.property(self.ast).as_identifier_name(self.ast)?;
        let symbol = self.stable_binding(member.object(self.ast))?;
        Some((symbol, self.ast.get_utf8(name.name(self.ast))))
    }

    pub(super) fn collect_comparison_branch(&mut self, test: Expr, region: ast::NodeId) {
        let ast = self.ast;
        let test = match ast.expr_data(unparenthesized(ast, test)) {
            ExprData::CallExpression(call) => {
                self.collect_predicate_branch(call, region);
                return;
            }
            ExprData::BinaryExpression(test) => test,
            _ => return,
        };
        if test.operator(ast) == BinaryOperator::Instanceof {
            if let Some(value) = unparenthesized(ast, test.left(ast)).as_identifier_reference(ast)
                && let Some(symbol) = self.identifier_symbol(value)
                && let Some(class) = unparenthesized(ast, test.right(ast))
                    .as_identifier_reference(ast)
                    .and_then(|class| self.identifier_symbol(class))
                    .filter(|&class| self.binder.symbol(class).flags.contains(SymbolFlags::CLASS))
            {
                self.narrowing
                    .add(region, symbol, Constraint::InstanceOf(class));
            }
            return;
        }
        if test.operator(ast) != BinaryOperator::StrictEqual {
            return;
        }
        let mut left = test.left(ast);
        let mut right = test.right(ast);
        if string_value(ast, left).is_some() {
            std::mem::swap(&mut left, &mut right);
        }
        let Some(value) = string_value(ast, right) else {
            return;
        };
        if let Some((symbol, member)) = self.discriminant(left) {
            let start = self.narrowing.tags.len();
            self.narrowing.tags.push(value);
            self.narrowing.add(
                region,
                symbol,
                Constraint::Tag {
                    member,
                    values: start..start + 1,
                },
            );
        } else if matches!(
            value,
            "string" | "number" | "boolean" | "bigint" | "symbol" | "undefined"
        ) && let Some(unary) = unparenthesized(ast, left).as_unary_expression(ast)
            && unary.operator(ast) == UnaryOperator::Typeof
            && let Some(symbol) = self.stable_binding(unary.argument(ast))
        {
            self.narrowing.add(region, symbol, Constraint::NonCallable);
        }
    }

    fn collect_predicate_branch(&mut self, call: CallExpression, region: ast::NodeId) {
        let ast = self.ast;
        let Some(callee) = unparenthesized(ast, call.callee(ast))
            .as_identifier_reference(ast)
            .and_then(|name| self.identifier_symbol(name))
        else {
            return;
        };
        if !self
            .binder
            .symbol(callee)
            .flags
            .contains(SymbolFlags::FUNCTION)
            || (self.types.function_declaration_counts.get(callee).is_some()
                && self.predicate_type(callee).is_none())
        {
            return;
        }
        let arguments = call.arguments(ast);
        if arguments.len() == 1
            && let Some(argument) = arguments.get_node(ast, 0).and_then(|arg| arg.as_expr(ast))
            && let Some(symbol) = self.stable_binding(argument)
        {
            self.narrowing
                .add(region, symbol, Constraint::Predicate(callee));
        }
    }

    fn predicate_type(&self, callee: ast::SymbolId) -> Option<TsType> {
        let ast = self.ast;
        if self.types.function_declaration_counts.get(callee) != Some(&1) {
            return None;
        }
        let ResultSource::Type(result) = *self.types.function_results.get(callee)? else {
            return None;
        };
        let TsTypeData::TsTypePredicate(predicate) = ast.ts_type_data(result) else {
            return None;
        };
        if predicate.asserts(ast) {
            return None;
        }
        let name = predicate.parameter_name(ast).as_identifier_name(ast)?;
        let first = self
            .types
            .function_parameters
            .get(&callee)?
            .items(ast)
            .get_node(ast, 0)?
            .as_formal_parameter(ast)?
            .pattern(ast)
            .as_binding_identifier(ast)?;
        if ast.get_utf8(first.name(ast)) != ast.get_utf8(name.name(ast)) {
            return None;
        }
        Some(predicate.type_annotation(ast)?.type_annotation(ast))
    }

    pub(super) fn narrowed_type(&self, branch: BranchId, query: &TypeQuery<'ast>) -> TypeView {
        match self.narrowing.constraints[branch.0].constraint {
            Constraint::Predicate(callee) => {
                self.predicate_type(callee).map_or(TypeView::Unknown, |ty| {
                    self.type_view_from_type(ty, &Vec::new(), query)
                })
            }
            Constraint::InstanceOf(class) => self.type_space_view(class, &[], &Vec::new(), query),
            _ => TypeView::Unknown,
        }
    }

    pub(super) fn observe_guarded_write(
        &mut self,
        identifier: IdentifierReference,
        reference: ast::ReferenceId,
    ) {
        if !self.narrowing.tracks_writes() {
            return;
        }
        let reference = self.binder.reference(reference);
        if !reference.flags.is_write() {
            return;
        }
        if let Some(NodeKindData::AssignmentExpression(assignment)) =
            self.walk.parents.last().copied()
            && self.assignment_identifier(assignment) == Some(identifier)
        {
            // The store happens after evaluation of the right-hand side.
            return;
        }
        if let Some(symbol) = reference.resolution().symbol() {
            self.narrowing.write(symbol);
        }
    }

    pub(super) fn finish_guarded_assignment(&mut self, assignment: AssignmentExpression) {
        if self.narrowing.tracks_writes()
            && let Some(identifier) = self.assignment_identifier(assignment)
            && let Some(symbol) = self.identifier_symbol(identifier)
        {
            self.narrowing.write(symbol);
        }
    }

    fn assignment_identifier(
        &self,
        assignment: AssignmentExpression,
    ) -> Option<IdentifierReference> {
        let ast = self.ast;
        if assignment.operator(ast) != AssignmentOperator::Assign {
            return None;
        }
        assignment
            .left(ast)
            .as_simple_assignment_target(ast)?
            .as_identifier_reference(ast)
    }

    pub(super) fn collect_switch_branches(&mut self, switch: SwitchStatement) {
        let ast = self.ast;
        let Some((symbol, member)) = self.discriminant(switch.discriminant(ast)) else {
            return;
        };
        let mut start = self.narrowing.tags.len();
        let mut known = true;
        for case in nodes(ast, switch.cases(ast)) {
            if let Some(tag) = case.test(ast).and_then(|test| string_value(ast, test)) {
                self.narrowing.tags.push(tag);
            } else {
                known = false;
            }
            let consequent = case.consequent(ast);
            if known && !consequent.is_empty() {
                self.narrowing.add(
                    case.node_id(),
                    symbol,
                    Constraint::Tag {
                        member,
                        values: start..self.narrowing.tags.len(),
                    },
                );
            }
            if let Some(last) = nodes(ast, consequent).last() {
                // Empty cases share the next body. A nonempty fallthrough
                // can modify the value before reaching another case.
                known = ends_case(ast, last);
                start = self.narrowing.tags.len();
            }
        }
    }

    pub(super) fn index_discriminant(
        &self,
        value: &TypeView,
        member: &'ast str,
        query: &TypeQuery<'ast>,
    ) -> Option<Discriminants<'ast>> {
        // Keep discriminant indexing's own budget, independent of evaluating
        // the receiver, while propagating whether its facts can be retained.
        let index_query = TypeQuery::new();
        let index = self.build_discriminant_index(value, member, &index_query);
        query.depend_on(&index_query);
        index
    }

    fn build_discriminant_index(
        &self,
        value: &TypeView,
        member: &'ast str,
        query: &TypeQuery<'ast>,
    ) -> Option<Discriminants<'ast>> {
        let TypeView::Union(types) = value else {
            return None;
        };
        let mut pending: Vec<_> = types.iter().collect();
        let mut index: Discriminants<'ast> = HashMap::new();
        #[cfg(test)]
        self.narrowing
            .index_builds
            .set(self.narrowing.index_builds.get() + 1);
        while let Some(ty) = pending.pop() {
            if matches!(ty, TypeView::Nullish) {
                continue;
            }
            if let TypeView::Union(types) = ty {
                pending.extend(types.iter());
                continue;
            }
            let fact = self.lookup_member(ty, member, None, query)?.fact?;
            if !fact.modifiers.contains(SymbolModifiers::READONLY) {
                return None;
            }
            let tag = match fact.source? {
                TypeSource::Expr(expr) => string_value(self.ast, expr)?,
                TypeSource::Type(ty) => {
                    let TsTypeData::TsLiteralType(ty) = self.ast.ts_type_data(ty) else {
                        return None;
                    };
                    let TsLiteralData::StringLiteral(string) =
                        self.ast.ts_literal_data(ty.literal(self.ast))
                    else {
                        return None;
                    };
                    self.ast.get_wtf8(string.value(self.ast)).as_str()?
                }
                TypeSource::This(_)
                | TypeSource::Projection(_)
                | TypeSource::ContextualType(..)
                | TypeSource::Signatures(_) => return None,
            };
            let ty = query.clone_view(ty);
            if matches!(ty, TypeView::Unknown) {
                return None;
            }
            index.entry(tag).or_default().push(ty);
        }
        Some(index)
    }
}

fn string_value<'ast>(ast: &ast::Ast<'ast>, expression: Expr) -> Option<&'ast str> {
    let ExprData::StringLiteral(string) = ast.expr_data(unparenthesized(ast, expression)) else {
        return None;
    };
    ast.get_wtf8(string.value(ast)).as_str()
}

fn ends_case(ast: &ast::Ast<'_>, mut statement: ast::Stmt) -> bool {
    loop {
        match ast.stmt_data(statement) {
            StmtData::ReturnStatement(_)
            | StmtData::ThrowStatement(_)
            | StmtData::BreakStatement(_)
            | StmtData::ContinueStatement(_) => return true,
            StmtData::BlockStatement(block) => {
                let Some(last) = nodes(ast, block.body(ast)).last() else {
                    return false;
                };
                statement = last;
            }
            _ => return false,
        }
    }
}
