//! Shared input fixture for candidate and unchanged baseline APIs.
use nodes::model::{Graph, Mesh, NodeId, NodeKind};
use nodes::multi_port::{PortProject, PortRef};
use nodes::persistence::Project;

pub fn add(graph: &mut Graph, kind: NodeKind) -> NodeId {
    graph.add(kind, [0., 0.]).unwrap()
}

pub fn point_graph(count: usize) -> (PortProject, Vec<NodeId>) {
    let mut graph = Graph::default();
    let points = (0..count)
        .map(|_| add(&mut graph, NodeKind::Point))
        .collect();
    // Heavy, disconnected branches: full evaluation must process them.
    for _ in 0..8 {
        let id = add(&mut graph, NodeKind::Sphere);
        let node = graph.node_mut(id).unwrap();
        node.params.insert("segments".into(), 128.);
        node.params.insert("rings".into(), 64.);
    }
    (
        PortProject::from_legacy(Project::new("demand", graph)).unwrap(),
        points,
    )
}

pub fn port(node: NodeId, port: u32) -> PortRef {
    PortRef { node, port }
}

pub fn grid(side: usize) -> Mesh {
    let mut mesh = Mesh::default();
    for y in 0..side {
        for x in 0..side {
            mesh.vertices.push([x as f64, y as f64, 0.]);
        }
    }
    for y in 0..side - 1 {
        for x in 0..side - 1 {
            let a = (y * side + x) as u32;
            let b = a + side as u32;
            mesh.triangles.extend([[a, a + 1, b], [a + 1, b + 1, b]]);
        }
    }
    mesh
}

fn quantile(mut times: Vec<f64>, percentile: usize) -> f64 {
    times.sort_by(f64::total_cmp);
    times[(times.len() * percentile).div_ceil(100) - 1]
}

pub fn print_quantiles(kind: &str, changed: usize, label: &str, times: Vec<f64>) {
    println!(
        "{kind} changed={changed} {label} p50_ms={} p95_ms={}",
        quantile(times.clone(), 50),
        quantile(times, 95)
    );
}
