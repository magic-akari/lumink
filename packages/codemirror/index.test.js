import assert from "node:assert/strict";
import test from "node:test";
import {renderCodeMirror} from "./index.js";

const span = (start, end, style) => ({range: {start, end}, style});

test("maps byte ranges to document positions and reuses equal marks", () => {
  const style = {foreground: [17, 34, 51, 128], background: [0, 1, 2, 255], bold: false, italic: true, underline: true, strikethrough: true};
  const ranges = renderCodeMirror("😀\r\n中\ny", [span(0, 4, style), span(4, 5, {}), span(5, 6, style), span(6, 9, style), span(10, 11, {underline: false})]);
  const entries = [];
  for (let cur = ranges.iter(); cur.value; cur.next()) entries.push([cur.from, cur.to, cur.value]);
  assert.deepEqual(entries.map(([from, to]) => [from, to]), [[0, 2], [3, 4], [5, 6]]);
  assert.equal(entries[0][2], entries[1][2]);
  assert.equal(entries[0][2].spec.attributes.style, "color:#11223380;background-color:#000102;font-weight:normal;font-style:italic;text-decoration-line:underline line-through");
  assert.equal(entries[2][2].spec.attributes.style, "text-decoration-line:none");
});

test("accepts an empty document and rejects broken byte ranges", () => {
  assert.equal(renderCodeMirror("", []).size, 0);
  for (const spans of [[span(0, 1, {})], [span(0, 9, {})], [span(0, 3, {}), span(0, 3, {})]]) {
    assert.throws(() => renderCodeMirror("中", spans), RangeError);
  }
});
