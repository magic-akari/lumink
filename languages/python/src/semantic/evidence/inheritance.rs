//! Cached C3 orders for the resolved, file-local class graph.

use std::collections::{HashMap, HashSet};

use super::ScopeId;

type OrderId = usize;

enum Order {
    // Single inheritance shares its tail without copying an ancestor list.
    Chain {
        class: ScopeId,
        parent: Option<OrderId>,
    },
    Multiple(Box<[ScopeId]>),
}

#[derive(Default)]
pub(super) struct ClassOrders {
    nodes: Vec<Order>,
    classes: HashMap<ScopeId, OrderId>,
}

pub(super) struct OrderCursor {
    order: Option<OrderId>,
    offset: usize,
}

impl ClassOrders {
    pub(super) fn get(&self, class: ScopeId) -> Option<OrderId> {
        self.classes.get(&class).copied()
    }

    pub(super) fn cursor(&self, order: OrderId) -> OrderCursor {
        OrderCursor {
            order: Some(order),
            offset: 0,
        }
    }

    pub(super) fn next(&self, cursor: &mut OrderCursor) -> Option<ScopeId> {
        match &self.nodes[cursor.order?] {
            Order::Chain { class, parent } => {
                cursor.order = *parent;
                Some(*class)
            }
            Order::Multiple(classes) => {
                let class = classes.get(cursor.offset).copied();
                cursor.offset += usize::from(class.is_some());
                class
            }
        }
    }

    pub(super) fn resolve(
        &mut self,
        class: ScopeId,
        bases: &HashMap<ScopeId, Vec<ScopeId>>,
    ) -> Option<OrderId> {
        let mut pending = vec![(class, false)];
        let mut active = HashSet::new();
        while let Some((class, finish)) = pending.pop() {
            if self.get(class).is_some() {
                continue;
            }
            let parents = bases.get(&class).map_or(&[][..], Vec::as_slice);
            if !finish {
                if !active.insert(class) {
                    return None;
                }
                pending.push((class, true));
                pending.extend(parents.iter().rev().map(|&parent| (parent, false)));
                continue;
            }
            active.remove(&class);
            let order = match parents {
                [] => Order::Chain {
                    class,
                    parent: None,
                },
                [parent] => Order::Chain {
                    class,
                    parent: Some(self.get(*parent)?),
                },
                _ => {
                    let mut sequences = Vec::with_capacity(parents.len() + 1);
                    for &parent in parents {
                        let mut cursor = self.cursor(self.get(parent)?);
                        sequences.push(std::iter::from_fn(|| self.next(&mut cursor)).collect());
                    }
                    sequences.push(parents.to_vec());
                    let mut classes = vec![class];
                    classes.extend(merge(&sequences));
                    Order::Multiple(classes.into())
                }
            };
            self.classes.insert(class, self.nodes.len());
            self.nodes.push(order);
        }
        self.get(class)
    }
}

fn merge(sequences: &[Vec<ScopeId>]) -> Vec<ScopeId> {
    let mut offsets = vec![0; sequences.len()];
    // Membership in all tails is maintained once per consumed entry. Choosing
    // a C3 head must not rescan every remaining ancestor list for each class.
    let mut tails = HashMap::<ScopeId, usize>::new();
    for sequence in sequences {
        for &class in sequence.iter().skip(1) {
            *tails.entry(class).or_default() += 1;
        }
    }
    let mut result = Vec::new();
    while sequences.iter().zip(&offsets).any(|(s, &i)| i < s.len()) {
        let Some(head) = sequences
            .iter()
            .zip(&offsets)
            .filter_map(|(s, &i)| s.get(i))
            .find(|&&head| tails.get(&head).is_none_or(|&count| count == 0))
            .copied()
        else {
            // Pyrefly retains this resolved prefix for semantic queries while
            // recovering from a nonlinearizable inheritance declaration.
            break;
        };
        result.push(head);
        for (sequence, offset) in sequences.iter().zip(&mut offsets) {
            if sequence.get(*offset) == Some(&head) {
                *offset += 1;
                if let Some(next) = sequence.get(*offset) {
                    *tails
                        .get_mut(next)
                        .expect("the next head was counted in a tail") -= 1;
                }
            }
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn order(graph: &[(ScopeId, &[ScopeId])], root: ScopeId) -> Option<Vec<ScopeId>> {
        let graph = graph
            .iter()
            .map(|&(id, parents)| (id, parents.to_vec()))
            .collect();
        let mut orders = ClassOrders::default();
        let id = orders.resolve(root, &graph)?;
        let mut cursor = orders.cursor(id);
        Some(std::iter::from_fn(|| orders.next(&mut cursor)).collect())
    }

    #[test]
    fn c3_defers_a_shared_ancestor_until_both_children() {
        assert_eq!(
            order(&[(0, &[]), (1, &[0]), (2, &[0]), (3, &[1, 2])], 3),
            Some(vec![3, 1, 2, 0])
        );
    }

    #[test]
    fn conflicting_orders_keep_the_resolved_recovery_prefix() {
        assert_eq!(
            order(
                &[(0, &[]), (1, &[]), (2, &[0, 1]), (3, &[1, 0]), (4, &[2, 3])],
                4
            ),
            Some(vec![4, 2, 3])
        );
        assert_eq!(order(&[(0, &[]), (1, &[0, 0])], 1), Some(vec![1]));
    }

    #[test]
    fn cyclic_inheritance_has_no_ancestor_order() {
        assert_eq!(order(&[(0, &[1]), (1, &[0])], 0), None);
    }

    #[test]
    fn deep_single_inheritance_builds_and_drops_without_recursion_or_tail_copies() {
        let count = 10_000usize;
        let graph = (0..count)
            .map(|id| (id, id.checked_sub(1).into_iter().collect()))
            .collect();
        let mut orders = ClassOrders::default();
        let id = orders.resolve(count - 1, &graph).unwrap();
        let mut cursor = orders.cursor(id);
        assert!(std::iter::from_fn(|| orders.next(&mut cursor)).eq((0..count).rev()));
        assert_eq!(orders.nodes.len(), count);
    }
}
