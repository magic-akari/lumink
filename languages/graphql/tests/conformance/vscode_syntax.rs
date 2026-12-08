use lumink_core::{Mode, SyntaxMode, tokenize_with_syntax};
use lumink_language_graphql::Graphql;
use std::fmt::Write;

fn compare(source: &str, reference: &str) -> String {
    let metadata: serde_json::Value = serde_json::from_str(
        reference
            .lines()
            .next()
            .unwrap()
            .strip_prefix("# ")
            .unwrap(),
    )
    .unwrap();
    assert_eq!(metadata["source"]["byteLength"], source.len());
    assert_eq!(metadata["rootScope"], "source.graphql");
    let runs = lumink_test_support::textmate::parse(source, reference).unwrap();
    let document =
        tokenize_with_syntax(&mut Graphql, source, Mode::Combined, SyntaxMode::Vscode).unwrap();
    let mut report = String::new();
    for diff in lumink_test_support::textmate::differences(&document, &runs) {
        writeln!(
            report,
            "{}..{} {:?}\n  reference: {:?}\n  native:    {:?}",
            diff.range.start,
            diff.range.end,
            &source[diff.range.clone()],
            diff.expected,
            diff.actual
        )
        .unwrap();
    }
    report
}

#[test]
fn complete_native_stacks_for_each_input() {
    for group in [""] {
        for input in
            lumink_test_support::fixtures::inputs(env!("CARGO_MANIFEST_DIR"), group, &["graphql"])
        {
            let report = compare(&input.source, &input.read("textmate", "tsv"));
            let name = input.name.trim_end_matches(".graphql");
            let snapshot = format!("{}_vscode_differences", name.replace('/', "_"));
            if !report.is_empty()
                || input
                    .snapshot("lumink", "snap")
                    .with_file_name(format!("{snapshot}.snap"))
                    .exists()
            {
                lumink_test_support::assert_snapshot!(snapshot, report);
            }
        }
    }
}

#[test]
fn independent_graphql_parser_confirms_valid_inputs_and_explicit_recovery() {
    for input in lumink_test_support::fixtures::inputs(env!("CARGO_MANIFEST_DIR"), "", &["graphql"])
    {
        let record: serde_json::Value =
            serde_json::from_str(&input.read("graphql-js", "json")).unwrap();
        assert_eq!(
            record["sourceHash"],
            lumink_test_support::fixtures::sha256(&input.source)
        );
        let parsed = apollo_parser::Parser::new(&input.source).parse();
        assert_eq!(
            record["error"].is_null(),
            parsed.errors().len() == 0,
            "{}",
            input.name
        );
    }
}
