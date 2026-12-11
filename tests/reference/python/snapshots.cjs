const assert = require('node:assert/strict');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { execFileSync } = require('node:child_process');
const { argumentsFor, single, sha256, write } = require('../lib/files.cjs');

const reference = path.dirname(__dirname);
const tests = path.resolve(reference, '../../languages/python/tests');
const inputs = path.join(tests, 'inputs');
const pythonFile = name => /\.pyi?$/u.test(name);

function files(directory, recursive = false) {
  return fs.readdirSync(directory, { withFileTypes: true, recursive })
    .filter(entry => entry.isFile())
    .map(entry => path.relative(directory, path.join(entry.parentPath, entry.name))).sort();
}

async function pyrefly(options, stage) {
  const { checkServer, snapshot } = require('./pyrefly.cjs');
  const executable = process.platform === 'win32' ? 'pyrefly.exe' : 'pyrefly';
  const candidate = options.server ?? (process.env.PATH ?? '').split(path.delimiter)
    .map(directory => path.join(directory, executable)).find(file => fs.existsSync(file));
  if (!candidate) throw new Error('install the pinned Pyrefly or pass --server PATH');
  const server = fs.realpathSync(candidate);
  checkServer(server);
  for (const name of files(inputs).filter(pythonFile)) {
    write(path.join(stage, `${name}.json`), await snapshot(server, path.join(inputs, name)));
  }
}

async function textmate(options, stage, scratch) {
  const { capture, formatTsv } = require('../capture-vscode.cjs');
  const pin = require('./textmate.pin.json');
  const grammar = [];
  for (const [name, hash] of Object.entries(pin.compactJsonSha256)) {
    const resource = `repos/microsoft/vscode/contents/extensions/python/syntaxes/${name}?ref=${pin.revision}`;
    const bytes = options.grammars ? fs.readFileSync(path.join(options.grammars, name))
      : execFileSync('gh', ['api', '-H', 'Accept: application/vnd.github.raw+json', resource]);
    // The editor ships the same grammar as compact JSON.
    const compact = JSON.stringify(JSON.parse(bytes));
    assert.equal(sha256(compact), hash, name);
    const file = path.join(scratch, name);
    write(file, compact);
    grammar.push(file);
  }
  for (const name of files(inputs, true).filter(pythonFile)) {
    const result = await capture({ scope: 'source.python', input: path.join(inputs, name), grammar, extension: [] });
    assert.deepEqual(result.provenance.missingScopes, [], name);
    write(path.join(stage, `${name}.tsv`), formatTsv(result));
  }
}

async function main([producer, ...args]) {
  if (producer === 'zed') {
    execFileSync(process.execPath, [path.join(reference, 'snapshots.cjs'), 'python', producer, ...args], { stdio: 'inherit' });
    return;
  }
  const collectors = { pyrefly, textmate };
  if (!Object.hasOwn(collectors, producer)) throw new Error('usage: node tests/reference/python/snapshots.cjs pyrefly|textmate|zed [options]');
  const toolOption = producer === 'pyrefly' ? 'server' : 'grammars';
  const parsed = argumentsFor(args, { values: [toolOption, 'output'] });
  if (parsed.sources.length) throw new Error('inputs are discovered under languages/python/tests/inputs');
  const options = { [toolOption]: single(parsed, toolOption) };
  const destination = path.resolve(single(parsed, 'output', path.join(tests, 'snapshots')), producer);
  const scratch = fs.mkdtempSync(path.join(os.tmpdir(), 'lumink-python-snapshots-'));
  try {
    const stage = path.join(scratch, producer);
    fs.mkdirSync(stage);
    await collectors[producer](options, stage, scratch);
    const generated = new Set(files(stage, true));
    assert.ok(generated.size, 'no input files');
    fs.mkdirSync(destination, { recursive: true });
    for (const name of generated) {
      const file = path.join(destination, name);
      const bytes = fs.readFileSync(path.join(stage, name));
      if (fs.existsSync(file) && bytes.equals(fs.readFileSync(file))) continue;
      write(file, bytes);
    }
    const snapshotName = producer === 'pyrefly' ? /\.pyi?\.json$/u : /\.pyi?\.tsv$/u;
    for (const name of files(destination, true)) {
      if (snapshotName.test(name) && !generated.has(name)) fs.unlinkSync(path.join(destination, name));
    }
    console.log(`${producer}: ${generated.size} snapshots in ${destination}`);
  } finally {
    fs.rmSync(scratch, { recursive: true, force: true });
  }
}

main(process.argv.slice(2)).catch(error => { console.error(error); process.exitCode = 1; });
