//! Resolve native expression/type ambiguity using declared name roles.

use std::collections::HashMap;

use gosyn::ast::Expression;
use gosyn::token::Operator;

/// Request-local AST identities; the pointers are keys and never dereferenced.
#[derive(Default)]
pub(super) struct TypeContext {
    known: HashMap<*const Expression, TypeRoot>,
    path: Vec<*const Expression>,
}

#[derive(Clone, Copy)]
enum TypeRoot {
    // The collection boundary checks UTF-8 length; scalar positions also fit u32.
    Name { position: u32, is_type: bool },
    Structural(bool),
}

impl TypeRoot {
    fn is_type(self) -> bool {
        match self {
            Self::Name { is_type, .. } | Self::Structural(is_type) => is_type,
        }
    }
}

impl TypeContext {
    pub(super) fn is_type(
        &mut self,
        mut expression: &Expression,
        mut type_name: impl FnMut(usize) -> bool,
    ) -> bool {
        let result = loop {
            let key = std::ptr::from_ref(expression);
            if let Some(&root) = self.known.get(&key) {
                break root;
            }
            self.path.push(key);
            expression = match expression {
                Expression::Ident(name) => {
                    break TypeRoot::Name {
                        position: name.pos as u32,
                        is_type: type_name(name.pos),
                    };
                }
                Expression::Selector(selector) => {
                    break TypeRoot::Name {
                        position: selector.sel.pos as u32,
                        is_type: type_name(selector.sel.pos),
                    };
                }
                Expression::Paren(paren) => &paren.expr,
                Expression::Index(index) => &index.left,
                Expression::IndexList(index) => &index.left,
                Expression::Star(pointer) => &pointer.right,
                Expression::TypePointer(pointer) => &pointer.typ,
                Expression::Operation(operation)
                    if operation.op == Operator::Star && operation.y.is_none() =>
                {
                    &operation.x
                }
                Expression::TypeMap(_)
                | Expression::TypeArray(_)
                | Expression::TypeSlice(_)
                | Expression::TypeFunction(_)
                | Expression::TypeStruct(_)
                | Expression::TypeChannel(_)
                | Expression::TypeInterface(_) => break TypeRoot::Structural(true),
                _ => break TypeRoot::Structural(false),
            };
        };
        for key in self.path.drain(..) {
            self.known.insert(key, result);
        }
        result.is_type()
    }

    /// Keep the structural paths while replacing the previous phase's name
    /// evidence. Semantic binding and syntax fallback names are distinct queries.
    pub(super) fn reclassify(&mut self, mut type_name: impl FnMut(usize) -> bool) {
        for root in self.known.values_mut() {
            if let TypeRoot::Name { position, is_type } = root {
                *is_type = type_name(*position as usize);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use gosyn::ast::{Ident, StarExpression};

    use super::*;

    #[test]
    fn shared_paths_replace_name_evidence_at_the_phase_boundary() {
        let expression = Expression::Star(StarExpression {
            pos: 4,
            right: Box::new(Expression::Ident(Ident {
                pos: 5,
                name: "Unresolved".to_owned(),
            })),
        });
        let mut context = TypeContext::default();
        assert!(!context.is_type(&expression, |_| false));
        // The semantic phase keeps its first answer even if the caller changes
        // evidence. Syntax then resolves the same cached path using final facts.
        assert!(!context.is_type(&expression, |_| panic!("path was already queried")));
        context.reclassify(|position| position == 5);
        assert!(context.is_type(&expression, |_| panic!("structural path was discarded")));
    }
}
