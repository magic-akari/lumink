//! Small monotone facts used only for highlighting callable values and members.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

pub(super) type ValueId = usize;
type TableId = usize;

/// Runtime string and numeric keys occupy different Lua table entries.
#[derive(Clone, Eq, Ord, PartialEq, PartialOrd)]
pub(super) enum FieldKey {
    String(String),
    Number(String),
}

impl From<String> for FieldKey {
    fn from(value: String) -> Self {
        Self::String(value)
    }
}

#[derive(Clone, Copy, Eq, Ord, PartialEq, PartialOrd)]
enum TableSlot {
    Field(usize),
    Items,
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
enum Evidence {
    Table(TableId),
    Function(ValueId),
}

#[derive(Default)]
struct Value {
    evidence: BTreeSet<Evidence>,
    users: BTreeSet<ValueId>,
    reads: Vec<(TableSlot, ValueId)>,
    writes: Vec<(TableSlot, ValueId)>,
    calls: Vec<ValueId>,
}

#[derive(Default)]
pub(super) struct Values {
    values: Vec<Value>,
    tables: Vec<BTreeMap<TableSlot, ValueId>>,
    keys: BTreeMap<FieldKey, usize>,
    pending: VecDeque<(ValueId, Evidence)>,
}

impl Values {
    pub fn unknown(&mut self) -> ValueId {
        let id = self.values.len();
        self.values.push(Value::default());
        id
    }

    pub fn table(&mut self) -> ValueId {
        let id = self.unknown();
        let table = self.tables.len();
        self.tables.push(BTreeMap::new());
        self.add(id, Evidence::Table(table));
        id
    }

    pub fn function(&mut self, returns: ValueId) -> ValueId {
        let id = self.unknown();
        self.add(id, Evidence::Function(returns));
        id
    }

    pub fn copy(&mut self, source: ValueId, target: ValueId) {
        if source == target || !self.values[source].users.insert(target) {
            return;
        }
        let (source_value, target_value) = if source < target {
            let (before, after) = self.values.split_at_mut(target);
            (&before[source], &mut after[0])
        } else {
            let (before, after) = self.values.split_at_mut(source);
            (&after[0], &mut before[target])
        };
        for &fact in &source_value.evidence {
            target_value.add(target, fact, &mut self.pending);
        }
    }

    pub fn read(&mut self, base: ValueId, key: FieldKey) -> ValueId {
        let member = self.key(key);
        self.read_member(base, member)
    }

    pub fn read_items(&mut self, base: ValueId) -> ValueId {
        self.read_member(base, TableSlot::Items)
    }

    fn read_member(&mut self, base: ValueId, key: TableSlot) -> ValueId {
        let target = self.unknown();
        self.values[base].reads.push((key, target));
        let tables: Vec<_> = self.values[base].evidence.iter().copied().collect();
        for fact in tables {
            if let Evidence::Table(table) = fact {
                let member = self.member(table, key);
                self.copy(member, target);
            }
        }
        target
    }

    pub fn write(&mut self, base: ValueId, key: FieldKey, value: ValueId) {
        let member = self.key(key);
        self.write_member(base, member, value);
    }

    pub fn write_items(&mut self, base: ValueId, value: ValueId) {
        self.write_member(base, TableSlot::Items, value);
    }

    fn write_member(&mut self, base: ValueId, key: TableSlot, value: ValueId) {
        self.values[base].writes.push((key, value));
        let tables: Vec<_> = self.values[base].evidence.iter().copied().collect();
        for fact in tables {
            if let Evidence::Table(table) = fact {
                self.assign_member(table, key, value);
            }
        }
    }

    fn assign_member(&mut self, table: TableId, key: TableSlot, source: ValueId) {
        let member = self.member(table, key);
        self.copy(source, member);
        if key != TableSlot::Items {
            let items = self.member(table, TableSlot::Items);
            self.copy(source, items);
        }
    }

    fn key(&mut self, key: FieldKey) -> TableSlot {
        let next = self.keys.len();
        TableSlot::Field(*self.keys.entry(key).or_insert(next))
    }

    pub fn call(&mut self, base: ValueId) -> ValueId {
        let target = self.unknown();
        self.values[base].calls.push(target);
        let functions: Vec<_> = self.values[base].evidence.iter().copied().collect();
        for fact in functions {
            if let Evidence::Function(returns) = fact {
                self.copy(returns, target);
            }
        }
        target
    }

    pub fn is_function(&self, value: ValueId) -> bool {
        self.values[value]
            .evidence
            .iter()
            .any(|fact| matches!(fact, Evidence::Function(_)))
    }

    fn add(&mut self, value: ValueId, fact: Evidence) {
        self.values[value].add(value, fact, &mut self.pending);
    }

    fn member(&mut self, table: TableId, key: TableSlot) -> ValueId {
        if let Some(&id) = self.tables[table].get(&key) {
            return id;
        }
        let id = self.unknown();
        self.tables[table].insert(key, id);
        id
    }

    pub fn solve(&mut self) {
        while let Some((value, fact)) = self.pending.pop_front() {
            // Propagation mutates other nodes' facts, never this node's users.
            // Split the arena so neither an adjacency set nor its names need copying.
            let (before, after) = self.values.split_at_mut(value);
            let (current, after) = after.split_first_mut().expect("queued value exists");
            for &user in &current.users {
                let target = if user < value {
                    &mut before[user]
                } else {
                    &mut after[user - value - 1]
                };
                target.add(user, fact, &mut self.pending);
            }
            match fact {
                Evidence::Table(table) => {
                    for index in 0..self.values[value].reads.len() {
                        let (key, target) = self.values[value].reads[index];
                        let member = self.member(table, key);
                        self.copy(member, target);
                    }
                    for index in 0..self.values[value].writes.len() {
                        let (key, source) = self.values[value].writes[index];
                        self.assign_member(table, key, source);
                    }
                }
                Evidence::Function(returns) => {
                    for index in 0..self.values[value].calls.len() {
                        let target = self.values[value].calls[index];
                        self.copy(returns, target);
                    }
                }
            }
        }
    }
}

impl Value {
    fn add(&mut self, id: ValueId, fact: Evidence, pending: &mut VecDeque<(ValueId, Evidence)>) {
        if self.evidence.insert(fact) {
            pending.push_back((id, fact));
        }
    }
}
