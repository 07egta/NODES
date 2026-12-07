//! Generates deterministic native canvas fixtures, outside measured sessions.
//! Usage: cargo run --release --locked --example desktop_perf_fixture -- NEW_DIRECTORY
use nodes::model::{Graph, NodeKind};
use nodes::persistence::{self, Project};
use std::path::Path;

fn fixture(count: usize) -> Result<Project, String> {
    let mut graph = Graph::default();
    let mut previous = None;
    for index in 0..count {
        let position = [
            (index % 20) as f32 * 220.0,
            (index / 20) as f32 * 140.0,
        ];
        let kind = if index == 0 {
            NodeKind::Number
        } else {
            NodeKind::Add
        };
        let id = graph.add(kind, position)?;
        let node = graph.node_mut(id).ok_or("missing fixture node")?;
        if let Some(source) = previous {
            node.params.insert("b".into(), 1.0);
            node.inputs.insert("a".into(), source);
        } else {
            node.params.insert("value".into(), 1.0);
        }
        previous = Some(id);
    }
    graph.validate()?;
    let mut project = Project::new(&format!("Desktop performance {count}"), graph);
    project.pan = [0.0, 0.0];
    project.zoom = 1.0;
    Ok(project)
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args_os().skip(1);
    let destination = args.next().ok_or("expected NEW_DIRECTORY")?;
    if args.next().is_some() {
        return Err("expected exactly one NEW_DIRECTORY".into());
    }
    let directory = Path::new(&destination);
    std::fs::create_dir(directory)?;
    for count in [100, 1_000, 10_000] {
        let project = fixture(count)?;
        let path = directory.join(format!("canvas-{count}.morph"));
        persistence::save(&path, &project)?;
        let decoded = persistence::load(&path)?;
        if decoded != project {
            return Err("fixture roundtrip mismatch".into());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_node_count_and_stable_layout() -> Result<(), String> {
        let first = fixture(100)?;
        let second = fixture(100)?;
        assert_eq!(first.graph.nodes.len(), 100);
        assert_eq!(first, second);
        Ok(())
    }
}
