# Lumink for CodeMirror

Render Lumink's styled spans in CodeMirror 6. Use this adapter from a local checkout.

```js
import { EditorView } from "@codemirror/view";
import { renderCodeMirror } from "@lumink/codemirror";

const highlighting = EditorView.decorations.of(renderCodeMirror(source, spans));
```

Add `highlighting` to the editor's extensions. Use the exact source and its
ordered, non-overlapping UTF-8 spans from `highlight_overlay(...).styled().spans()`
(serialize with `serde`). Apply the same styled document's `foreground()` and
`background()` to the editor. Keep CodeMirror's default line splitting and
replace the decorations after edits.
