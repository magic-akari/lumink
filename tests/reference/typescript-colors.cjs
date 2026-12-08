const fs = require('node:fs');
const path = require('node:path');
const { json, write } = require('./lib/files.cjs');
const { decode } = require('./lib/semantic.cjs');
const { foregroundMatcher } = require('./lib/textmate.cjs');

module.exports = function colors(tests, names, output) {
  const theme = json(path.join(tests, 'inputs/themes/diagnostic-theme.json'));
  const settings = [{ settings: { foreground: theme.document.foreground } },
    ...Object.entries(theme.syntax).map(([scope, foreground]) => ({ scope, settings: { foreground } }))];
  const matcher = foregroundMatcher(settings);
  try {
    for (const name of names) {
      const source = fs.readFileSync(path.join(tests, 'inputs', name), 'utf8');
      const bytes = Array.from({ length: Buffer.byteLength(source) }, () => [theme.document.foreground, '-', '-', '-', '-', '-']);
      const stacks = fs.readFileSync(path.join(tests, 'snapshots/textmate', name + '.tsv'), 'utf8');
      for (const row of stacks.trimEnd().split('\n').filter(row => row && !row.startsWith('#'))) {
        const [start, end, ...scopes] = row.split('\t');
        const color = matcher.foreground(scopes);
        for (let i = +start; i < +end; i++) bytes[i][0] = color;
      }
      const semantic = json(path.join(tests, 'snapshots/tsgo', name + '.json'));
      for (const token of decode(source, semantic.result?.data ?? [], semantic.legend, 'utf-16')) {
        for (let i = token.start; i < token.end; i++) {
          const style = bytes[i];
          style[0] = theme.semantic[token.type];
          if (typeof style[0] !== 'string') throw new Error('missing semantic color for ' + token.type);
          if (token.modifiers.includes('declaration')) {
            style[2] = String(theme.semantic['*.declaration'].bold);
            style[4] = String(theme.semantic['*.declaration'].underline);
          }
          if (token.type === 'property' && token.modifiers.includes('static')) {
            const rule = theme.semantic['property.static'];
            style[1] = rule.background;
            style[3] = String(rule.italic);
            style[5] = String(rule.strikethrough);
          }
        }
      }
      const rows = [];
      for (let start = 0; start < bytes.length;) {
        const style = bytes[start].join('\t');
        let end = start + 1;
        while (end < bytes.length && bytes[end].join('\t') === style) end++;
        rows.push([start, end, style].join('\t') + '\n');
        start = end;
      }
      write(path.join(output, name + '.tsv'), rows.join(''));
    }
  } finally { matcher.dispose(); }
};
