//! Build, reuse and save a parametric spiral tube with the existing evaluator.
use nodes::cluster;
use nodes::cluster_reuse::{duplicate_instance, fork_revision, instantiate_bound};
use nodes::engine::Evaluator;
use nodes::model::{Graph, NodeId, NodeKind as K, Tree};
use nodes::persistence::{self, Project};
use std::path::PathBuf;

fn output(graph: &Graph, id: NodeId) -> Result<Tree, String> {
    Evaluator::default()
        .evaluate(graph, &|| false)
        .outputs
        .remove(&id)
        .ok_or_else(|| "missing output".to_owned())?
}

fn main() -> Result<(), String> {
    let path = std::env::args_os()
        .nth(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("spiral-tube.morph"));
    let mut graph = Graph::default();
    let radius = graph.add(K::Number, [0., 0.])?;
    graph
        .node_mut(radius)
        .unwrap()
        .params
        .insert("value".into(), 20.);
    let helix = graph.add(K::Helix, [200., 0.])?;
    graph.node_mut(helix).unwrap().params.extend([
        ("height".into(), 40.),
        ("turns".into(), 2.),
        ("segments".into(), 64.),
    ]);
    graph.connect(radius, helix, "radius")?;
    let pipe = graph.add(K::Pipe, [400., 0.])?;
    graph
        .node_mut(pipe)
        .unwrap()
        .params
        .extend([("radius".into(), 2.), ("sides".into(), 8.)]);
    graph.connect(helix, pipe, "curve")?;
    let expected = output(&graph, pipe)?;
    let grouped = cluster::group_nodes(&mut graph, &[helix, pipe], "Spiral tube")?;
    let def = graph.node(grouped).unwrap().cluster.unwrap();
    let copy = duplicate_instance(&mut graph, grouped, [300., 200.])?;
    let revision = fork_revision(&mut graph, def, "Spiral tube", 2)?;
    let bindings = graph.node(grouped).unwrap().inputs.clone();
    let revised = instantiate_bound(&mut graph, revision, [300., 400.], &bindings)?;
    for id in [grouped, copy, revised] {
        if output(&graph, id)? != expected {
            return Err(format!("geometry differs for instance {id}"));
        }
    }
    persistence::save(&path, &Project::new("Spiral tube reusable part", graph))?;
    println!("Saved {}", path.display());
    Ok(())
}
