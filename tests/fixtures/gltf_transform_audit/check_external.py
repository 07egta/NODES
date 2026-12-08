"""Read both original fixtures with external trimesh and its bundled Three.js viewer."""
import argparse
import base64
import json
import pathlib
import tempfile

import numpy as np
import trimesh
from playwright.sync_api import sync_playwright

EXPECTED = {
    'mirror': ([[-3, 2, 17], [-3, 0, 9], [-9, 0, 17]], [4, -12, 3], -1),
    'double_mirror': ([[9, 2, 17], [9, 0, 25], [3, 0, 17]], [4, -12, -3], 1),
    'matrix': ([[10, -1, 2], [14, -2, 2], [10, -2, 5]], [-3, -12, -4], 1),
    'identity': ([[0, 0, 0], [2, 0, 1], [0, 1, 1]], [-1, -2, 2], 1),
}


def unit(v):
    return np.asarray(v) / np.linalg.norm(v)


def check(records):
    assert set(records) == set(EXPECTED), records.keys()
    max_position, max_normal = 0.0, 0.0
    for name, (positions, normal, sign) in EXPECTED.items():
        record = records[name]
        p_error = np.max(np.abs(np.asarray(record['positions']) - positions))
        n_error = max(np.linalg.norm(np.asarray(n) - unit(normal)) for n in record['normals'])
        assert record['sign'] == sign, (name, record)
        assert p_error <= 1e-9 and n_error <= 1e-6, (name, p_error, n_error)
        max_position = max(max_position, p_error)
        max_normal = max(max_normal, n_error)
    return float(max_position), float(max_normal)


def read_trimesh(path):
    scene = trimesh.load_scene(path, process=False)
    records = {}
    for name in scene.graph.nodes_geometry:
        matrix, geometry = scene.graph[name]
        mesh = scene.geometry[geometry]
        moved = mesh.copy()
        moved.apply_transform(matrix)
        source_normals = mesh.vertex_normals
        world_normals = [unit(np.linalg.solve(matrix[:3, :3].T, n)) for n in source_normals]
        records[name] = dict(positions=trimesh.transform_points(mesh.vertices, matrix),
                             normals=[*world_normals, moved.face_normals[0]],
                             sign=int(np.sign(np.linalg.det(matrix[:3, :3]))))
    return check(records)


JS = r'''
const loader = new THREE.GLTFLoader();
loader.parse(Uint8Array.from(atob(INPUT_URI), c => c.charCodeAt(0)).buffer, "", gltf => {
  const scene = gltf.scene;
  scene.updateMatrixWorld(true);
  const records = {};
  scene.traverse(mesh => {
    if (!mesh.isMesh) return;
    const p = mesh.geometry.attributes.position, n = mesh.geometry.attributes.normal;
    const nm = new THREE.Matrix3().getNormalMatrix(mesh.matrixWorld);
    const vertices = Array.from({length:p.count}, (_,i) => new THREE.Vector3().fromBufferAttribute(p,i).applyMatrix4(mesh.matrixWorld));
    const normals = Array.from({length:n.count}, (_,i) => new THREE.Vector3().fromBufferAttribute(n,i).applyNormalMatrix(nm));
    const sign = Math.sign(mesh.matrixWorld.determinant());
    const idx = mesh.geometry.index;
    const [a,b,c] = [0,1,2].map(i => vertices[idx.getX(i)]);
    normals.push(b.clone().sub(a).cross(c.clone().sub(a)).multiplyScalar(sign).normalize());
    records[mesh.name] = {positions:vertices.map(v=>v.toArray()),normals:normals.map(v=>v.toArray()),sign};
  });
  scene.background = new THREE.Color(0xffffff);
  scene.add(new THREE.AmbientLight(0xffffff, 1.5));
  const camera = new THREE.OrthographicCamera(-16,16,16,-16,0.1,150);
  camera.position.set(2,-60,12); camera.up.set(0,0,1); camera.lookAt(2,0,12);
  window.audit = {records,revision:THREE.REVISION,renderError:"not attempted"};
  try {
  const renderer = new THREE.WebGLRenderer({antialias:false,preserveDrawingBuffer:true});
  renderer.setSize(512,512); document.body.appendChild(renderer.domElement);
  renderer.render(scene,camera);
  const gl = renderer.getContext();
  const pixels = new Uint8Array(512*512*4); gl.readPixels(0,0,512,512,gl.RGBA,gl.UNSIGNED_BYTE,pixels);
  let painted = 0;
  for(let i=0;i<pixels.length;i+=4) if(pixels[i]<250 || pixels[i+1]<250 || pixels[i+2]<250) painted++;
  window.audit = {records,painted,revision:THREE.REVISION,triangles:renderer.info.render.triangles};
  } catch (err) { window.audit.renderError = String(err); }
}, err => { window.audit = {error:String(err)}; });
'''


def read_viewer(path, browser, temp):
    archive = trimesh.util.decompress(trimesh.resources.get_bytes('templates/viewer.zip'), file_type='zip')
    template = archive['viewer.html.template'].read().decode('utf-8')
    prefix, sep, _ = template.partition('var camera,controls,scene,renderer,tracklight;')
    assert sep, 'Pinned viewer template changed'
    uri = base64.b64encode(path.read_bytes()).decode('ascii')
    html = temp / (path.name + '.html')
    html.write_text(prefix + JS.replace('INPUT_URI', json.dumps(uri)) + '</script></body></html>', encoding='utf-8')
    page = browser.new_page(viewport={'width':512,'height':512})
    try:
        page.on("pageerror", lambda e: print("pageerror", e))
        page.on("console", lambda e: print("console", e.text) if e.type == "error" else None)
        page.set_content(html.read_text(encoding="utf-8"))
        page.wait_for_function('window.audit !== undefined', timeout=5000)
        result = page.evaluate('window.audit')
        assert 'error' not in result, result
        if 'renderError' in result:
            return check(result['records']), result['renderError'], result['revision'], None
        assert result['painted'] > 0 and result['triangles'] == 4, result
        return check(result['records']), result['painted'], result['revision'], page.locator('canvas').screenshot()
    finally:
        page.close()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--chromium', required=True, help='Path to Chromium executable')
    args = parser.parse_args()
    root = pathlib.Path(__file__).resolve().parent
    print('trimesh', trimesh.__version__, 'numpy', np.__version__)
    with tempfile.TemporaryDirectory() as work, sync_playwright() as p:
        browser = p.chromium.launch(executable_path=args.chromium, args=['--no-sandbox','--enable-unsafe-swiftshader','--use-angle=swiftshader'])
        try:
            images = []
            for ext in ('gltf','glb'):
                path = root / ('hierarchy.' + ext)
                errors = read_trimesh(path)
                viewer_errors, painted, revision, screenshot = read_viewer(path,browser,pathlib.Path(work))
                images.append(screenshot)
                print(ext, 'trimesh max position(m)/normal error', errors,
                      'Three.js r'+revision, 'max position(m)/normal error', viewer_errors,
                      'render result', painted)
            if all(image is not None for image in images):
                assert images[0] == images[1], 'External viewer images differ'
                print('External viewer canvas PNGs identical')
            else:
                print('External viewer raster comparison NOT RUN')
        finally:
            browser.close()


if __name__ == '__main__':
    main()
