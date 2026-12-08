const fs = require('node:fs');
const path = require('node:path');
const { sha256, writeJson } = require('./lib/files.cjs');

const [runtime, inputs, output] = process.argv.slice(2);
if (!runtime || !inputs || !output) throw new Error('usage: capture-graphql-validation.cjs GRAPHQL_PACKAGE INPUTS OUTPUT');
const graphql = require(path.resolve(runtime));
if (graphql.version !== '17.1.0') throw new Error('expected GraphQL.js 17.1.0');
for (const name of fs.readdirSync(inputs).filter(name => name.endsWith('.graphql')).sort()) {
  const bytes = fs.readFileSync(path.join(inputs, name));
  let error = null;
  try { graphql.parse(bytes.toString('utf8')); }
  catch (failure) { error = { message: failure.message, locations: failure.locations }; }
  writeJson(path.join(output, name + '.json'), { sourceHash: sha256(bytes), error });
}
