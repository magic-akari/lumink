use swc_next_allocator::Allocator;
use swc_next_ecma_ast::SourceType;
use swc_next_ecma_parser::{Lang, NoTokenParserConfig, Options, Parser};

use super::analysis;
use super::facts::{Occurrence, OccurrenceProvenance};

fn highlighting_facts(source: &str) -> Vec<Occurrence> {
    let allocator = Allocator::default();
    let options = Options {
        lang: Lang::Ts,
        source_type: SourceType::Module,
        ..Options::default()
    };
    let parsed = Parser::init(&allocator, source, options, NoTokenParserConfig).parse();
    analysis::collect_occurrences(&parsed.ast, true)
}

#[test]
fn member_of_an_any_receiver_has_only_syntax_provenance() {
    let source = "declare const loose: any; loose.run();";
    let start = source.find("run").unwrap() as u32;
    let facts = highlighting_facts(source);
    let fact = facts
        .iter()
        .find(|fact| (fact.span.start, fact.span.end) == (start, start + 3));
    assert!(fact.is_some_and(|fact| fact.provenance == OccurrenceProvenance::Syntax));
}
