const assert = require('node:assert/strict');
const fs = require('node:fs');
const crypto = require('node:crypto');
const path = require('node:path');
const expectedPng = '43988c99c4e383b2ed61f0b85811776af886a855a82b59e6b35fea12a2961d2f';
const decode = (uri, prefix) => {
  assert.ok(uri.startsWith(prefix));
  return Buffer.from(uri.slice(prefix.length), 'base64');
};
function inspect(bytes) {
  let json, bin;
  if (bytes.subarray(0, 4).toString() === 'glTF') {
    assert.equal(bytes.readUInt32LE(4), 2);
    assert.equal(bytes.readUInt32LE(8), bytes.length);
    const n = bytes.readUInt32LE(12);
    assert.equal(n % 4, 0);
    assert.equal(bytes.subarray(16, 20).toString(), 'JSON');
    json = JSON.parse(bytes.subarray(20, 20 + n));
    const start = 20 + n;
    const m = bytes.readUInt32LE(start);
    assert.equal(m % 4, 0);
    assert.equal(bytes.subarray(start + 4, start + 8).toString('hex'), '42494e00');
    assert.equal(start + 8 + m, bytes.length);
    assert.equal(json.buffers[0].uri, undefined);
    const declared = json.buffers[0].byteLength;
    assert.ok(m >= declared && m - declared <= 3);
    bin = bytes.subarray(start + 8, start + 8 + declared);
    assert.ok(bytes.subarray(start + 8 + declared).every(b => b === 0));
  } else {
    json = JSON.parse(bytes);
    bin = decode(json.buffers[0].uri, 'data:application/octet-stream;base64,');
  }
  assert.equal(bin.length, 170);
  assert.equal(json.buffers[0].byteLength, bin.length);
  const image = json.images[0];
  const view = json.bufferViews[image.bufferView];
  assert.equal(image.mimeType, 'image/png');
  assert.equal(view.buffer, 0);
  assert.equal(view.byteOffset, 100);
  assert.equal(view.byteLength, 70);
  assert.equal(view.target, undefined);
  const png = bin.subarray(view.byteOffset, view.byteOffset + view.byteLength);
  assert.equal(crypto.createHash('sha256').update(png).digest('hex'), expectedPng);
  assert.deepEqual(png, decode(json.images[1].uri, 'data:image/png;base64,'));
  assert.deepEqual(json.textures, [{sampler: 0, source: 0}, {sampler: 0, source: 1}]);
  assert.deepEqual(json.samplers, [{magFilter: 9729, minFilter: 9729, wrapS: 33071, wrapT: 33648}]);
  assert.equal(json.materials[0].pbrMetallicRoughness.baseColorTexture.index, 0);
  assert.equal(json.materials[0].pbrMetallicRoughness.metallicRoughnessTexture.index, 1);
  assert.equal(json.materials[0].emissiveTexture.index, 0);
  assert.equal(json.meshes[0].primitives[0].material, 0);
  assert.equal(json.meshes[0].primitives[0].attributes.TEXCOORD_0, 2);
  return {json, bin};
}
async function main() {
  const args = process.argv.slice(2);
  const rawOnly = args[0] === '--raw-only';
  if (rawOnly) args.shift();
  assert.ok(args.length, 'Supply actual exported glTF and GLB paths');
  const reference = inspect(fs.readFileSync(path.join(__dirname, 'textured.gltf')));
  const validator = rawOnly ? null : require('gltf-validator');
  for (const filename of args) {
    const bytes = fs.readFileSync(filename);
    const actual = inspect(bytes);
    assert.deepEqual(actual.bin, reference.bin);
    for (const key of ['asset', 'scenes', 'scene', 'nodes', 'meshes', 'materials', 'textures', 'samplers', 'images', 'accessors', 'bufferViews']) {
      assert.deepEqual(actual.json[key], reference.json[key], key);
    }
    if (validator) {
      const report = await validator.validateBytes(new Uint8Array(bytes), {uri: path.basename(filename)});
      console.log(JSON.stringify(report, null, 2));
      assert.equal(report.issues.numErrors, 0);
    }
    console.log(`${filename}: independent byte/reference checks passed; Khronos ${validator ? 'zero errors' : 'NOT RUN'}`);
  }
}
main().catch(error => { console.error(error); process.exitCode = 1; });
