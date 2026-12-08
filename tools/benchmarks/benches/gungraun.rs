//! Run the pipeline benchmarks on a platform with Valgrind.
//!
//! Run `cargo generate-lockfile` and install the resolved `gungraun-runner` version.
//! Run `cargo bench --locked -p lumink-benchmarks --bench gungraun -- --save-summary=json`.
//! In Docker add `--valgrind-args=--allow-aslr=yes` on both revisions.
//! Compare revisions with the same toolchain, dependencies and profiler settings.

use std::hint::black_box;

use gungraun::{
    Callgrind, EventKind, LibraryBenchmarkConfig, library_benchmark, library_benchmark_group, main,
};
use lumink_core::{Language, Mode, StyledSpan, TokenStreams, compose, tokenize};
use lumink_language_typescript::TypeScript;

mod support;
use support::{Case, CompositionInput, HighlightInput, composition_input, highlight_input};

#[library_benchmark]
#[bench::syntax(Case::Syntax.source())]
#[bench::semantic(Case::Semantic.source())]
#[bench::declarations_128(Case::Declarations(128).source())]
#[bench::declarations_512(Case::Declarations(512).source())]
#[bench::declarations_2048(Case::Declarations(2048).source())]
#[bench::aliases_512(Case::Aliases(512).source())]
#[bench::aliases_2048(Case::Aliases(2048).source())]
#[bench::narrowed_16(Case::Narrowed(16).source())]
#[bench::narrowed_32(Case::Narrowed(32).source())]
#[bench::narrowed_64(Case::Narrowed(64).source())]
#[bench::mapped_16(Case::Mapped(16).source())]
#[bench::mapped_32(Case::Mapped(32).source())]
#[bench::mapped_64(Case::Mapped(64).source())]
fn collect_tokens(source: &str) -> TokenStreams {
    black_box(
        TypeScript::default()
            .collect_tokens(black_box(source), Mode::Combined)
            .unwrap(),
    )
}

#[library_benchmark]
#[bench::syntax(composition_input(Case::Syntax))]
#[bench::semantic(composition_input(Case::Semantic))]
#[bench::declarations_128(composition_input(Case::Declarations(128)))]
#[bench::declarations_512(composition_input(Case::Declarations(512)))]
#[bench::declarations_2048(composition_input(Case::Declarations(2048)))]
#[bench::aliases_512(composition_input(Case::Aliases(512)))]
#[bench::aliases_2048(composition_input(Case::Aliases(2048)))]
fn compose_spans(input: &CompositionInput) -> Vec<StyledSpan> {
    black_box(compose(black_box(&input.document), black_box(&input.theme)).unwrap())
}

#[library_benchmark]
#[bench::syntax(highlight_input(Case::Syntax))]
#[bench::semantic(highlight_input(Case::Semantic))]
#[bench::declarations_128(highlight_input(Case::Declarations(128)))]
#[bench::declarations_512(highlight_input(Case::Declarations(512)))]
#[bench::declarations_2048(highlight_input(Case::Declarations(2048)))]
#[bench::aliases_512(highlight_input(Case::Aliases(512)))]
#[bench::aliases_2048(highlight_input(Case::Aliases(2048)))]
fn highlight(input: &HighlightInput) -> Vec<StyledSpan> {
    let document = tokenize(
        &mut TypeScript::default(),
        black_box(input.source),
        Mode::Combined,
    )
    .unwrap();
    black_box(compose(&document, black_box(&input.theme)).unwrap())
}

library_benchmark_group!(name = tokens, benchmarks = collect_tokens);
library_benchmark_group!(name = composition, benchmarks = compose_spans);
library_benchmark_group!(name = pipeline, benchmarks = highlight);

main!(
    config = LibraryBenchmarkConfig::default()
        .tool(Callgrind::with_args(["--branch-sim=no", "--cache-sim=no"]).format([EventKind::Ir]),),
    library_benchmark_groups = [tokens, composition, pipeline]
);
