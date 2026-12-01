use nodes::engine::Evaluator;
use nodes::model::{Graph, NodeId, NodeKind as K, Value};
use nodes::persistence::{Project, decode_project};

fn point(g: &mut Graph, xyz: [f64; 3]) -> NodeId {
    let id = g.add(K::Point, [0.; 2]).unwrap();
    for (key, value) in ["x", "y", "z"].into_iter().zip(xyz) {
        g.node_mut(id).unwrap().params.insert(key.into(), value);
    }
    id
}

fn cube(g: &mut Graph) -> NodeId {
    let mesh = g.add(K::Box, [0.; 2]).unwrap();
    for key in ["width", "depth", "height"] {
        g.node_mut(mesh).unwrap().params.insert(key.into(), 10.);
    }
    mesh
}

#[test]
fn saved_rays_include_origin_hit_once_and_still_exclude_behind() {
    let mut g = Graph::default();
    let mesh = cube(&mut g);
    let mut checks = Vec::new();
    for (origin, direction, hits) in [
        (
            [-5., 1., 2.],
            [1., 0., 0.],
            vec![[-5., 1., 2.], [5., 1., 2.]],
        ),
        ([-5., 1., 2.], [-1., 0., 0.], vec![[-5., 1., 2.]]),
        (
            [-5., -5., 0.],
            [2., 0., 0.],
            vec![[-5., -5., 0.], [5., -5., 0.]],
        ),
        ([0., 1., 2.], [1., 0., 0.], vec![[5., 1., 2.]]),
        ([5.01, 1., 2.], [1., 0., 0.], vec![]),
    ] {
        let o = point(&mut g, origin);
        let d = point(&mut g, direction);
        let ray = g.add(K::MeshRayHits, [0.; 2]).unwrap();
        g.connect(mesh, ray, "mesh").unwrap();
        g.connect(o, ray, "origin").unwrap();
        g.connect(d, ray, "direction").unwrap();
        checks.push((ray, hits.into_iter().map(Value::Point).collect::<Vec<_>>()));
    }
    let saved = serde_json::to_vec(&Project::new("Ray origin QA", g)).unwrap();
    let graph = decode_project(&saved).unwrap().graph;
    let result = Evaluator::default().evaluate(&graph, &|| false);
    for (ray, hits) in checks {
        let values = result.outputs[&ray]
            .as_ref()
            .unwrap()
            .branches
            .values()
            .flatten()
            .cloned()
            .collect::<Vec<_>>();
        assert_eq!(values, hits);
    }
}

#[test]
fn solid_point_containment_keeps_the_original_parity_policy() {
    let mut g = Graph::default();
    let mesh = cube(&mut g);
    let checks = [([0., 1., 2.], 1.), ([6., 1., 2.], 0.)].map(|(p, expected)| {
        let p = point(&mut g, p);
        let inclusion = g.add(K::MeshInclusion, [0.; 2]).unwrap();
        g.connect(mesh, inclusion, "mesh").unwrap();
        g.connect(p, inclusion, "point").unwrap();
        (inclusion, expected)
    });
    let result = Evaluator::default().evaluate(&g, &|| false);
    for (inclusion, expected) in checks {
        assert_eq!(
            result.outputs[&inclusion].as_ref().unwrap().branches[&vec![0]],
            [Value::Number(expected)]
        );
    }
}
