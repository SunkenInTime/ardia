import assert from 'node:assert/strict';
import { existsSync, readFileSync, realpathSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { parseArgs } from 'node:util';
import { mirrorEncoding } from './build-ledger-records.mjs';

const schemas = {
  current: { hosts: ['Primary', 'Secondary'], fields: ['interface', 'machine', 'target'], status: true },
  legacy: { hosts: ['Mini', 'Hosted'], fields: [], status: false },
};

function requireSchema(records, legacy) {
  const schema = legacy ? schemas.legacy : schemas.current;
  const hint = legacy ? '' : '. Pass --legacy for an archive with Mini and Hosted records.';
  for (const [index, row] of records.entries()) {
    const fields = schemas.current.fields.filter((key) => Object.hasOwn(row, key));
    const statuses = row.urlhaus.filter((response) => Object.hasOwn(response, 'status')).length;
    if (!schema.hosts.includes(row.host) || fields.join() !== schema.fields.join()
      || statuses !== (schema.status ? row.urlhaus.length : 0)) {
      throw new Error(`Record ${index + 1} does not use the ${legacy ? 'legacy' : 'current'} schema${hint}`);
    }
    if (mirrorEncoding(row.urlhaus, { legacy }) !== row.mirror) {
      throw new Error(`Record ${index + 1} stores mirror ${row.mirror} but its URLhaus response does not match it`);
    }
  }
}

export function matchedPairAccounting(records, { legacy = false } = {}) {
  requireSchema(records, legacy);
  const primaryHost = legacy ? 'Mini' : 'Primary';
  const primary = records.filter(({ host }) => host === primaryHost)
    .sort((a, b) => Date.parse(a.startedAt) - Date.parse(b.startedAt));
  const baseline = primary.filter(({ mode }) => mode === 'baseline');
  if (baseline.length === 0) {
    throw new Error(`No ${primaryHost} baseline records${legacy ? '' : '. Pass --legacy for an archive with Mini and Hosted records.'}`);
  }
  assert(baseline.length % 2 === 0);
  const [first] = baseline;
  for (const [index, row] of baseline.entries()) {
    assert.equal(row.scenario, index % 2 ? 'site' : 'blank');
    assert.deepEqual(row.build, first.build);
    assert.deepEqual(row.machine, first.machine);
    assert.equal(row.interface, first.interface);
    assert.equal(row.seconds, first.seconds);
    if (row.scenario === 'site') assert.equal(row.target, baseline[1].target);
  }
  const blank = { ip: 0, responses: 0, remaining: 0, siteResponses: 0, uBlockResponses: 0 };
  const site = { ...blank };
  const blankPeers = new Set();
  const sitePeerBytes = new Map();
  const differences = [];
  const otherFilterBytes = { blank: [], site: [] };
  for (const [index, right] of primary.entries()) {
    if (right.mode !== 'baseline' || right.scenario !== 'site') continue;
    const left = primary[index - 1];
    assert(left?.mode === 'baseline' && left.scenario === 'blank' && left.run === right.run);
    assert(Date.parse(left.startedAt) + left.seconds * 1000 <= Date.parse(right.startedAt));
    if (left.mirror === 'unclassified' || left.mirror !== right.mirror) continue;
    if (left.urlhaus[0].host !== right.urlhaus[0].host || left.urlhaus[0].bytes !== right.urlhaus[0].bytes) continue;
    differences.push(right.total.received - left.total.received);
    for (const [totals, row] of [[blank, left], [site, right]]) {
      const siteBytes = row.netLogTiming.filter(({ category }) => category.startsWith('ardia.dev') || category === 'HTTPS document')
        .reduce((sum, value) => sum + value.first30 + value.after30, 0);
      const uBlockBytes = row.netLogTiming.filter(({ category }) => category === 'uBlock Origin')
        .reduce((sum, value) => sum + value.first30 + value.after30, 0);
      totals.ip += row.total.received;
      totals.responses += row.httpResponseBytes;
      totals.remaining += row.total.received - row.httpResponseBytes;
      totals.siteResponses += siteBytes;
      totals.uBlockResponses += uBlockBytes;
      otherFilterBytes[row.scenario].push(uBlockBytes - row.urlhaus[0].bytes);
    }
    for (const [id] of left.peers) blankPeers.add(id);
    for (const [id, , bytes] of right.peers) {
      if (id == null) continue;
      const prior = sitePeerBytes.get(id) ?? [];
      prior.push(bytes);
      sitePeerBytes.set(id, prior);
    }
  }
  if (differences.length === 0) return { count: 0 };
  const delta = Object.fromEntries(Object.keys(blank).map((key) => [key, site[key] - blank[key]]));
  const sum = (values) => values.reduce((total, value) => total + value, 0);
  const range = (values) => [Math.min(...values), Math.max(...values)];
  const exclusive = [...sitePeerBytes].filter(([id, bytes]) => !blankPeers.has(id) && bytes.length === differences.length)
    .sort(([, a], [, b]) => sum(b) - sum(a));
  const peer = exclusive.length > 0 ? {
    id: exclusive[0][0], received: sum(exclusive[0][1]), range: range(exclusive[0][1]),
  } : null;
  differences.sort((a, b) => a - b);
  return {
    count: differences.length, minimum: differences[0], maximum: differences.at(-1),
    median: (differences[Math.floor((differences.length - 1) / 2)] + differences[Math.floor(differences.length / 2)]) / 2,
    blank, site, delta, siteOnlyPeer: peer,
    otherUBlockRanges: { blank: range(otherFilterBytes.blank), site: range(otherFilterBytes.site) },
  };
}

if (process.argv[1] && existsSync(process.argv[1]) && realpathSync(process.argv[1]) === fileURLToPath(import.meta.url)) {
  try {
    const { values, positionals } = parseArgs({ options: { legacy: { type: 'boolean' } }, allowPositionals: true });
    if (positionals.length > 1) throw new Error('Usage: compare-matched-ledger.mjs [--legacy] [runs.jsonl]');
    const rows = readFileSync(positionals[0] ?? 'runs.jsonl', 'utf8').trimEnd().split('\n').map(JSON.parse);
    console.log(JSON.stringify(matchedPairAccounting(rows, values), null, 2));
  } catch (error) {
    console.error(error.message);
    process.exitCode = 1;
  }
}
