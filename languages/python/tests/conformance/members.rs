use std::fmt::Write;

use lumink_core::{Mode, Selector, Theme, compose, tokenize};
use lumink_language_python::Python;

use lumink_test_support::palette;

#[test]
fn local_members_shadow_ancestors_and_diamonds_follow_python_c3_order() {
    let source = "class A:\n    class member: pass\nclass B(A): pass\nclass C(A):\n    def member(self): pass\nclass D(B, C): pass\nclass Base:\n    def member(self): pass\nclass Local(Base):\n    member = unknown\ndiamond = D()\nlocal = Local()\ndiamond.member()\nlocal.member()\n";
    let document = tokenize(&mut Python, source, Mode::Combined).unwrap();
    let theme = Theme {
        semantic_rules: [
            ("method", "function.method"),
            ("class", "class"),
            ("property", "property"),
        ]
        .into_iter()
        .map(|(kind, color)| (Selector::parse(kind).unwrap(), palette::style(color).into()))
        .collect(),
        ..Theme::default()
    };
    let spans = compose(&document, &theme).unwrap();
    let mut snapshot = String::new();
    for expression in ["diamond.member()", "local.member()"] {
        let start = source.rfind(expression).unwrap() + expression.find('.').unwrap() + 1;
        let token = document
            .semantic_tokens()
            .iter()
            .find(|t| t.range.start as usize == start)
            .unwrap();
        let kind = document.metadata().legend.token_types[token.kind.0 as usize];
        let style = spans
            .iter()
            .find(|span| span.range.contains(&start))
            .unwrap()
            .style;
        let color = match style {
            style if style == palette::style("function.method") => "function.method",
            style if style == palette::style("property") => "property",
            style if style == palette::style("class") => "class",
            _ => panic!("unexpected diagnostic color"),
        };
        writeln!(snapshot, "{expression}: {kind} -> {color}").unwrap();
    }
    insta::assert_snapshot!(snapshot, @"
    diamond.member(): method -> function.method
    local.member(): property -> property
    ");
}
