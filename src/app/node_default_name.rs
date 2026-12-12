//! Restore the display name from existing node creation metadata.

use super::{Graph, NodeId, NodeKind, egui};

fn default_name(graph: &Graph, id: NodeId) -> Option<&str> {
    let node = graph.node(id)?;
    let name = if node.kind == NodeKind::Cluster {
        // A cluster instance is created with its definition's name, not the
        // generic Cluster kind label. Never rename the shared definition.
        let definition = node.cluster?;
        graph
            .clusters
            .iter()
            .find(|def| def.id == definition)?
            .name
            .as_str()
    } else {
        node.kind.spec().label
    };
    // Keep the existing Graph name validation contract even for damaged input.
    (name.len() <= 512 && !name.contains('\0')).then_some(name)
}

pub(super) fn show(ui: &mut egui::Ui, graph: &mut Graph, id: NodeId) -> egui::Response {
    let reset_to = default_name(graph, id);
    let enabled = reset_to
        .zip(graph.node(id))
        .is_some_and(|(default, node)| default != node.name.as_str());
    let response = ui
        .add_enabled(enabled, egui::Button::new("初期名に戻す"))
        .on_hover_text("ノードの種類名（まとめノードは部品定義名）に戻します。");
    if response.clicked()
        && let Some(default) = reset_to.map(str::to_owned)
        && let Some(node) = graph.node_mut(id)
    {
        node.name = default;
    }
    response
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::same_calculation;
    use nodes::{
        cluster,
        persistence::{self, Project},
    };

    fn frame(
        ctx: &egui::Context,
        graph: &mut Graph,
        id: NodeId,
        events: Vec<egui::Event>,
    ) -> (egui::Pos2, bool) {
        let mut button = None;
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(700., 400.),
                )),
                events,
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let response = show(ui, graph, id);
                    button = Some((response.rect.center(), response.clicked()));
                });
            },
        );
        button.expect("reset button must be drawn")
    }

    fn click(ctx: &egui::Context, graph: &mut Graph, id: NodeId) -> bool {
        let (pos, _) = frame(ctx, graph, id, vec![]);
        frame(ctx, graph, id, vec![egui::Event::PointerMoved(pos)]);
        let mut clicked = false;
        for pressed in [true, false] {
            let (_, result) = frame(
                ctx,
                graph,
                id,
                vec![egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                }],
            );
            clicked |= result;
        }
        clicked
    }

    #[test]
    fn reset_standard_node_long_empty_and_duplicate_names_keeps_connections() {
        let mut graph = Graph::default();
        let source = graph.add(NodeKind::Number, [0., 0.]).unwrap();
        let peer = graph.add(NodeKind::Number, [0., 200.]).unwrap();
        let target = graph.add(NodeKind::Add, [300., 0.]).unwrap();
        graph.connect(source, target, "a").unwrap();
        graph.connect(peer, target, "b").unwrap();
        let mut project = Project::new("初期名の回帰", graph);
        let expected = project.clone();
        let ctx = egui::Context::default();

        for name in ["設計".repeat(85) + "AB", String::new(), "日本語".into()] {
            project.graph.node_mut(source).unwrap().name = name;
            let renamed = project.clone();
            assert!(click(&ctx, &mut project.graph, source));
            assert_eq!(project, expected);
            assert!(same_calculation(&renamed.graph, &project.graph));
            assert_eq!(
                project.graph.node(source).unwrap().name,
                project.graph.node(peer).unwrap().name
            );
            let inputs = &project.graph.node(target).unwrap().inputs;
            assert_eq!(inputs["a"], source);
            assert_eq!(inputs["b"], peer);
            let bytes = persistence::encode_normal_copy(&project).unwrap();
            assert_eq!(persistence::decode_project(&bytes).unwrap(), expected);

            assert!(!click(&ctx, &mut project.graph, source));
            assert_eq!(project, expected);
        }
    }

    #[test]
    fn reset_cluster_instance_uses_definition_without_renaming_other_instances() {
        let mut graph = Graph::default();
        let inner = graph.add(NodeKind::Number, [0., 0.]).unwrap();
        let instance = cluster::group_nodes(&mut graph, &[inner], "日本語の部品").unwrap();
        let definition = graph.node(instance).unwrap().cluster.unwrap();
        let other = cluster::instantiate(&mut graph, definition, [200., 0.]).unwrap();
        graph.node_mut(other).unwrap().name = "別のインスタンス".into();
        let target = graph.add(NodeKind::Add, [400., 0.]).unwrap();
        // The cluster's output is generic; use its native graph connection API.
        graph.connect(instance, target, "a").unwrap();
        let mut project = Project::new("部品の初期名", graph);
        let expected = project.clone();
        project.graph.node_mut(instance).unwrap().name = "利用者の名前".into();
        let renamed = project.clone();
        let ctx = egui::Context::default();

        assert!(click(&ctx, &mut project.graph, instance));
        assert_eq!(project, expected);
        assert!(same_calculation(&renamed.graph, &project.graph));
        assert_eq!(project.graph.node(instance).unwrap().name, "日本語の部品");
        let bytes = persistence::encode_normal_copy(&project).unwrap();
        assert_eq!(persistence::decode_project(&bytes).unwrap(), expected);
    }

    #[test]
    fn missing_or_invalid_cluster_definition_cannot_publish_a_name() {
        let mut graph = Graph::default();
        let id = graph.add(NodeKind::Cluster, [0., 0.]).unwrap();
        graph.node_mut(id).unwrap().name = "保持する名前".into();
        let ctx = egui::Context::default();
        let before = graph.clone();
        assert!(!click(&ctx, &mut graph, id));
        assert!(!click(&ctx, &mut graph, before.next_id));
        assert_eq!(graph, before);

        // A valid instance whose definition was corrupted is also not reset.
        let mut graph = Graph::default();
        let inner = graph.add(NodeKind::Number, [0., 0.]).unwrap();
        let id = cluster::group_nodes(&mut graph, &[inner], "部品").unwrap();
        graph.node_mut(id).unwrap().name = "保持する名前".into();
        for invalid in ["a".repeat(513), "不正\0名".into()] {
            graph.clusters[0].name = invalid;
            let before = graph.clone();
            assert!(!click(&ctx, &mut graph, id));
            assert_eq!(graph, before);
        }
    }
}
