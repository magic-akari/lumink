const { write, sha256 } = require('./files.cjs');

function semantic(file, source, legend, result, profile = {}) {
  const record = { sourceHash: sha256(source), ...profile, legend, result: result === null ? null : { data: result.data } };
  let text = JSON.stringify(record, null, 2);
  if (result?.data.length) {
    const rows = [];
    for (let i = 0; i < result.data.length; i += 5) rows.push('      ' + result.data.slice(i, i + 5).join(', '));
    text = text.replace(/"data": \[[\d,\s]+\]/u, '"data": [\n' + rows.join(',\n') + '\n    ]');
  }
  write(file, text + '\n');
}

module.exports = { semantic };
