// Explicit reference setup. Only pinned source files are downloaded; runtime
// libraries and normal tests do not run this command or depend on GitHub CLI.
const fs = require('node:fs');
const path = require('node:path');
const { execFileSync } = require('node:child_process');
const { sha256, write, writeJson, json, argumentsFor, single } = require('./lib/files.cjs');

const injectedGrammars = new Map([
  ['lua', ['emmyluadoc']],
  ['markdown', ['markdown_inline']],
]);

function api(resource, raw = false) {
  return execFileSync('gh', ['api', ...(raw ? ['-H', 'Accept: application/vnd.github.raw+json'] : []), resource], { maxBuffer: 100 * 1024 * 1024 });
}

function main() {
  const options = argumentsFor(process.argv.slice(2), { values: ['output', 'language', 'manifest'] });
  const output = single(options, 'output');
  const configuration = single(options, 'manifest');
  if (!output || options.sources.length) throw new Error('usage: prepare-zed.cjs --output DIR [--language NAME] [--manifest FILE]');
  const lock = fs.readFileSync(path.join(__dirname, 'Cargo.lock'), 'utf8');
  const runtime = lock.match(/^name = "tree-sitter"\nversion = "[^"]+"\nsource = "git\+[^"]+#([a-f0-9]{40})"/m)?.[1];
  const settings = configuration ? json(configuration) : { runtime, languages: require('./pins/zed.json') };
  const definitions = settings.languages;
  if (!settings.runtime || !definitions) throw new Error('source manifest needs runtime and languages');
  const root = path.resolve(output);
  const manifestPath = path.join(root, 'manifest.json');
  const manifest = fs.existsSync(manifestPath) ? json(manifestPath) : { runtime: settings.runtime, languages: {} };
  if (manifest.runtime !== settings.runtime) throw new Error('source runtime differs from cache manifest');
  const names = options.language ?? Object.keys(definitions);
  const selected = new Set(names.flatMap(name => [name, ...(injectedGrammars.get(name) ?? [])]));
  for (const name of selected) {
    const definition = definitions[name];
    if (!definition) throw new Error(`unknown language ${name}`);
    if (!definition.queryRepo || !definition.queryRevision) throw new Error(`missing query source for ${name}`);
    const previous = manifest.languages[name];
    if (previous && Object.entries(definition).every(([key, value]) => JSON.stringify(previous[key]) === JSON.stringify(value)) && Object.entries(previous.files).every(([file, hash]) => fs.existsSync(path.join(root, name, file)) && sha256(fs.readFileSync(path.join(root, name, file))) === hash)) {
      console.log(`${name}: verified cached sources`);
      continue;
    }
    const files = {};
    let entries, download;
    if (definition.crate) {
      // Use the exact published crate, as the old Rust helper did. Its Cargo
      // source commit need not remain reachable from the upstream repository.
      const archive = execFileSync('curl', ['-fsSL', `https://static.crates.io/crates/${definition.crate}/${definition.crate}-${definition.version}.crate`], { maxBuffer: 100 * 1024 * 1024 });
      if (sha256(archive) !== definition.checksum) throw new Error('published grammar crate checksum mismatch');
      const prefix = `${definition.crate}-${definition.version}/`;
      entries = execFileSync('tar', ['-tzf', '-'], { input: archive, encoding: 'utf8' }).trim().split('\n').filter(file => !file.endsWith('/')).map(file => file.slice(prefix.length));
      download = file => execFileSync('tar', ['-xzOf', '-', `${prefix}${file}`], { input: archive, maxBuffer: 100 * 1024 * 1024 });
    } else {
      const tree = JSON.parse(api(`repos/${definition.repo}/git/trees/${definition.revision}?recursive=1`));
      if (tree.truncated) throw new Error('grammar tree was truncated');
      entries = tree.tree.filter(entry => entry.type === 'blob').map(entry => entry.path);
      download = file => api(`repos/${definition.repo}/contents/${file}?ref=${definition.revision}`, true);
    }
    const paths = entries.filter(file => (file.startsWith(`${definition.src}/`) || (definition.extra && file.startsWith(definition.extra))) && /\.(?:c|cc|h)$/u.test(file)).sort();
    if (!paths.includes(`${definition.src}/parser.c`)) throw new Error('grammar has no generated parser');
    for (const file of paths) {
      const bytes = download(file);
      write(path.join(root, name, file), bytes);
      files[file] = sha256(bytes);
    }
    for (const [kind, file] of Object.entries(definition.queries)) {
      const bytes = api(`repos/${definition.queryRepo}/contents/${file}?ref=${definition.queryRevision}`, true);
      const destination = `queries/${kind}.scm`;
      write(path.join(root, name, destination), bytes);
      files[destination] = sha256(bytes);
    }
    manifest.languages[name] = { ...definition, files };
    writeJson(manifestPath, manifest);
    console.log(`${name}: pinned C grammar and queries recorded`);
  }
}

main();
