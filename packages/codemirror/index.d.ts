import type { DecorationSet } from "@codemirror/view";

type Rgba = readonly [number, number, number, number];

/** Serialize the UTF-8 byte spans from Lumink's `highlight_overlay` with serde. */
export interface StyledSpan {
  range: { start: number; end: number };
  style: {
    foreground?: Rgba | null;
    background?: Rgba | null;
    bold?: boolean | null;
    italic?: boolean | null;
    underline?: boolean | null;
    strikethrough?: boolean | null;
  };
}

/** Pass the exact source and ordered, non-overlapping spans. Uses CodeMirror's default line splitting. */
export function renderCodeMirror(source: string, spans: Iterable<StyledSpan>): DecorationSet;
