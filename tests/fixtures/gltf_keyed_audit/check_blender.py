"""Run Blender --background --python-exit-code 1 --python this.py -- GLB_DIRECTORY.

Measure world-space vertices via Blender's separate glTF importer. This is not
Khronos validation, pixel rendering, assembly fusion, or Windows evidence.
"""
import bpy
from pathlib import Path
import sys
import json
import struct

D = Path(sys.argv[-1])
FILE = D / '模型・寸法.glb'
TEXT = D / '模型・寸法.gltf'
TOL = 1e-6
BODY = ((.005, .045), (.0, .070), (-.033, -.013))
KEY = ((.030, .045), (.070, .080), (-.020, -.013))

def bounds(points):
    return tuple((min(p[i] for p in points), max(p[i] for p in points)) for i in range(3))

def exactly(found, want, tol=TOL):
    return all(abs(x-y) <= tol for a,b in zip(found,want) for x,y in zip(a,b))

def load(path):
    bpy.ops.wm.read_factory_settings(use_empty=True)
    assert bpy.ops.import_scene.gltf(filepath=str(path)) == {'FINISHED'}
    bpy.context.view_layer.update()
    objects = []
    for obj in bpy.context.scene.objects:
        if obj.type == 'MESH':
            pts = []
            for v in obj.data.vertices:
                x,y,z = obj.matrix_world @ v.co
                pts.append((x,z,-y))
            assert len(pts) == 8 and len(obj.data.polygons) == 12, (obj.name,len(pts),len(obj.data.polygons))
            objects.append(pts)
    assert len(objects) == 2
    return sorted(objects, key=lambda pts: bounds(pts)[1][0])

def pairs(path):
    body,key = load(path)
    return bounds(body),bounds(key),bounds(body+key)

def mutate(scale=False):
    raw = FILE.read_bytes()
    n,typ = struct.unpack_from('<II', raw, 12)
    assert typ == 0x4e4f534a
    spec = json.loads(raw[20:20+n])
    roots = spec['scenes'][spec.get('scene',0)]['nodes']
    assert len(roots) == 2
    if scale:
        spec['scenes'][spec.get('scene',0)]['nodes'] = [len(spec['nodes'])]
        spec['nodes'].append(dict(children=roots,scale=[1000]*3))
        path = D/'keyed-scale-1000.glb'
    else:
        assert all(k not in spec['nodes'][roots[1]] for k in ('matrix','translation','rotation','scale'))
        spec['nodes'][roots[1]]['translation'] = [-.020,0.,0.]
        path = D/'keyed-key-shift.glb'
    j = json.dumps(spec,separators=(',',':')).encode()
    j += b' ' *((-len(j))%4)
    suffix = raw[20+n:]
    path.write_bytes(struct.pack('<4sIIII',b'glTF',2,20+len(j)+len(suffix),len(j),typ)+j+suffix)
    return path

def multiply(b,s):
    return tuple(tuple(s*x for x in row) for row in b)

assert {p.name for p in D.iterdir()} == {FILE.name, TEXT.name}
spec = json.loads(TEXT.read_text(encoding='utf-8'))
assert len(spec.get('buffers', [])) == 1
assert all(b['uri'].startswith('data:') for b in spec['buffers'])
body,key,world = pairs(FILE)
text_body,text_key,text_world = pairs(TEXT)
for a,b in [(body,text_body),(key,text_key),(world,text_world)]:
    assert exactly(a,b), (a,b)
expected_world = ((.005,.045),(0.,.080),(-.033,-.013))
assert exactly(body,BODY) and exactly(key,KEY) and exactly(world,expected_world),(body,key,world)
big_body,big_key,big_world = pairs(mutate(scale=True))
assert not exactly(big_world,expected_world)
assert exactly(big_world,multiply(expected_world,1000),1e-4),big_world
assert exactly(big_body,multiply(BODY,1000),1e-4) and exactly(big_key,multiply(KEY,1000),1e-4)
same_body,shifted_key,same_world = pairs(mutate())
assert exactly(same_body,body) and exactly(same_world,world)
assert not exactly(shifted_key,key)
assert exactly(shifted_key,((.010,.025),KEY[1],KEY[2])),shifted_key
print("native-keyed glTF + GLB Blender independent loader: 4/4",bpy.app.version_string,body,key,world)
