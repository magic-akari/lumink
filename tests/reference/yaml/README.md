# YAML highlighting snapshots

The Zed snapshots preserve QueryCursor order, including overlapping captures
and captures with identical ranges. The TextMate snapshots compare the full
outer-to-inner scope stack on every non-newline byte. Both record UTF-8 byte
offsets with exclusive ends and the SHA-256 of the original input.

The fixtures cover nested collections, directives that switch grammar versions,
anchors and aliases, Unicode, multiline scalars with CRLF, and the indentation
used in lockfiles. `incomplete-flow.yaml` records recovery while typing.

## Regenerate

Run from the repository root. The shared [Zed generator](../capture-zed.rs)
uses the grammar and query in [`pins/zed.json`](../pins/zed.json) and the
Tree-sitter runtime in [`Cargo.lock`](../Cargo.lock). It needs Rust and a C
compiler. The first run uses an authenticated GitHub CLI to populate the
optional `--grammars` cache.

```sh
generated=$(mktemp -d)
node tests/reference/snapshots.cjs yaml zed \
  --grammars "$generated/grammars" --output "$generated/snapshots"
diff -r languages/yaml/tests/snapshots/zed "$generated/snapshots/zed"
```

For TextMate, set `VSCODE_APP` to the `resources/app` directory of
[VS Code at `fd90a6d`](https://github.com/microsoft/vscode/tree/fd90a6deb021003d28f232fd2199a70348aa3d28),
which contains the stock YAML extension. Resolve the `vscode-textmate` and
`vscode-oniguruma` versions in [`package-lock.json`](../package-lock.json)
from `tests/reference/node_modules` or `NODE_PATH`.

```sh
generated=$(mktemp -d)
VSCODE_APP="$VSCODE_APP" node tests/reference/snapshots.cjs yaml textmate \
  --output "$generated/snapshots"
diff -r languages/yaml/tests/snapshots/textmate "$generated/snapshots/textmate"
```

`cargo test -p lumink-language-yaml --test conformance` reads the checked-in
snapshots directly.
