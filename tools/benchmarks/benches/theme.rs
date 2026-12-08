use std::hint::black_box;

use gungraun::{
    Callgrind, EventKind, LibraryBenchmarkConfig, library_benchmark, library_benchmark_group, main,
};
use lumink_core::{
    LanguageMetadata, Legend, Mode, PreparedTheme, StylePatch, Theme, VscodeSelector,
};

static METADATA: LanguageMetadata = LanguageMetadata::new(
    "test",
    &[],
    Legend {
        token_types: &[],
        token_modifiers: &[],
    },
    &[Mode::Combined],
);

fn input(count: usize) -> &'static Theme<'static> {
    // Setup is outside measurement; source selectors live until the process exits.
    let rules = (0..count)
        .map(|index| {
            let selector = format!("source.context{index:05} variable.other").leak();
            (
                VscodeSelector::parse(selector).unwrap(),
                StylePatch {
                    italic: Some(true),
                    ..StylePatch::default()
                },
            )
        })
        .collect();
    Box::leak(Box::new(Theme {
        vscode_syntax: Some(rules),
        ..Theme::default()
    }))
}

#[library_benchmark]
#[bench::parents_128(input(128))]
#[bench::parents_512(input(512))]
#[bench::parents_2048(input(2048))]
fn prepare_theme(input: &'static Theme<'static>) -> PreparedTheme<'static> {
    black_box(black_box(input).prepare(&METADATA))
}

library_benchmark_group!(name = binding, benchmarks = prepare_theme);
main!(
    config = LibraryBenchmarkConfig::default()
        .tool(Callgrind::with_args(["--branch-sim=no", "--cache-sim=no"]).format([EventKind::Ir])),
    library_benchmark_groups = [binding]
);
