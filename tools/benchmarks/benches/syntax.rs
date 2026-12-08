use std::hint::black_box;

use gungraun::{
    Callgrind, EventKind, LibraryBenchmarkConfig, library_benchmark, library_benchmark_group, main,
};
use lumink_core::{VscodeSyntax, VscodeSyntaxBuilder};

fn input(lines: usize) -> &'static str {
    "\n".repeat(lines).leak()
}

#[library_benchmark]
#[bench::newlines_512(input(512))]
#[bench::newlines_2048(input(2048))]
fn assemble(source: &str) -> VscodeSyntax {
    let mut builder = VscodeSyntaxBuilder::new();
    builder.push_layer(0..source.len() as u32, &["source.test"]);
    for end in (1..source.len() as u32).rev() {
        builder.push_layer(0..end, &["meta.group.test"]);
    }
    black_box(builder.finish(black_box(source)).unwrap())
}

library_benchmark_group!(name = layers, benchmarks = assemble);
main!(
    config = LibraryBenchmarkConfig::default()
        .tool(Callgrind::with_args(["--branch-sim=no", "--cache-sim=no"]).format([EventKind::Ir])),
    library_benchmark_groups = [layers]
);
