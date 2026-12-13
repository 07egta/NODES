import assert from 'node:assert/strict';
import { mkdir, mkdtemp, readFile, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { callCli, CliError, readEvaluation, readStl, scalar } from './client.mts';
import type { Request, NodeSummary } from './client.mts';

const executable = process.argv[2];
if (!executable || process.argv.length > 4) throw new Error('Usage: node --experimental-strip-types demo.mts CLI [new-output-dir]');
const requested = process.argv[3];
const dir = requested ? resolve(requested) : await mkdtemp(join(tmpdir(), 'NODES example '));
if (requested) await mkdir(dir); // never overwrite an existing directory
const run = (command: Parameters<typeof callCli>[1], ...args: string[]) => callCli(resolve(executable), command, args);
async function request(name: string, data: Request): Promise<string> {
  const path = join(dir, name);
  await writeFile(path, JSON.stringify(data), { flag: 'wx' });
  return path;
}
function only(nodes: NodeSummary[], match: (node: NodeSummary) => boolean): NodeSummary {
  const matches = nodes.filter(match);
  assert.equal(matches.length, 1);
  return matches[0];
}
const addition = await request('add.json', { api_version: 1, edits: [
  { op: 'add', alias: 'a', kind: 'number', position: [0, 0] },
  { op: 'add', alias: 'b', kind: 'number', position: [0, 100] },
  { op: 'add', alias: 'sum', kind: 'add', position: [200, 50] },
  { op: 'set', node: 'a', input: 'value', value: 7 },
  { op: 'set', node: 'b', input: 'value', value: 5 },
  { op: 'connect', from: 'a', to: 'sum', input: 'a' },
  { op: 'connect', from: 'b', to: 'sum', input: 'b' },
] });
const source = join(dir, 'addition.morph');
const edited = join(dir, '\u7de8\u96c6 result.morph');
const built = readEvaluation(await run('build', addition, source));
assert.equal(scalar(only(built, n => n.kind === 'add')), 12);
const a = only(built, n => n.kind === 'number' && scalar(n) === 7);
const change = await request('change.json', { api_version: 1, edits: [{ op: 'set', node: String(a.id), input: 'value', value: 11 }] });
const before = await readFile(source);
const applied = readEvaluation(await run('apply', source, change, edited));
assert.equal(scalar(only(applied, n => n.kind === 'add')), 16);
// Independent read-only calls may run together; writes to one file must be sequential.
const [valid, evaluated] = await Promise.all([run('validate', edited), run('evaluate', edited)]);
assert.equal(valid.evaluation_performed, false);
assert.equal(scalar(only(readEvaluation(evaluated), n => n.kind === 'add')), 16);
assert.deepEqual(await readFile(source), before);
const bad = await request('bad.json', { api_version: 1, edits: [{ op: 'set', node: String(a.id), input: 'not_an_input', value: 1 }] });
const editedBefore = await readFile(edited);
await assert.rejects(run('apply', edited, bad, edited), (e: unknown) => e instanceof CliError && e.code === 'apply_failed' && e.exitCode === 1);
assert.deepEqual(await readFile(edited), editedBefore);

const box = await request('box.json', { api_version: 1, edits: [
  { op: 'add', alias: 'box', kind: 'box', position: [0, 0] },
  { op: 'set', node: 'box', input: 'width', value: 20 },
  { op: 'set', node: 'box', input: 'depth', value: 10 },
  { op: 'set', node: 'box', input: 'height', value: 12 },
  { op: 'add', alias: 'out', kind: 'output', position: [200, 0] },
  { op: 'connect', from: 'box', to: 'out', input: 'geometry' },
] });
const shape = join(dir, 'box.morph');
const stl = join(dir, 'box.stl');
await run('build', box, shape);
const report = readStl(await run('export-stl', shape, stl));
assert.equal(report.meshCount, 1);
assert.equal(report.triangles, 12);
assert.ok(Math.abs(report.volume - 2400) < 1e-8);
const bytes = await readFile(stl);
assert.equal(bytes.length, 84 + 50 * 12);
assert.equal(bytes.readUInt32LE(80), 12);
console.log(JSON.stringify({ ok: true, directory: dir, addition: [12, 16], rejectedEditPreservedFile: true, stl: report }, null, 2));
