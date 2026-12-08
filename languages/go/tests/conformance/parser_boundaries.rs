//! Native parser errors for malformed source.

use lumink_core::{Language, Mode};
use lumink_language_go::{Go, GoError};

#[test]
fn malformed_files_report_native_parse_or_lexical_errors() {
    assert!(matches!(
        Go.collect_tokens("package broken\nfunc f( {", Mode::Combined),
        Err(GoError::Parse(_))
    ));
    assert!(matches!(
        Go.collect_tokens("package broken\nvar s = \"unfinished", Mode::Combined),
        Err(GoError::Lexical(_))
    ));
    assert!(matches!(
        Go.collect_semantic_tokens("package broken\nfunc f( {"),
        Err(GoError::Parse(_))
    ));
    assert!(matches!(
        Go.collect_semantic_tokens("package broken\nfunc f( {\nvar s = \"unfinished"),
        Err(GoError::Lexical(_))
    ));
}
