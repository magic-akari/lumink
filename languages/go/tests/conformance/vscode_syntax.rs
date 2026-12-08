use std::{fs, path::Path};

use lumink_core::{
    Language, Mode, PositionEncoding, SyntaxMode, encode_semantic_tokens, tokenize_semantic,
    tokenize_with_syntax,
};
use lumink_language_go::Go;

fn check_reference(source: &str, reference: &str) {
    let document =
        tokenize_with_syntax(&mut Go, source, Mode::Combined, SyntaxMode::Vscode).unwrap();
    lumink_test_support::textmate::assert_scopes("Go", &document, reference);
}

#[test]
fn complete_textmate_stacks_for_each_input() {
    for group in ["", "syntax"] {
        for input in
            lumink_test_support::fixtures::inputs(env!("CARGO_MANIFEST_DIR"), group, &["go"])
        {
            lumink_test_support::textmate::compare_input(&input, &mut Go);
        }
    }
}

#[test]
fn preserves_crlf_coordinates_and_final_empty_line() {
    let (source, adjusted) = lumink_test_support::textmate::with_crlf(
        include_str!("../inputs/syntax/literals.go"),
        include_str!("../snapshots/textmate/syntax/literals.go.tsv"),
    );
    check_reference(&source, &adjusted);
}

fn check_semantics(path: &Path) {
    if path.is_dir() {
        for entry in fs::read_dir(path).unwrap() {
            check_semantics(&entry.unwrap().path());
        }
        return;
    }
    if path.extension().is_none_or(|extension| extension != "go") {
        return;
    }
    let source = fs::read_to_string(path).unwrap();
    let zed = tokenize_with_syntax(&mut Go, &source, Mode::Combined, SyntaxMode::Zed)
        .unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    let vscode = tokenize_with_syntax(&mut Go, &source, Mode::Combined, SyntaxMode::Vscode)
        .unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    let independent = tokenize_semantic(&mut Go, &source)
        .unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    assert_eq!(
        zed.semantic_tokens(),
        vscode.semantic_tokens(),
        "{}",
        path.display()
    );
    assert_eq!(
        zed.semantic_tokens(),
        independent.semantic_tokens(),
        "{}",
        path.display()
    );
    for encoding in [PositionEncoding::Utf8, PositionEncoding::Utf16] {
        assert_eq!(
            encode_semantic_tokens(&zed, encoding),
            encode_semantic_tokens(&vscode, encoding),
            "{}",
            path.display()
        );
        assert_eq!(
            encode_semantic_tokens(&zed, encoding),
            encode_semantic_tokens(&independent, encoding),
            "{}",
            path.display()
        );
    }
}

#[test]
fn syntax_selection_preserves_raw_and_lsp_semantics_for_every_fixture() {
    check_semantics(&Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/inputs"));
}

#[test]
fn native_parser_boundaries_are_identical_for_both_syntax_modes() {
    for source in [
        "package broken\nfunc f( {",
        "package broken\nvar s = \"unfinished",
    ] {
        let zed = Go.collect_tokens(source, Mode::Combined).unwrap_err();
        let vscode = Go.collect_vscode_tokens(source).unwrap().unwrap_err();
        assert_eq!(zed.to_string(), vscode.to_string());
    }
}
