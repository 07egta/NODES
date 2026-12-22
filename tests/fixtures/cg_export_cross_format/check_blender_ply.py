"""Numerical external PLY validation (Blender 4.3.2, no renderer or color management)."""
import bpy
from pathlib import Path
import sys
from tempfile import TemporaryDirectory
D = Path(sys.argv[-1])
names = {"fixture.obj","plain.ply","colored.ply","分割_01.ply","分割_02.ply"}
assert {p.name for p in D.iterdir()} == names
palette = [(230,75,53),(77,187,213)]
source_vertices = [
    [(0,0,0),(2,0,0),(0,3,0),(0,0,5)],
    [(11,-2,7),(15,-2,7),(11,4,7),(11,-2,9)],
]

def consume(path):
    bpy.ops.wm.read_factory_settings(use_empty=True)
    ok = bpy.ops.wm.ply_import(filepath=str(path), forward_axis='Y', up_axis='Z', import_colors='SRGB',
                               global_scale=1, use_scene_unit=False, merge_verts=False)
    assert ok == {'FINISHED'}, ok
    bpy.context.view_layer.update()
    objects = [o for o in bpy.context.scene.objects if o.type=='MESH']
    assert len(objects)==1, objects
    obj, = objects
    mesh=obj.data
    attr, = mesh.color_attributes
    assert attr.domain=='POINT' and attr.data_type in ('FLOAT_COLOR','BYTE_COLOR'),(attr.name,attr.domain,attr.data_type)
    assert len(attr.data)==len(mesh.vertices)
    pos = [tuple(obj.matrix_world@v.co) for v in mesh.vertices]
    graph=[set() for _ in pos]
    for polygon in mesh.polygons:
        ids=list(polygon.vertices)
        assert len(ids)==3
        for u in ids:
            graph[u].update(v for v in ids if v!=u)
    pending=set(range(len(pos)))
    groups=[]
    while pending:
        todo=[min(pending)]
        ids=set()
        while todo:
            i=todo.pop()
            if i not in ids:
                ids.add(i)
                todo.extend(graph[i]-ids)
        assert ids<=pending
        pending-=ids
        assert len(ids)==4 and sum(set(p.vertices)<=ids for p in mesh.polygons)==4
        xyz=sorted(pos[i] for i in ids)
        colors=[tuple(attr.data[i].color_srgb[:3]) for i in ids]
        assert all(0<=v<=1 for c in colors for v in c)
        groups.append((xyz,colors))
    return sorted(groups,key=lambda g:g[0])

def check_geometry(record, expected):
    got=record[0]
    assert len(got)==len(expected)
    assert max(abs(a-b) for p,q in zip(got,sorted(expected)) for a,b in zip(p,q))<1e-6,(got,expected)

def color_error(record, expected):
    return max(abs(a-b/255.) for color in record[1] for a,b in zip(color,expected))

def check(records, order, colors):
    assert len(records)==len(order)
    errors=[]
    for record, body, color in zip(records,order,colors):
        check_geometry(record,source_vertices[body])
        errors.append(color_error(record,color))
    assert max(errors) < 1.5/255., errors
    return max(errors)

combined = D/'colored.ply'
original=consume(combined)
errors=[check(original,[0,1],palette)]
for i in range(2):
    records=consume(D/f'分割_{i+1:02}.ply')
    errors.append(check(records,[i],[palette[i]]))

raw=bytearray(combined.read_bytes())
start=raw.index(b'end_header\n')+len(b'end_header\n')
assert b'property double x' in raw[:start] and b'element vertex 8\n' in raw[:start]
for i in range(8):
    rgb=start+27*i+24
    assert bytes(raw[rgb:rgb+3])==bytes(palette[i//4])
    raw[rgb:rgb+3]=bytes(palette[1-i//4])
with TemporaryDirectory(prefix='nodes-ply-control-') as temp:
    mutated = Path(temp) / 'color-swap-control.ply'
    mutated.write_bytes(raw)
    swap = consume(mutated)
assert [g[0] for g in swap]==[g[0] for g in original]
assert all(color_error(record,palette[i])>0.3 for i,record in enumerate(swap))
errors.append(check(swap,[0,1],list(reversed(palette))))
print("PLY Blender numerical consumer 4/4", bpy.app.version_string,"max sRGB normalized error", max(errors))
