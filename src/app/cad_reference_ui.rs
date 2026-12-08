//! Object-reference selection for existing legacy geometry parameters.
use eframe::egui;
use nodes::cad_scene::{ObjectId, parameter_reference_type};
use nodes::model::{DataType, NodeId};
use nodes::persistence::Project;

enum Action {
    Assign(ObjectId),
    Refresh,
    Detach,
}

/// No pending object ID survives a menu dismissal or document switch.
/// A click on an enabled object is the explicit assignment confirmation.
pub(super) fn show(
    ui: &mut egui::Ui,
    project: &mut Project,
    node_id: NodeId,
) -> Option<Result<&'static str, String>> {
    let node = project.graph.node(node_id)?;
    let expected = parameter_reference_type(node.kind)?;
    let reference = project
        .cad_scene
        .references()
        .iter()
        .find(|r| r.node == node_id);
    ui.separator();
    ui.label("CAD オブジェクト参照");
    if expected == DataType::Any {
        ui.label("汎用参照（曲面・B-rep・SubD などを含む）");
    } else {
        ui.label(format!("対象の型: {}", expected.label()));
    }
    let mut action = None;
    if let Some(reference) = reference {
        if let Some(object) = project.cad_scene.get(reference.object) {
            ui.label(format!(
                "参照先 #{}: {}",
                object.id().0,
                object.metadata().name
            ));
            if object.revision() != reference.snapshot_revision {
                ui.label("形状が更新されています。参照を更新してください。");
            }
        } else {
            ui.label("参照先が見つかりません。");
        }
        ui.horizontal(|ui| {
            if ui.button("参照を更新").clicked() {
                action = Some(Action::Refresh);
            }
            if ui.button("リンク解除（固定値を保持）").clicked() {
                action = Some(Action::Detach);
            }
        });
    }
    let can_assign = node.inputs.is_empty() && (node.baked.is_none() || reference.is_some());
    if !can_assign {
        ui.label("接続または固定を解除すると参照を設定できます。");
    }
    if project.cad_scene.objects().is_empty() {
        ui.label("この作品に CAD オブジェクトがありません。");
    }
    ui.add_enabled_ui(
        can_assign && !project.cad_scene.objects().is_empty(),
        |ui| {
            ui.push_id(("cad_parameter_reference", node_id), |ui| {
                ui.menu_button("CAD オブジェクトを選択", |ui| {
                    ui.label("設定するオブジェクトを選択してください。");
                    if ui.button("選択を取り消す").clicked() {
                        ui.close();
                    }
                    egui::ScrollArea::vertical().max_height(240.).show(ui, |ui| {
                        for object in project.cad_scene.objects() {
                            let kind = object.reference_type_hint();
                            let compatible = kind
                                .is_some_and(|kind| expected == DataType::Any || kind == expected);
                            let label = format!(
                                "#{} {} ({}){}",
                                object.id().0,
                                object.metadata().name,
                                kind.map_or("不明", DataType::label),
                                if compatible { "" } else { " 型不一致" }
                            );
                            if ui.add_enabled(compatible, egui::Button::new(label)).clicked() {
                                action = Some(Action::Assign(object.id()));
                                ui.close();
                            }
                        }
                    });
                });
            });
        },
    );
    ui.separator();
    match action? {
        Action::Assign(object) => Some(
            project
                .cad_assign_parameter_reference(node_id, Some(object), &|| false)
                .map(|_| "CAD 参照を設定しました"),
        ),
        Action::Refresh => Some(
            project
                .cad_refresh_reference(node_id, &|| false)
                .map(|()| "CAD 参照を更新しました"),
        ),
        Action::Detach => Some(
            project
                .cad_detach_reference(node_id)
                .map(|()| "CAD リンクを解除しました（固定値は保持）"),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nodes::cad_scene::CadMetadata;
    use nodes::model::{Graph, NodeKind, Value};

    fn find_text(output: &egui::FullOutput, label: &str) -> Option<egui::Pos2> {
        fn find(shape: &egui::Shape, label: &str) -> Option<egui::Pos2> {
            match shape {
                egui::Shape::Text(t) if t.galley.text() == label => {
                    Some(t.pos + t.galley.size() * 0.5)
                }
                egui::Shape::Vec(shapes) => shapes.iter().find_map(|s| find(s, label)),
                _ => None,
            }
        }
        output
            .shapes
            .iter()
            .find_map(|s| find(&s.shape, label))
    }

    #[test]
    fn picker_click_and_cancel_are_document_operations() {
        let mut graph = Graph::default();
        let node = graph.add(NodeKind::ParamPoint, [0., 0.]).unwrap();
        let mut project = Project::new("参照", graph);
        let metadata = CadMetadata {
            name: "穴中心".into(),
            ..Default::default()
        };
        let object = project
            .cad_insert(&Value::Point([1., 2., 3.]), metadata, &|| false)
            .unwrap();
        let before = project.clone();
        let ctx = egui::Context::default();
        let frame = |project: &mut Project, events| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(700., 600.),
                    )),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        if let Some(result) = show(ui, project, node) {
                            result.unwrap();
                        }
                    });
                },
            )
        };
        let click = |project: &mut Project, pos| {
            frame(project, vec![egui::Event::PointerMoved(pos)]);
            for pressed in [true, false] {
                frame(
                    project,
                    vec![egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    }],
                );
            }
        };
        let closed = frame(&mut project, vec![]);
        click(
            &mut project,
            find_text(&closed, "CAD オブジェクトを選択").unwrap(),
        );
        let opened = frame(&mut project, vec![]);
        click(
            &mut project,
            find_text(&opened, "選択を取り消す").unwrap(),
        );
        assert_eq!(project, before);
        let closed = frame(&mut project, vec![]);
        click(
            &mut project,
            find_text(&closed, "CAD オブジェクトを選択").unwrap(),
        );
        let opened = frame(&mut project, vec![]);
        let label = format!("#{} 穴中心 (点)", object.0);
        click(&mut project, find_text(&opened, &label).unwrap());
        assert_eq!(project.cad_scene.references()[0].object, object);
        assert_eq!(project.graph.node(node).unwrap().kind, NodeKind::ParamPoint);
        assert!(project.graph.node(node).unwrap().baked.is_some());
    }
}
