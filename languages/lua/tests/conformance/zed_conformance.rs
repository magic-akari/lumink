use crate::support;

use lumink_core::{Language, Mode, compose, tokenize};
use support::{Reference, language, source, theme, zed_captures};

#[test]
fn matches_zed_lua_and_doc_layers_with_the_identical_complete_luals_overlay() {
    let theme = theme();
    for input in lumink_test_support::fixtures::inputs(env!("CARGO_MANIFEST_DIR"), "", &["lua"]) {
        let file = input.name.as_str();
        let record = serde_json::from_str(&input.read("luals", "json")).unwrap();
        let semantic = lumink_test_support::lsp::decode(
            &input.source,
            &record,
            language(file).metadata(),
            lumink_test_support::lsp::Lengths::ClampToLine,
        )
        .tokens;
        let source = source(file);
        let actual = tokenize(&mut language(file), &source, Mode::Combined).unwrap();
        assert_eq!(
            actual.semantic_tokens(),
            semantic,
            "{file}: full LSP prerequisite"
        );
        let mut reference = Reference {
            captures: zed_captures(file),
            semantic,
        };
        let expected = tokenize(&mut reference, &source, Mode::Combined).unwrap();
        let mut actual_bytes = vec![theme.base_style(); source.len()];
        let mut expected_bytes = actual_bytes.clone();
        for span in compose(&actual, &theme).unwrap() {
            actual_bytes[span.range].fill(span.style);
        }
        for span in compose(&expected, &theme).unwrap() {
            expected_bytes[span.range].fill(span.style);
        }
        let different: Vec<_> = actual_bytes
            .iter()
            .zip(&expected_bytes)
            .enumerate()
            .filter(|(_, (a, b))| a != b)
            .map(|(index, (a, b))| (index, support::role(*a), support::role(*b)))
            .collect();
        assert!(different.is_empty(), "{file}: {different:?}");
    }
}

#[test]
fn witnesses_the_raw_capture_differences_before_the_semantic_overlay() {
    let theme = theme();
    for file in ["representative.lua", "recovery.lua"] {
        let source = source(file);
        let document = tokenize(&mut language(file), &source, Mode::Combined).unwrap();
        let mut native = Reference {
            captures: document.captures().unwrap().to_vec(),
            semantic: Vec::new(),
        };
        let mut zed = Reference {
            captures: zed_captures(file),
            semantic: Vec::new(),
        };
        let native = tokenize(&mut native, &source, Mode::Combined).unwrap();
        let zed = tokenize(&mut zed, &source, Mode::Combined).unwrap();
        let flatten = |document| {
            let mut bytes = vec![theme.base_style(); source.len()];
            for span in compose(document, &theme).unwrap() {
                bytes[span.range].fill(span.style);
            }
            bytes
        };
        let native = flatten(&native);
        let zed = flatten(&zed);
        let expected = match file {
            "representative.lua" => 478..483,
            _ => 100..102,
        };
        let different: Vec<_> = native
            .iter()
            .zip(&zed)
            .enumerate()
            .filter(|(_, (a, b))| a != b)
            .map(|(index, _)| index)
            .collect();
        assert_eq!(different, expected.collect::<Vec<_>>(), "{file}");
    }
}

#[test]
fn preserves_reviewed_binding_and_annotation_roles_in_compound_output() {
    use std::fmt::Write;

    let theme = theme();
    let mut snapshot = String::new();
    for (file, excerpts) in [
        (
            "representative.lua",
            &[
                "local copied = increment",
                "local method_alias = collection.run",
                "collection.missing(result)",
                "function collection.adjust(value)",
                "function collection:consume(value)",
                "local function invoke(print, self, _ENV)\n    print(self)\n    return _ENV, print",
                "local print = callback\n    print(result)",
                "local late\nlate = function(input)",
            ][..],
        ),
        (
            "documentation.lua",
            &[
                "---@field protected update fun(self: Base, amount: number): number",
                "---@class (exact) Record: Base",
                "---@generic T: Base\n---@param item T",
                "---@cast identifier string",
                "---@type `return string`",
            ][..],
        ),
        (
            "dialect-54.lua",
            &[
                "local answer <const> = 42",
                "local resource <close> = setmetatable",
            ][..],
        ),
    ] {
        let source = source(file);
        let document = tokenize(&mut language(file), &source, Mode::Combined).unwrap();
        let spans = compose(&document, &theme).unwrap();
        for excerpt in excerpts {
            let start = source
                .find(excerpt)
                .unwrap_or_else(|| panic!("missing {excerpt:?} in {file}"));
            let end = start + excerpt.len();
            writeln!(snapshot, "{file}: {excerpt:?}").unwrap();
            for span in &spans {
                let range = span.range.start.max(start)..span.range.end.min(end);
                if !range.is_empty() && span.style != theme.base_style() {
                    writeln!(
                        snapshot,
                        "  {} {:?}",
                        support::role(span.style),
                        &source[range]
                    )
                    .unwrap();
                }
            }
        }
    }
    lumink_test_support::assert_snapshot!("binding_and_doc_roles", snapshot);
}

#[test]
fn snapshots_reviewed_syntax_precision_with_a_semantic_control() {
    use std::fmt::Write;

    let theme = theme();
    let mut snapshot = String::new();
    for (file, anchor, skip, length) in [
        ("representative.lua", "[count] = alias", 1, 5),
        ("syntax-roles.lua", "[UPPER_CASE_2] = self", 1, 12),
        ("recovery.lua", "if first then", 0, 2),
    ] {
        let source = source(file);
        let start = source.find(anchor).unwrap() + skip;
        let selected = start..start + length;
        let combined = tokenize(&mut language(file), &source, Mode::Combined).unwrap();
        let mut native = Reference {
            captures: combined.captures().unwrap().to_vec(),
            semantic: Vec::new(),
        };
        let mut zed = Reference {
            captures: zed_captures(file),
            semantic: Vec::new(),
        };
        writeln!(snapshot, "{file} {:?}", &source[selected.clone()]).unwrap();
        for (name, document) in [
            (
                "native syntax",
                tokenize(&mut native, &source, Mode::Combined).unwrap(),
            ),
            (
                "Zed syntax",
                tokenize(&mut zed, &source, Mode::Combined).unwrap(),
            ),
            ("combined", combined),
        ] {
            let mut styles = vec![theme.base_style(); source.len()];
            for span in compose(&document, &theme).unwrap() {
                styles[span.range].fill(span.style);
            }
            let style = styles[selected.start];
            assert!(styles[selected.clone()].iter().all(|item| *item == style));
            writeln!(snapshot, "  {name}: {}", support::role(style)).unwrap();
        }
    }
    lumink_test_support::assert_snapshot!("reviewed_syntax_precision", snapshot);
}
