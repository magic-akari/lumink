# Lumink

Syntax highlighting with optional semantic coloring.

## Terminal preview

From a checkout, highlight an input file such as `Cargo.toml`:

```sh
cargo run -p lumink-preview -- Cargo.toml
```

## YAML

Use `lumink::yaml::Yaml` for Zed or VS Code highlighting. The `yaml` feature
is enabled by default. The preview recognizes `.yaml` and `.yml` files and
`yaml` code fences in Markdown.

For syntax events alone, use `lumink::yaml::parser::parse` or depend directly
on `lumink-yaml-parser`. The parser accepts incomplete documents and reports
UTF-8 byte ranges into the original source.
