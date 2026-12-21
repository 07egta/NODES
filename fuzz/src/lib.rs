//! Shared coverage-guided harnesses and stable-Cargo regression entry points.
//! Only in-memory parsers and explicitly constructed pure graphs are executed.
//! Errors are expected; assertions/panics are not caught.

use nodes::data_tree;
use nodes::graph_api::{self, Edit, Request};
use nodes::model::{Graph, MAX_TRIANGLES, MAX_VERTICES, Mesh, NodeKind, Tree, Value};
use nodes::multi_port::{PortEvaluator, PortProject, PortRef, X_PORT, Y_PORT, Z_PORT};
use nodes::{cluster, expr, ghx, import, kernel_bridge, persistence, robust_geometry};

fn word(data: &[u8]) -> u64 {
    let mut bytes = [0; 8];
    let n = data.len().min(bytes.len());
    bytes[..n].copy_from_slice(&data[..n]);
    u64::from_le_bytes(bytes)
}

fn numbers<const N: usize>(data: &[u8]) -> [f64; N] {
    std::array::from_fn(|i| f64::from_bits(word(data.get(i * 8..).unwrap_or_default())))
}

pub fn morph(data: &[u8]) {
    if let Ok(project) = persistence::decode_project(data) {
        project.validate().expect("accepted v1 project is invalid");
        if let Ok(encoded) = persistence::encode_normal_copy(&project) {
            persistence::decode_project(&encoded).expect("v1 encoder emitted unreadable bytes");
        }
    }
    if let Ok(doc) = PortProject::decode(data) {
        doc.validate().expect("accepted tagged project is invalid");
        if let Ok(encoded) = doc.encode() {
            PortProject::decode(&encoded).expect("tagged encoder emitted unreadable bytes");
        }
    }
}

pub fn morphpart(data: &[u8]) {
    let mut graph = Graph::default();
    let before = graph.clone();
    match cluster::import_part(&mut graph, data) {
        Ok(_) => graph.validate().expect("accepted part corrupted graph"),
        Err(_) => assert_eq!(graph, before, "failed part import mutated graph"),
    }
}

pub fn ghx(data: &[u8]) {
    let report = ghx::inspect(data);
    if let Ok(project) = ghx::convert(data) {
        assert!(report.is_ok(), "conversion bypassed inspection");
        project.validate().expect("converted graph is invalid");
    }
}

fn mesh_contract(mesh: &Mesh) {
    assert!(mesh.vertices.len() <= MAX_VERTICES);
    assert!(mesh.triangles.len() <= MAX_TRIANGLES);
    assert!(mesh.vertices.iter().flatten().all(|v| v.is_finite()));
    for face in &mesh.triangles {
        assert!(face.iter().all(|&i| (i as usize) < mesh.vertices.len()));
    }
}

pub fn stl(data: &[u8]) {
    if let Ok(mesh) = import::parse_stl(data, &|| false) {
        mesh_contract(&mesh);
    }
}

pub fn rhino(data: &[u8]) {
    if let Ok(mesh) = import::parse_3dm(data, &|| false) {
        mesh_contract(&mesh);
    }
    let _ = import::parse_3dm_brep_scene(data, &|| false);
}

pub fn step(data: &[u8]) {
    if let Ok(text) = std::str::from_utf8(data) {
        let _ = kernel_bridge::step_import_document(text, &|| false);
    }
}

fn apply_checked(graph: &mut Graph, request: &Request) {
    let before = graph.clone();
    match graph_api::apply(graph, request) {
        Ok(aliases) => {
            graph.validate().expect("accepted transaction is invalid");
            graph_api::validate_safe(graph).expect("transaction bypassed safe graph policy");
            assert!(aliases.values().all(|id| graph.node(*id).is_some()));
        }
        Err(_) => assert_eq!(*graph, before, "failed transaction changed graph"),
    }
}

pub fn graph_request(data: &[u8]) {
    if let Ok(request) = graph_api::parse_request(data) {
        apply_checked(&mut Graph::default(), &request);
    }
}

pub fn graph_edit(data: &[u8]) {
    let mut graph = Graph::default();
    graph.add(NodeKind::Number, [0.; 2]).unwrap();
    graph.add(NodeKind::Add, [200., 0.]).unwrap();
    // Bounded stateful transactions, with some deliberate bad IDs, ports and floats.
    for (index, batch) in data.as_chunks::<12>().0.iter().take(32).enumerate() {
        let edits = batch
            .as_chunks::<6>()
            .0
            .iter()
            .enumerate()
            .map(|(slot, b)| {
                let node = (b[1] % 8).to_string();
                let from = (b[2] % 8).to_string();
                let input = ["a", "b", "value", "missing"][usize::from(b[3] % 4)].to_owned();
                let bits = u32::from_le_bytes([b[2], b[3], b[4], b[5]]);
                let value = f64::from(f32::from_bits(bits));
                match b[0] % 7 {
                    0 => Edit::Add {
                        alias: format!("n{index}_{slot}"),
                        kind: [NodeKind::Number, NodeKind::Add, NodeKind::Point]
                            [usize::from(b[4] % 3)],
                        position: [f32::from(b[5]), 0.],
                    },
                    1 => Edit::Connect {
                        from,
                        to: node,
                        input,
                    },
                    2 => Edit::Set { node, input, value },
                    3 => Edit::Disconnect { to: node, input },
                    4 => Edit::Reset { node, input },
                    5 => Edit::Move {
                        node,
                        position: [value as f32, 0.],
                    },
                    _ => Edit::Remove { node },
                }
            })
            .collect();
        apply_checked(
            &mut graph,
            &Request {
                api_version: graph_api::API_VERSION,
                edits,
            },
        );
    }
}

pub fn data_tree(data: &[u8]) {
    let mut tree = Tree::default();
    for b in data.as_chunks::<5>().0.iter().take(64) {
        let depth = usize::from(b[0] % 35);
        let index = if b[1] == 255 {
            u32::MAX
        } else {
            u32::from(b[1])
        };
        let mut path = vec![index; depth];
        if let Some(last) = path.last_mut() {
            *last = u32::from(b[2]);
        }
        let branch = tree.branches.entry(path).or_default();
        if b[3].is_multiple_of(2) {
            branch.push(Value::Number(f64::from(b[4] as i8)));
        }
    }
    let valid = data_tree::validate_topology(&tree).is_ok();
    if let Ok(flat) = data_tree::flatten(&tree) {
        assert!(valid);
        let expected: Vec<_> = tree.branches.values().flatten().cloned().collect();
        assert_eq!(flat.branches.get(&[0][..]).unwrap(), &expected);
    }
    if let Ok(reversed) = data_tree::reverse(&tree) {
        assert!(valid);
        assert_eq!(data_tree::reverse(&reversed).unwrap(), tree);
    }
    let offset = word(data) as i32;
    let size = usize::from(data.first().copied().unwrap_or(0));
    for output in [
        data_tree::graft(&tree),
        data_tree::simplify(&tree),
        data_tree::shift_paths(&tree, offset),
        data_tree::partition(&tree, size),
    ]
    .into_iter()
    .flatten()
    {
        assert!(valid);
        data_tree::validate_topology(&output).unwrap();
        assert_eq!(output.item_count(), tree.item_count());
    }
    if let Ok(outputs) = data_tree::cross_reference(&[tree.clone(), tree]) {
        assert_eq!(outputs.len(), 2);
        assert_eq!(
            data_tree::statistics(&outputs[0]),
            data_tree::statistics(&outputs[1])
        );
    }
}

pub fn geometry(data: &[u8]) {
    let v = numbers::<12>(data);
    let a = [v[0], v[1]];
    let b = [v[2], v[3]];
    let c = [v[4], v[5]];
    let p = [v[6], v[7]];
    let sign = robust_geometry::orient2d(a, b, c).map(|x| x.sign);
    assert_eq!(sign.is_some(), v[..6].iter().all(|x| x.is_finite()));
    assert_eq!(
        sign.map(std::cmp::Ordering::reverse),
        robust_geometry::orient2d(b, a, c).map(|x| x.sign)
    );
    let sign = robust_geometry::incircle2d(a, b, c, p).map(|x| x.sign);
    assert_eq!(sign.is_some(), v[..8].iter().all(|x| x.is_finite()));
    assert_eq!(
        sign.map(std::cmp::Ordering::reverse),
        robust_geometry::incircle2d(b, a, c, p).map(|x| x.sign)
    );
    let a = [v[0], v[1], v[2]];
    let b = [v[3], v[4], v[5]];
    let c = [v[6], v[7], v[8]];
    let d = [v[9], v[10], v[11]];
    let sign = robust_geometry::orient3d(a, b, c, d).map(|x| x.sign);
    assert_eq!(sign.is_some(), v.iter().all(|x| x.is_finite()));
    assert_eq!(
        sign.map(std::cmp::Ordering::reverse),
        robust_geometry::orient3d(b, a, c, d).map(|x| x.sign)
    );
}

pub fn numeric(data: &[u8]) {
    let vars = numbers::<4>(data);
    let text = data.get(32..).unwrap_or_default();
    let Ok(source) = std::str::from_utf8(text) else {
        return;
    };
    let ast = expr::parse(source);
    let ir = expr::CompiledExpr::compile(source);
    match (ast, ir) {
        (Ok(ast), Ok(ir)) => match (ast.eval(vars), ir.eval(vars)) {
            (Ok(a), Ok(b)) => assert_eq!(a.to_bits(), b.to_bits()),
            (Err(a), Err(b)) => assert_eq!(a, b),
            _ => panic!("AST and IR disagree on numeric result"),
        },
        (Err(a), Err(b)) => assert_eq!(a, b),
        _ => panic!("AST and IR disagree on parser result"),
    }
}

pub fn multi_port(data: &[u8]) {
    let xyz: [f64; 3] = std::array::from_fn(|i| {
        let bits = word(data.get(i * 2..).unwrap_or_default()) as i16;
        f64::from(bits)
    });
    let mut graph = Graph::default();
    let point = graph.add(NodeKind::Point, [0.; 2]).unwrap();
    for (key, value) in ["x", "y", "z"].into_iter().zip(xyz) {
        graph
            .node_mut(point)
            .unwrap()
            .params
            .insert(key.into(), value);
    }
    let mut doc = PortProject::from_legacy(persistence::Project::new("fuzz", graph)).unwrap();
    let ports = [X_PORT, Y_PORT, Z_PORT].map(|port| PortRef { node: point, port });
    let mut sinks = Vec::new();
    for port in ports {
        let sink = doc.project.graph.add(NodeKind::Add, [200., 0.]).unwrap();
        doc.project
            .graph
            .node_mut(sink)
            .unwrap()
            .params
            .insert("b".into(), 0.);
        doc.connect(port, sink, "a").unwrap();
        sinks.push(sink);
    }
    let bytes = doc.encode().unwrap();
    let bad = PortRef {
        node: point,
        port: u32::MAX,
    };
    assert!(doc.connect(bad, sinks[0], "a").is_err());
    assert_eq!(
        doc.encode().unwrap(),
        bytes,
        "failed wire edit changed data"
    );
    let doc = PortProject::decode(&bytes).unwrap();
    let out = PortEvaluator::default()
        .evaluate(&doc, &[], &|| false)
        .unwrap();
    for ((port, sink), expected) in ports.into_iter().zip(sinks).zip(xyz) {
        for key in [port, PortRef::primary(sink)] {
            let tree = out.outputs[&key].as_ref().unwrap();
            assert_eq!(tree.item_count(), 1);
            assert_eq!(
                tree.branches
                    .values()
                    .flatten()
                    .next()
                    .unwrap()
                    .number()
                    .unwrap(),
                expected
            );
        }
    }
}
