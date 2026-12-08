//! The single read-only boundary required by SWC's AST handle API.

use swc_next_ecma_ast::{Ast, AstCtx};

#[expect(
    unsafe_code,
    reason = "SWC requires an explicit AST inspection boundary"
)]
pub(crate) fn read<'ctx, 'ast>(context: &'ctx AstCtx<'ast>) -> &'ctx Ast<'ast> {
    // SAFETY: Only this crate's collectors use the returned AST. Every handle
    // originates from this tree's root traversal or its own semantic binding;
    // collectors never edit the tree or accept handles from callers. The shared
    // context borrow keeps its storage alive and prevents mutation throughout
    // collection. Only source ranges and owned token data leave the adapter.
    unsafe { context.ast() }
}
