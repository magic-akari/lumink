use std::fmt::Write;

use lumink_core::{Mode, tokenize};
use lumink_language_go::Go;

fn last_call_kind(source: &str) -> &'static str {
    let document = tokenize(&mut Go, source, Mode::Combined).unwrap();
    let start = source.rfind("Found()").unwrap() as u32;
    let token = document
        .semantic_tokens()
        .iter()
        .find(|token| token.range.start == start)
        .unwrap();
    document.metadata().legend.token_types[token.kind.0 as usize]
}

#[test]
fn unrelated_diamonds_do_not_hide_a_unique_promoted_method() {
    for depth in [4, 8, 32, 128] {
        let mut source = String::from(
            "package sample\ntype A struct{}\nfunc (A) Found() {}\ntype C0 struct { A }\ntype L0 struct{}\ntype R0 struct{}\n",
        );
        for i in 1..=depth {
            writeln!(source, "type C{i} struct {{ C{} }}", i - 1).unwrap();
            writeln!(source, "type L{i} struct {{ L{}; R{} }}", i - 1, i - 1).unwrap();
            writeln!(source, "type R{i} struct {{ L{}; R{} }}", i - 1, i - 1).unwrap();
        }
        writeln!(
            source,
            "type Outer struct {{ L{depth}; C{depth} }}\nfunc test(x Outer) {{ x.Found() }}"
        )
        .unwrap();
        assert_eq!(last_call_kind(&source), "method", "depth {depth}");
    }
}

#[test]
fn shared_paths_remain_ambiguous_but_shallower_methods_win() {
    let prefix = "package sample\ntype A struct{}\nfunc (A) Found() {}\ntype B struct { A }\ntype C struct { A }\n";
    let ambiguous =
        format!("{prefix}type Outer struct {{ B; C }}\nfunc test(x Outer) {{ x.Found() }}");
    assert_eq!(last_call_kind(&ambiguous), "function");
    let shallow =
        format!("{prefix}type Outer struct {{ A; B; C }}\nfunc test(x Outer) {{ x.Found() }}");
    assert_eq!(last_call_kind(&shallow), "method");
}

#[test]
fn recursive_embedding_terminates_without_a_search_budget() {
    let source = "package sample\ntype Link struct { *Link }\nfunc test(x Link) { x.Found() }";
    assert_eq!(last_call_kind(source), "function");
}

#[test]
fn interface_embedding_combines_compatible_methods_without_struct_ambiguity() {
    let source = "package sample\ntype A interface { Found() }\ntype B interface { A }\ntype C interface { A }\ntype Outer interface { B; C }\nfunc test(x Outer) { x.Found() }";
    assert_eq!(last_call_kind(source), "method");
}
