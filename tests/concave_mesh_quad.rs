use nodes::engine::Evaluator;
use nodes::gh_params_mesh::run_item;
use nodes::model::{Graph, Mesh, NodeKind as K, Value};
use nodes::persistence::{Project, decode_project};

const CONCAVE: [[f64; 3]; 4] = [[0., 0., 0.], [2., 1., 0.], [4., 0., 0.], [0., 4., 0.]];

#[test]
fn saved_concave_quad_triangulates_inside_boundary() {
    let mut g = Graph::default();
    let quad = g.add(K::MeshQuadFrom4, [0.; 2]).unwrap();
    for (xyz, port) in CONCAVE.into_iter().zip(["a", "b", "c", "d"]) {
        let id = g.add(K::Point, [0.; 2]).unwrap();
        for (key, value) in ["x", "y", "z"].into_iter().zip(xyz) {
            g.node_mut(id).unwrap().params.insert(key.into(), value);
        }
        g.connect(id, quad, port).unwrap();
    }
    let area = g.add(K::MeshFaceAreas, [0.; 2]).unwrap();
    g.connect(quad, area, "mesh").unwrap();
    let stored = serde_json::to_vec(&Project::new("Concave quad", g)).unwrap();
    let graph = decode_project(&stored).unwrap().graph;
    let result = Evaluator::default().evaluate(&graph, &|| false);
    assert_eq!(
        result.outputs[&area].as_ref().unwrap().branches[&vec![0]],
        [Value::Number(4.), Value::Number(2.)]
    );
}

fn make(p: [[f64; 3]; 4]) -> std::sync::Arc<Mesh> {
    let values = p.map(Value::Point);
    let args = std::array::from_fn::<_, 4, _>(|i| &values[i]);
    let out = run_item(K::MeshQuadFrom4, &args, &|| false).unwrap();
    let Value::Mesh(m) = &out[0] else {
        panic!("expected mesh")
    };
    m.clone()
}

#[test]
fn cyclic_and_reversed_concavity_keep_winding_but_other_quads_keep_diagonal() {
    for sign in [1., -1.] {
        let mut polygon = CONCAVE;
        if sign < 0. {
            polygon.reverse();
        }
        for _ in 0..4 {
            let mesh = make(polygon);
            let mut twice_area = 0.;
            for face in &mesh.triangles {
                let [a, b, c] = face.map(|i| mesh.vertices[i as usize]);
                let nz = (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
                assert!(nz * sign > 0., "{polygon:?} {face:?}");
                twice_area += nz;
            }
            assert_eq!(twice_area, 12. * sign);
            polygon.rotate_left(1);
        }
    }
    let square = [[0., 0., 0.], [4., 0., 0.], [4., 4., 0.], [0., 4., 0.]];
    let mut nonplanar = CONCAVE;
    nonplanar[3][2] = 0.5;
    for points in [square, nonplanar] {
        assert_eq!(make(points).triangles, [[0, 1, 2], [0, 2, 3]]);
    }
}
