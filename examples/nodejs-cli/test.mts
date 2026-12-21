import assert from 'node:assert/strict';
import { test } from 'node:test';
import { callCli, CliError, ProcessError, ProtocolError, readEvaluation, readStl, scalar } from './client.mts';

// Child process fixture, not a NODES implementation. It tests process and JSON boundaries.
const fixture = `
const [command, mode, arg] = process.argv.slice(1);
const base = {cli_version:1,api_version:1,command};
const success = result => console.log(JSON.stringify({...base,ok:true,result}));
if(mode==='wait'){setInterval(()=>{},1000)}
else if(mode==='large'){console.log('x'.repeat(10000))}
else if(mode==='malformed'){console.log('{')}
else if(mode==='wrong-version'){console.log(JSON.stringify({...base,api_version:2,ok:true,result:{}}))}
else if(mode==='wrong-command'){console.log(JSON.stringify({...base,command:'apply',ok:true,result:{}}))}
else if(mode==='wrong-status'){success({});process.exitCode=1}
else if(mode==='error'||mode==='usage'||mode==='bad-error'){
  process.exitCode=mode==='usage'?2:1;
  console.log(JSON.stringify({...base,ok:false,error:{code:mode==='usage'?'usage':'apply_failed',message:'fixture',nodes:mode==='bad-error'?[{node_id:'0'}]:[{node_id:0,message:'bad'}]}}))
}
else{console.error('diagnostic');success({arg})}
`;
const run = (mode: string, arg = '', timeoutMs = 5_000, maxBuffer = 100_000) => callCli(process.execPath, 'evaluate', [mode, arg], { prefix: ['-e', fixture, '--'], timeoutMs, maxBuffer });

test('concurrent async processes preserve literal Unicode / space / shell characters', async () => {
  const args = ['\u65e5\u672c\u8a9e a&b.morph', 'x; echo not-a-command', 'a"b', 'C:\\work folder\\x.morph'];
  const results = await Promise.all(args.map(arg => run('ok', arg)));
  assert.deepEqual(results.map(result => result.arg), args);
});
test('operational failure and usage preserve structured error', async () => {
  await assert.rejects(run('error'), (e: unknown) => e instanceof CliError && e.code === 'apply_failed' && e.exitCode === 1 && e.nodes[0].node_id === 0);
  await assert.rejects(run('usage'), (e: unknown) => e instanceof CliError && e.code === 'usage' && e.exitCode === 2);
});
for (const mode of ['malformed', 'wrong-version', 'wrong-command', 'wrong-status', 'bad-error']) {
  test('reject ' + mode, async () => assert.rejects(run(mode), ProtocolError));
}
test('process timeout is not a CLI application error', async () => assert.rejects(run('wait', '', 100), ProcessError));
test('bounded output', async () => assert.rejects(run('large', '', 5000, 100), ProcessError));
test('missing executable', async () => assert.rejects(callCli(process.execPath + '.missing', 'evaluate', []), ProcessError));
const node = (id: unknown, value: unknown) => ({ node_id: id, kind: 'add', disabled: false, data: { preview: [{ kind: 'number', value }] } });
const report = (...nodes: unknown[]) => ({ evaluation: { cancelled: false, nodes } });
test('runtime type checks: finite number and exact unique ID', () => {
  assert.equal(scalar(readEvaluation(report(node(0, 12)))[0]), 12);
  assert.throws(() => scalar(readEvaluation(report(node(0, '12')))[0]), ProtocolError);
  assert.throws(() => scalar(readEvaluation(report(node(0, Infinity)))[0]), ProtocolError);
  assert.throws(() => readEvaluation(report(node(9007199254740992, 12))), ProtocolError);
  assert.throws(() => readEvaluation(report(node(1, 12), node(1, 12))), ProtocolError);
  assert.throws(() => readEvaluation({ evaluation: { cancelled: true, nodes: [] } }), ProtocolError);
});
test('STL response subset refuses wrong types and false printability claims', () => {
  const stl = { format: 'binary_stl', units: 'millimeters', printability_verified: false, triangles: 12, mesh_count: 1, signed_volume_mm3: 2400 };
  assert.deepEqual(readStl(stl), { triangles: 12, meshCount: 1, volume: 2400 });
  assert.throws(() => readStl({ ...stl, triangles: '12' }), ProtocolError);
  assert.throws(() => readStl({ ...stl, printability_verified: true }), ProtocolError);
});
