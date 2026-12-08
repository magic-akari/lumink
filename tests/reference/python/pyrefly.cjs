const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const assert = require('node:assert/strict');
const { execFileSync } = require('node:child_process');
const { pathToFileURL } = require('node:url');
const { Client } = require('../lib/lsp.cjs');
const { decode, tokenTypes, tokenModifiers } = require('../lib/semantic.cjs');
const { sha256, write } = require('../lib/files.cjs');
const pin = require('./pyrefly.pin.json');

const modifiers = [...tokenModifiers, ...'selfParameter byteString escapeSequence formatPlaceholder formatSpecifier formatString rawString stringPrefix templateString'.split(' ')];
const config = fs.readFileSync(path.join(__dirname, 'pyrefly.toml'));

const env = { PATH: '/usr/bin:/bin', LANG: 'C.UTF-8', LC_ALL: 'C.UTF-8' };

function checkServer(server) {
  const version = execFileSync(server, ['--version'], { encoding: 'utf8' }).trim();
  assert.equal(version, `pyrefly ${pin.version}`);
  if (process.platform === 'darwin' && process.arch === 'arm64') {
    assert.equal(sha256(fs.readFileSync(server)), pin.macosArm64ExecutableSha256, 'Pyrefly executable differs from the pinned wheel');
  }
}

async function capture(server, fixture, bytes, augments, overlaps, liveLegend) {
  const source = bytes.toString('utf8');
  const command = [server, 'lsp', '--indexing-mode', 'none', '--threads', '1', '--color', 'never'];
  const workspace = fs.mkdtempSync(path.join(os.tmpdir(), 'lumink-python-oracle-'));
  let client;
  try {
    const document = path.join(workspace, path.basename(fixture));
    write(document, bytes);
    write(path.join(workspace, 'pyrefly.toml'), config);
    client = new Client(command, { cwd: workspace, env, timeout: 90000, onRequest: message => message.method === 'workspace/configuration' ? message.params.items.map(() => null) : undefined });
    const initialize = await client.requestFrame('initialize', {
      processId: null,
      clientInfo: { name: 'lumink-python-reference-capture', version: '1' },
      rootUri: pathToFileURL(workspace).href,
      workspaceFolders: [{ uri: pathToFileURL(workspace).href, name: 'fixture' }],
      capabilities: {
        workspace: { configuration: false }, general: { positionEncodings: ['utf-16'] },
        textDocument: { semanticTokens: {
          dynamicRegistration: false, requests: { range: false, full: true },
          tokenTypes, tokenModifiers: modifiers, formats: ['relative'],
          overlappingTokenSupport: overlaps, multilineTokenSupport: false, augmentsSyntaxTokens: augments,
        } },
      },
      initializationOptions: { pyrefly: { syncNotebooks: false } }, trace: 'off',
    });
    const capabilities = initialize.message.result.capabilities;
    const provider = capabilities.semanticTokensProvider;
    if (augments) assert.equal(provider?.full, true);
    else assert.equal(provider, undefined, 'non-augmenting capability boundary changed');
    const legend = provider?.legend ?? liveLegend;
    assert.ok(legend, 'diagnostic session requires the immediately preceding live legend');
    const encoding = capabilities.positionEncoding ?? 'utf-16';
    client.notify('initialized', {});
    client.notify('textDocument/didOpen', { textDocument: { uri: pathToFileURL(document).href, languageId: 'python', version: 1, text: source } });
    const response = await client.requestFrame('textDocument/semanticTokens/full', { textDocument: { uri: pathToFileURL(document).href } });
    const data = response.message.result.data;
    decode(source, data, legend, encoding);
    assert.equal(encoding, 'utf-16');
    return { encoding, legend, data };
  } finally {
    try { if (client) await client.stop(); }
    finally { fs.rmSync(workspace, { recursive: true, force: true }); }
  }
}

// Extra client profiles probe capability negotiation on these representative inputs.
const overlapProfiles = ['roles.py', 'roles.pyi', 'queue.py'];
function profileNames(name) {
  const profiles = ['advertised-no-overlap'];
  if (overlapProfiles.includes(name) || name === 'overlap.py') profiles.push('unadvertised-full-no-overlap');
  if (overlapProfiles.includes(name)) profiles.push('advertised', 'unadvertised-full');
  return profiles;
}

async function snapshot(server, fixture) {
  const bytes = fs.readFileSync(fixture);
  const profiles = {};
  let legend, encoding, advertisedLegend;
  for (const profile of profileNames(path.basename(fixture))) {
    const advertised = profile.startsWith('advertised');
    const overlaps = !profile.endsWith('no-overlap');
    const result = await capture(server, fixture, bytes, advertised, overlaps, advertisedLegend);
    if (advertised) advertisedLegend = result.legend;
    legend ??= result.legend;
    encoding ??= result.encoding;
    assert.deepEqual(result.legend, legend);
    assert.equal(result.encoding, encoding);
    const rows = [];
    for (let i = 0; i < result.data.length; i += 5) rows.push(result.data.slice(i, i + 5));
    profiles[profile] = rows;
  }
  // One LSP token per line keeps order, duplicates and individual changes visible.
  const record = { sourceSha256: sha256(bytes), positionEncoding: encoding, legend, profiles };
  return JSON.stringify(record, null, 2).replace(/\[\s+(\d+),\s+(\d+),\s+(\d+),\s+(\d+),\s+(\d+)\s+\]/g, '[$1, $2, $3, $4, $5]') + '\n';
}

module.exports = { checkServer, profileNames, snapshot };
