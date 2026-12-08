//! Share read-only prerequisite events without changing semantic execution order.

use emmylua_parser::{LuaSyntaxNode, LuaSyntaxToken};

pub(crate) trait Pass {
    fn node(&mut self, _node: &LuaSyntaxNode) {}
    fn token(&mut self, _token: &LuaSyntaxToken) {}
}

impl Pass for () {}

impl<A: Pass, B: Pass> Pass for (A, B) {
    fn node(&mut self, node: &LuaSyntaxNode) {
        self.0.node(node);
        self.1.node(node);
    }

    fn token(&mut self, token: &LuaSyntaxToken) {
        self.0.token(token);
        self.1.token(token);
    }
}

pub(crate) fn collect(root: &LuaSyntaxNode, passes: &mut impl Pass) {
    for element in root.descendants_with_tokens() {
        match element {
            emmylua_parser::LuaSyntaxElement::Node(node) => passes.node(&node),
            emmylua_parser::LuaSyntaxElement::Token(token) => passes.token(&token),
        }
    }
}
