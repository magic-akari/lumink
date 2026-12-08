//! Ordered definition events, lexical scopes, and resolved declaration facts.

use std::collections::{HashMap, HashSet};

use ruff_python_ast::Expr;
use ruff_text_size::TextRange;

use super::{Fact, declarations};

pub(super) type ScopeId = usize;
pub(super) type BindingId = usize;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum ScopeKind {
    Module,
    Class,
    Function,
    Lambda,
    Comprehension,
    Annotation,
    TypeAlias,
}

impl ScopeKind {
    fn function_like(self) -> bool {
        matches!(self, Self::Function | Self::Lambda | Self::Comprehension)
    }
}

pub(super) struct Scope<'ast> {
    pub(super) parent: Option<ScopeId>,
    pub(super) kind: ScopeKind,
    pub(super) globals: HashSet<&'ast str>,
    pub(super) nonlocals: HashSet<&'ast str>,
    pub(super) bindings: HashMap<&'ast str, Vec<BindingId>>,
}

impl<'ast> Scope<'ast> {
    pub(super) fn new(parent: Option<ScopeId>, kind: ScopeKind) -> Self {
        Self {
            parent,
            kind,
            globals: HashSet::new(),
            nonlocals: HashSet::new(),
            bindings: HashMap::new(),
        }
    }
}

#[derive(Clone, Copy)]
pub(super) enum Value<'ast> {
    Fixed(Fact),
    Forward(BindingId),
    Phi(usize),
    Absent,
    Class(ScopeId),
    Expression {
        expr: &'ast Expr,
        scope: ScopeId,
        order: usize,
        fallback: Fact,
    },
    Annotated {
        annotation: &'ast Expr,
        scope: ScopeId,
        fact: Fact,
    },
    Receiver {
        class: ScopeId,
        class_method: bool,
        fact: Fact,
    },
    Variadic {
        mapping: bool,
        fact: Fact,
    },
    Unknown,
    Module(&'ast str),
    Import {
        module: &'ast str,
        member: &'ast str,
        renamed: bool,
    },
}

pub(super) struct Binding<'ast> {
    pub(super) value: Value<'ast>,
    pub(super) order: usize,
}

pub(super) enum Occurrence<'ast> {
    Direct(TextRange, Fact),
    Attribute {
        range: TextRange,
        expr: &'ast Expr,
        scope: ScopeId,
        order: usize,
    },
    Definition(TextRange, BindingId),
    Reference {
        range: TextRange,
        scope: ScopeId,
        name: &'ast str,
        order: usize,
    },
}

pub(super) struct Bindings<'ast> {
    pub(super) scopes: Vec<Scope<'ast>>,
    pub(super) bindings: Vec<Binding<'ast>>,
    pub(super) fields: HashMap<(ScopeId, &'ast str), (ScopeId, &'ast Expr, usize)>,
    pub(super) bases: HashMap<ScopeId, Bases<'ast>>,
    pub(super) properties: HashSet<(ScopeId, &'ast str)>,
    pub(super) opaque_members: HashSet<(ScopeId, &'ast str)>,
    pub(super) phis: Vec<Vec<BindingId>>,
    changes: Vec<(ScopeId, &'ast str, BindingId, Option<BindingId>)>,
    pub(super) occurrences: Vec<Occurrence<'ast>>,
    order: usize,
}

impl<'ast> Bindings<'ast> {
    pub(super) fn new() -> Self {
        Self {
            scopes: vec![Scope::new(None, ScopeKind::Module)],
            bindings: Vec::new(),
            fields: HashMap::new(),
            bases: HashMap::new(),
            properties: HashSet::new(),
            opaque_members: HashSet::new(),
            phis: Vec::new(),
            changes: Vec::new(),
            occurrences: Vec::new(),
            order: 0,
        }
    }

    pub(super) fn scope(&mut self, parent: ScopeId, kind: ScopeKind) -> ScopeId {
        let id = self.scopes.len();
        self.scopes.push(Scope::new(Some(parent), kind));
        id
    }

    fn tick(&mut self) -> usize {
        let order = self.order;
        self.order += 1;
        order
    }

    pub(super) fn define(
        &mut self,
        mut scope: ScopeId,
        name: &'ast str,
        value: Value<'ast>,
    ) -> BindingId {
        if self.scopes[scope].globals.contains(name) {
            scope = 0;
        } else if self.scopes[scope].nonlocals.contains(name) {
            let mut parent = self.scopes[scope].parent;
            while let Some(id) = parent {
                if self.scopes[id].kind.function_like() {
                    scope = id;
                    break;
                }
                parent = self.scopes[id].parent;
            }
        }
        let order = self.tick() + 1;
        let id = self.bindings.len();
        self.bindings.push(Binding { value, order });
        let history = self.scopes[scope].bindings.entry(name).or_default();
        let previous = history.last().copied();
        history.push(id);
        self.changes.push((scope, name, id, previous));
        id
    }

    pub(super) fn reference(&mut self, range: TextRange, scope: ScopeId, name: &'ast str) {
        let order = self.tick();
        self.occurrences.push(Occurrence::Reference {
            range,
            scope,
            name,
            order,
        });
    }

    pub(super) fn direct(&mut self, range: TextRange, fact: Fact) {
        self.tick();
        self.occurrences.push(Occurrence::Direct(range, fact));
    }

    pub(super) fn definition(&mut self, range: TextRange, binding: BindingId) {
        self.occurrences
            .push(Occurrence::Definition(range, binding));
    }

    pub(super) fn basic_fact(&self, mut binding: BindingId) -> Option<Fact> {
        loop {
            match self.bindings[binding].value {
                Value::Fixed(fact)
                | Value::Annotated { fact, .. }
                | Value::Receiver { fact, .. }
                | Value::Variadic { fact, .. } => return Some(fact),
                Value::Class(_) => return Some(Fact::new(super::Kind::Class)),
                Value::Expression { fallback, .. } => return Some(fallback),
                Value::Unknown | Value::Absent => return None,
                Value::Forward(id) => binding = id,
                Value::Phi(index) => binding = *self.phis[index].first()?,
                Value::Module(_) => return Some(Fact::new(super::Kind::Namespace)),
                Value::Import {
                    module,
                    member,
                    renamed,
                } => {
                    let mut fact = declarations::lookup(module, member)
                        .unwrap_or(Fact::new(super::Kind::Variable));
                    if renamed {
                        fact.modifiers &= !super::DEFAULT_LIBRARY;
                    }
                    return Some(fact);
                }
            }
        }
    }

    pub(super) fn checkpoint(&self) -> (usize, usize) {
        (self.changes.len(), self.scopes.len())
    }

    pub(super) fn rollback(&mut self, checkpoint: (usize, usize)) -> Vec<FlowWrite<'ast>> {
        let mut writes: HashMap<(ScopeId, &'ast str), FlowWrite<'ast>> = HashMap::new();
        while self.changes.len() > checkpoint.0 {
            let Some((scope, name, value, prior)) = self.changes.pop() else {
                break;
            };
            if scope >= checkpoint.1 {
                continue;
            }
            writes
                .entry((scope, name))
                .and_modify(|write| write.prior = prior)
                .or_insert(FlowWrite {
                    scope,
                    name,
                    value,
                    prior,
                });
            self.flow_event(
                scope,
                name,
                prior.map(Value::Forward).unwrap_or(Value::Absent),
            );
        }
        writes.into_values().collect()
    }

    fn flow_event(&mut self, scope: ScopeId, name: &'ast str, value: Value<'ast>) {
        let order = self.tick() + 1;
        let id = self.bindings.len();
        self.bindings.push(Binding { value, order });
        self.scopes[scope]
            .bindings
            .entry(name)
            .or_default()
            .push(id);
    }

    pub(super) fn merge(&mut self, branches: Vec<Vec<FlowWrite<'ast>>>, loop_prior: bool) {
        let mut groups: HashMap<(ScopeId, &'ast str), Vec<BindingId>> = HashMap::new();
        for branch in branches {
            for write in branch {
                let target = if loop_prior {
                    write.prior.unwrap_or(write.value)
                } else {
                    write.value
                };
                groups
                    .entry((write.scope, write.name))
                    .or_default()
                    .push(target);
            }
        }
        for ((scope, name), targets) in groups {
            let value = if let [target] = targets.as_slice() {
                Value::Forward(*target)
            } else {
                let index = self.phis.len();
                self.phis.push(targets);
                Value::Phi(index)
            };
            self.define(scope, name, value);
        }
    }

    pub(super) fn now(&self) -> usize {
        self.order
    }

    pub(super) fn attribute(&mut self, range: TextRange, expr: &'ast Expr, scope: ScopeId) {
        let order = self.tick();
        self.occurrences.push(Occurrence::Attribute {
            range,
            expr,
            scope,
            order,
        });
    }

    pub(super) fn lookup_now(&self, scope: ScopeId, name: &str) -> Option<BindingId> {
        self.lookup(scope, name, self.order)
    }

    pub(super) fn value(&self, id: BindingId) -> Value<'ast> {
        self.bindings[id].value
    }

    pub(super) fn lookup(&self, mut scope: ScopeId, name: &str, order: usize) -> Option<BindingId> {
        let initial = self.scopes[scope].kind;
        let mut depth = 0;
        if self.scopes[scope].globals.contains(name) {
            return self.select(0, name, order, true);
        }
        if self.scopes[scope].nonlocals.contains(name) {
            let mut parent = self.scopes[scope].parent;
            while let Some(id) = parent {
                if self.scopes[id].kind.function_like()
                    && let Some(binding) = self.select(id, name, order, true)
                {
                    return Some(binding);
                }
                parent = self.scopes[id].parent;
            }
            return None;
        }
        loop {
            let current = &self.scopes[scope];
            let class_visible = current.kind != ScopeKind::Class
                || depth == 0
                || (depth == 1 && matches!(initial, ScopeKind::Annotation | ScopeKind::TypeAlias));
            if class_visible
                && let Some(binding) = self.select(
                    scope,
                    name,
                    order,
                    initial.function_like() || current.kind.function_like(),
                )
            {
                return Some(binding);
            }
            scope = current.parent?;
            depth += 1;
        }
    }

    fn select(&self, scope: ScopeId, name: &str, order: usize, future: bool) -> Option<BindingId> {
        let candidates = self.scopes[scope].bindings.get(name)?;
        let index = candidates.partition_point(|&id| self.bindings[id].order <= order);
        let id = index
            .checked_sub(1)
            .map(|index| candidates[index])
            .or_else(|| future.then(|| candidates[0]))?;
        if matches!(self.bindings[id].value, Value::Absent) {
            None
        } else {
            Some(id)
        }
    }
}

pub(super) struct FlowWrite<'ast> {
    scope: ScopeId,
    name: &'ast str,
    value: BindingId,
    prior: Option<BindingId>,
}

pub(super) struct Bases<'ast> {
    pub(super) scope: ScopeId,
    pub(super) order: usize,
    pub(super) expressions: Vec<&'ast Expr>,
}
