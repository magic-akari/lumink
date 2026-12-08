//! Drive statically composed collectors through one read-only AST traversal.

use swc_next_ecma_ast::{Ast, NodeKindData, Visit};

/// Observe nodes without owning recursion or changing another collector's walk.
pub(crate) trait Pass {
    fn enter(&mut self, _node: NodeKindData) {}
    fn exit(&mut self, _node: NodeKindData) {}
}

impl Pass for () {}

impl<A: Pass, B: Pass> Pass for (A, B) {
    fn enter(&mut self, node: NodeKindData) {
        self.0.enter(node);
        self.1.enter(node);
    }

    fn exit(&mut self, node: NodeKindData) {
        self.1.exit(node);
        self.0.exit(node);
    }
}

pub(crate) fn collect(ast: &Ast<'_>, passes: &mut impl Pass) {
    Walker { ast, passes }.visit_program(ast.root_program());
}

struct Walker<'a, 'ast, P> {
    ast: &'a Ast<'ast>,
    passes: &'a mut P,
}

impl<'ast, P: Pass> Visit<'ast> for Walker<'_, 'ast, P> {
    fn ast(&self) -> &Ast<'ast> {
        self.ast
    }

    fn enter_node(&mut self, node: NodeKindData) {
        self.passes.enter(node);
    }

    fn leave_node(&mut self, node: NodeKindData) {
        self.passes.exit(node);
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use swc_next_allocator::Allocator;
    use swc_next_ecma_parser::{Lang, NoTokenParserConfig, Options, Parser};

    use super::*;

    #[derive(Default)]
    struct Trace {
        entered: HashSet<NodeKindData>,
        stack: Vec<NodeKindData>,
        events: Vec<(bool, NodeKindData)>,
    }

    impl Pass for Trace {
        fn enter(&mut self, node: NodeKindData) {
            assert!(self.entered.insert(node), "node entered twice: {node:?}");
            self.stack.push(node);
            self.events.push((true, node));
        }

        fn exit(&mut self, node: NodeKindData) {
            assert_eq!(self.stack.pop(), Some(node));
            self.events.push((false, node));
        }
    }

    #[test]
    fn composed_passes_receive_each_node_once_with_balanced_frames() {
        let allocator = Allocator::default();
        let parsed = Parser::init(
            &allocator,
            "const flags = /x+/giu; class Box<T> { value: T; method(value: T) { return () => value; } }",
            Options { lang: Lang::Ts, ..Options::default() },
            NoTokenParserConfig,
        ).parse();
        assert!(parsed.diagnostics.is_empty());
        let mut passes = (Trace::default(), Trace::default());
        collect(crate::ast::read(&parsed.ast), &mut passes);
        assert_eq!(passes.0.events, passes.1.events);
        assert!(passes.0.stack.is_empty());
        assert!(passes.1.stack.is_empty());
        assert!(
            passes
                .0
                .entered
                .iter()
                .any(|node| matches!(node, NodeKindData::RegExpLiteral(_)))
        );
        assert!(
            passes
                .0
                .entered
                .iter()
                .any(|node| matches!(node, NodeKindData::BindingIdentifier(_)))
        );
    }
}
