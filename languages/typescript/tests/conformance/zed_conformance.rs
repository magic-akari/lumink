use crate::support;

use std::{collections::BTreeMap, fs, ops::Range, path::Path};

use lumink_test_support::palette;
use support::highlight_roles;

fn assert_highlight_roles(input: &lumink_test_support::fixtures::Input, theme_keys: &[&str]) {
    use crate::upstream_syntax::Reference;
    use lumink_core::{Language, Mode, Theme, compose, tokenize};
    use lumink_language_typescript::TypeScript;
    use lumink_test_support::{fixtures, lsp};
    let record: serde_json::Value = serde_json::from_str(&input.read("zed", "json")).unwrap();
    let metadata = TypeScript::default().metadata();
    let tokens = serde_json::from_str(&input.read("tsgo", "json")).unwrap();
    let semantic = lsp::decode(&input.source, &tokens, metadata, lsp::Lengths::SingleLine).tokens;
    let reference = tokenize(
        &mut Reference::new(&record, semantic),
        &input.source,
        Mode::Combined,
    )
    .unwrap();
    let theme = Theme {
        document_style: palette::style("base").into(),
        styles: theme_keys
            .iter()
            .map(|&name| (name, palette::style(name).into()))
            .collect(),
        ..Theme::default()
    };
    let expected: Vec<_> = compose(&reference, &theme)
        .unwrap()
        .into_iter()
        .filter_map(|span| {
            theme_keys
                .iter()
                .copied()
                .find(|role| palette::style(role) == span.style)
                .map(|role| (span.range, role))
        })
        .collect();
    let actual = highlight_roles(&input.source, theme_keys);
    let mut a = vec!["base"; input.source.len()];
    let mut b = a.clone();
    for (range, role) in actual {
        a[range].fill(role);
    }
    for (range, role) in expected {
        b[range].fill(role);
    }
    let mut delta = String::new();
    let mut start = 0;
    while start < a.len() {
        let width = a[start..]
            .iter()
            .zip(&b[start..])
            .take_while(|&(ours, theirs)| *ours == a[start] && *theirs == b[start])
            .count();
        let end = start + width;
        if a[start] != b[start] {
            use std::fmt::Write;
            writeln!(delta, "{start}\t{end}\t{}\t{}", b[start], a[start]).unwrap();
        }
        start = end;
    }
    fixtures::assert_report(
        env!("CARGO_MANIFEST_DIR"),
        &format!("{}.zed.tsv", input.name),
        &delta,
    );
}

#[test]
fn every_role_input_compares_the_complete_composed_output() {
    for input in lumink_test_support::fixtures::inputs(env!("CARGO_MANIFEST_DIR"), "roles", &["ts"])
    {
        let keys = if input.name == "roles/syntax-roles.ts" {
            &[
                "constructor",
                "punctuation.special",
                "string.regex",
                "keyword.operator.regex",
            ][..]
        } else {
            palette::SYNTAX_KEYS
        };
        assert_highlight_roles(&input, keys);
    }
}

#[test]
fn selected_source_ranges_keep_their_reviewed_foreground_roles() {
    let reference = include_str!("expectations/foreground-roles.tsv");
    let mut cases = BTreeMap::<&str, Vec<(Range<usize>, &str)>>::new();
    for row in reference.lines().filter(|row| !row.starts_with('#')) {
        let columns: Vec<_> = row.split('\t').collect();
        let [file, start, end, role] = columns[..] else {
            panic!("invalid reference row: {row}");
        };
        cases
            .entry(file)
            .or_default()
            .push((start.parse().unwrap()..end.parse().unwrap(), role));
    }
    assert!(!cases.is_empty());
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/inputs");
    for (file, expected) in cases {
        let source = fs::read_to_string(fixtures.join(file))
            .unwrap()
            .replace("\r\n", "\n");
        let mut actual = vec!["base"; source.len()];
        for (range, role) in highlight_roles(&source, palette::SYNTAX_KEYS) {
            actual[range].fill(role);
        }
        for (range, role) in expected {
            assert_eq!(
                actual[range.clone()],
                vec![role; range.len()],
                "{file} {range:?}"
            );
        }
    }
}
