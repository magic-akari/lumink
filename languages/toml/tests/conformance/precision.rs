use crate::diagnostic;

use std::path::Path;

use lumink_core::{Mode, compose, tokenize};
use lumink_language_toml::Toml;

#[test]
fn reviewed_semantic_composition_preserves_key_literal_and_directive_distinctions() {
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/inputs");
    for line in include_str!("expectations/semantic-styles.tsv")
        .lines()
        .filter(|line| !line.starts_with('#'))
    {
        let columns: Vec<_> = line.split('\t').collect();
        let [file, start, end, default, explicit] = columns[..] else {
            panic!("invalid witness {line}")
        };
        let source = std::fs::read_to_string(fixtures.join(file)).unwrap();
        let range = start.parse::<usize>().unwrap()..end.parse::<usize>().unwrap();
        let document = tokenize(&mut Toml, &source, Mode::Combined).unwrap();
        for (semantic_rules, role) in [(false, default), (true, explicit)] {
            let theme = diagnostic::theme(semantic_rules);
            let mut styles = vec![theme.base_style(); source.len()];
            for span in compose(&document, &theme).unwrap() {
                styles[span.range].fill(span.style);
            }
            assert!(
                styles[range.clone()]
                    .iter()
                    .all(|style| *style == diagnostic::palette::style(role)),
                "{file} {range:?} {:?}: expected {role}, explicit semantic rules={semantic_rules}",
                &source[range.clone()]
            );
        }
    }
}
