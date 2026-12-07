use super::{ScopeTheme, StylePatch, VscodeSelector};
use crate::ColorPatch;

fn color(tag: u8) -> ColorPatch {
    ColorPatch::Set([0x10, 0, tag, 255])
}

fn fg(tag: u8) -> StylePatch {
    StylePatch {
        foreground: color(tag),
        ..StylePatch::default()
    }
}

fn prepare(rules: &[(&str, StylePatch)]) -> ScopeTheme {
    let entries = rules
        .iter()
        .map(|&(s, p)| (VscodeSelector::parse(s).unwrap(), p))
        .collect::<Vec<_>>();
    ScopeTheme::new(&entries)
}

// Expected winners were also evaluated by vscode-textmate 9.3.2 with both
// declaration orders. Only duplicate paths use source order to break a tie.
#[test]
fn scope_ranking_matches_the_editor() {
    for reverse in [false, true] {
        let cases: &[(&str, &str, &[&str], u8)] = &[
            ("zz kid", "aa kid", &["zz", "aa", "kid"], 2),
            ("aa > kid", "aa kid", &["aa", "kid"], 1),
            ("aa > kid", "aa kid", &["aa", "wrapper", "kid"], 2),
            ("aa > kid", "aa kid", &["aax", "kid"], 0),
            (
                "long aa kid",
                "b aaaa kid",
                &["long", "b", "aaaa", "aa", "kid"],
                2,
            ),
            ("long aa kid", "kid.deep", &["long", "aa", "kid.deep"], 2),
            (
                "aa kid",
                "aa kid, other",
                &["aa", "kid"],
                if reverse { 1 } else { 2 },
            ),
            ("kid", "kid.ts", &["kid.tsx"], 1),
            (
                "source.js variable",
                "source.ts variable",
                &["source.ts", "source.js", "variable"],
                1,
            ),
        ];
        for &(first, second, stack, expected) in cases {
            let mut rules = [(first, fg(1)), (second, fg(2))];
            if reverse {
                rules.reverse();
            }
            let result = prepare(&rules).style(stack);
            assert_eq!(
                result,
                if expected == 0 {
                    StylePatch::default()
                } else {
                    fg(expected)
                },
                "{rules:?} {stack:?}"
            );
        }
    }
}

#[test]
fn contextual_rules_inherit_only_their_own_prefix_chain() {
    let bg = |tag| StylePatch {
        background: color(tag),
        ..StylePatch::default()
    };
    let patch = StylePatch {
        bold: Some(true),
        ..StylePatch::default()
    };
    let theme = prepare(&[
        ("kid", bg(1)),
        ("aa kid", fg(2)),
        ("kid.sub", bg(3)),
        ("aa kid.sub", patch),
    ]);
    // The contextual path already existed at "kid", before "kid.sub" changed the main background.
    assert_eq!(
        theme.style(&["aa", "kid.sub.more"]),
        bg(1).overlay(fg(2)).overlay(patch)
    );
    assert_eq!(theme.style(&["bb", "kid.sub.more"]), bg(3));
    let theme = prepare(&[("aa kid", fg(2)), ("kid.sub", bg(3))]);
    assert_eq!(theme.style(&["aa", "kid.sub"]), bg(3));
}

#[test]
fn all_six_fields_flow_down_the_scope_stack_and_can_be_reset() {
    let outer = StylePatch {
        foreground: color(1),
        background: color(2),
        bold: Some(true),
        italic: Some(true),
        underline: Some(false),
        strikethrough: Some(false),
    };
    let inner = StylePatch {
        foreground: ColorPatch::Document,
        italic: Some(false),
        strikethrough: Some(true),
        ..StylePatch::default()
    };
    let theme = prepare(&[
        ("source", outer),
        ("meta > leaf, other.leaf", inner),
        ("leaf:typescript", fg(3)),
    ]);
    assert_eq!(
        theme.style(&["source.ts", "meta.object", "leaf.ts"]),
        outer.overlay(inner)
    );
    assert_eq!(
        theme.style(&["source.ts", "meta.object", "nested", "leaf.ts"]),
        outer
    );
    assert_eq!(
        theme.style(&["source.ts", "other.leaf"]),
        outer.overlay(inner)
    );
    assert_eq!(theme.style(&["leaf:typescript"]), fg(3));
}
