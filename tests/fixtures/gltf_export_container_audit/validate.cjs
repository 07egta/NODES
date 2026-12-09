// Run on real NODES-generated output, not a reimplementation of its encoder.
// npm install --prefix <scratch> --ignore-scripts gltf-validator@2.0.0-dev.3.10
// node validate.cjs <fixture-dir> <scratch>/node_modules/gltf-validator
'use strict';
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const { createHash } = require('node:crypto');
const [dir, validatorPath] = process.argv.slice(2);
if (!dir || !validatorPath) throw new Error('Expected fixture dir and validator module path');
const validator = require(path.resolve(validatorPath));

function readAsset(file) {
  const bytes = fs.readFileSync(file);
  if (file.endsWith('.gltf')) {
    const j = JSON.parse(bytes.toString('utf8'));
    const buffers = j.buffers.map(b => {
      const prefix = 'data:application/octet-stream;base64,';
      assert.ok(b.uri.startsWith(prefix), 'expected embedded buffer');
      const data = Buffer.from(b.uri.slice(prefix.length), 'base64');
      assert.equal(data.length, b.byteLength);
      return data;
    });
    return { bytes, j, buffers };
  }
  assert.equal(bytes.toString('ascii', 0, 4), 'glTF');
  assert.equal(bytes.readUInt32LE(4), 2);
  assert.equal(bytes.readUInt32LE(8), bytes.length);
  const n = bytes.readUInt32LE(12);
  assert.equal(n % 4, 0);
  assert.equal(bytes.readUInt32LE(16), 0x4e4f534a);
  const j = JSON.parse(bytes.toString('utf8', 20, 20 + n));
  const binOffset = 20 + n;
  const binLength = bytes.readUInt32LE(binOffset);
  assert.equal(binLength % 4, 0);
  assert.equal(bytes.readUInt32LE(binOffset + 4), 0x004e4942);
  assert.equal(binOffset + 8 + binLength, bytes.length);
  assert.equal(j.buffers.length, 1);
  assert.equal(j.buffers[0].uri, undefined);
  const declared = j.buffers[0].byteLength;
  assert.ok(binLength - declared >= 0 && binLength - declared <= 3);
  const bin = bytes.subarray(binOffset + 8);
  assert.ok(bin.subarray(declared).every(x => x === 0));
  return { bytes, j, buffers: [bin.subarray(0, declared)] };
}
function accessor(asset, index) {
  const a = asset.j.accessors[index];
  const v = asset.j.bufferViews[a.bufferView];
  const size = {5121: 1, 5123: 2, 5125: 4, 5126: 4}[a.componentType];
  const width = {SCALAR: 1, VEC3: 3}[a.type];
  const stride = v.byteStride || size * width;
  const start = (v.byteOffset || 0) + (a.byteOffset || 0);
  const buf = asset.buffers[v.buffer];
  return Array.from({length: a.count}, (_, i) => Array.from({length: width}, (_, k) => {
    const offset = start + i * stride + k * size;
    return a.componentType === 5126 ? buf.readFloatLE(offset) : buf.readUIntLE(offset, size);
  }));
}
function equalVector(actual, expected) {
  assert.equal(actual.length, expected.length);
  actual.forEach((v, i) => assert.ok(Number.isFinite(v) && Math.abs(v - expected[i]) < 1e-6));
}
function native(asset) {
  const {j} = asset;
  assert.deepEqual(j.scenes[j.scene].nodes, [0, 1]);
  assert.equal(j.materials, undefined);
  [65535, 65536].forEach((count, i) => {
    const n = j.nodes[i];
    assert.equal(n.mesh, i);
    for (const key of ['matrix', 'translation', 'rotation', 'scale']) assert.equal(n[key], undefined);
    const p = j.meshes[n.mesh].primitives[0];
    assert.equal(p.material, undefined);
    assert.equal(p.attributes.NORMAL, undefined);
    assert.equal(j.accessors[p.indices].componentType, i === 0 ? 5123 : 5125);
    const positions = accessor(asset, p.attributes.POSITION);
    assert.equal(positions.length, count);
    equalVector(positions[0], [i * 10, 0, 0]);
    equalVector(positions[1], [i * 10 + 1, 0, 0]);
    equalVector(positions[count - 1], [i * 10, 2, 0]);
    assert.deepEqual(accessor(asset, p.indices), [[0], [1], [count - 1]]);
  });
}
function materials(asset) {
  const {j} = asset;
  assert.deepEqual(j.nodes[0].translation, [4, 5, 6]);
  const p = j.meshes[0].primitives;
  assert.deepEqual(p.map(x => x.material), [1, 0, undefined]);
  assert.equal(j.materials[0].alphaMode, 'MASK');
  assert.equal(j.materials[0].alphaCutoff, 0.25);
  assert.equal(j.materials[1].alphaMode, 'BLEND');
  assert.equal(j.materials[1].doubleSided, true);
  equalVector(j.materials[0].pbrMetallicRoughness.baseColorFactor, [0.1, 0.2, 0.3, 0.4]);
  equalVector(j.materials[1].pbrMetallicRoughness.baseColorFactor, [0.8, 0.6, 0.4, 0.5]);
  assert.equal(j.materials[0].pbrMetallicRoughness.metallicFactor, 0.25);
  assert.equal(j.materials[0].pbrMetallicRoughness.roughnessFactor, 0.75);
  assert.equal(j.materials[1].pbrMetallicRoughness.metallicFactor, 0.5);
  assert.equal(j.materials[1].pbrMetallicRoughness.roughnessFactor, 0.25);
  for (const primitive of p) {
    const positions = accessor(asset, primitive.attributes.POSITION);
    positions.forEach((v, i) => equalVector(v, [[0,0,0],[2,0,0],[0,3,0]][i]));
    accessor(asset, primitive.attributes.NORMAL).forEach(v => equalVector(v, [0,0,1]));
    assert.deepEqual(accessor(asset, primitive.indices), [[0], [1], [2]]);
  }
}
async function validate(bytes, name, expectedError = false) {
  const report = await validator.validateBytes(new Uint8Array(bytes), {
    uri: name, maxIssues: 0, writeTimestamp: false
  });
  fs.writeFileSync(path.join(dir, name + '.report.json'), JSON.stringify(report, null, 2));
  console.log(JSON.stringify({
    name, sha256: createHash('sha256').update(bytes).digest('hex'),
    validator: report.validatorVersion,
    errors: report.issues.numErrors, warnings: report.issues.numWarnings
  }));
  if (expectedError) assert.ok(report.issues.numErrors > 0, 'negative control unexpectedly passed');
  else assert.equal(report.issues.numErrors, 0, name + ' failed Khronos validation');
}
(async () => {
  for (const ext of ['gltf', 'glb']) {
    for (const [stem, oracle] of [['boundary', native], ['materials', materials]]) {
      const name = stem + '.' + ext;
      const asset = readAsset(path.join(dir, name));
      await validate(asset.bytes, name);
      oracle(asset);
    }
  }
  // Fail-closed controls, derived from independently checked actual output.
  const invalidMaterial = readAsset(path.join(dir, 'materials.gltf')).j;
  invalidMaterial.meshes[0].primitives[0].material = 999;
  await validate(Buffer.from(JSON.stringify(invalidMaterial)), 'invalid-material.gltf', true);
  const badNormal = readAsset(path.join(dir, 'materials.gltf'));
  badNormal.buffers[1].writeFloatLE(2, 44);
  badNormal.j.buffers[1].uri = 'data:application/octet-stream;base64,' + badNormal.buffers[1].toString('base64');
  await validate(Buffer.from(JSON.stringify(badNormal.j)), 'invalid-normal.gltf', true);
})().catch(e => { console.error(e); process.exitCode = 1; });
