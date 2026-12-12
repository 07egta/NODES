//! Independent CAD object selection, read-only details and safe deletion.
//! Deletion uses the existing Project CAD API; no geometry or history implementation.
use eframe::egui;
use nodes::cad_scene::ObjectId;
use nodes::model::Value;
use nodes::persistence::Project;
use std::collections::BTreeSet;

#[derive(Clone, Debug, PartialEq, Eq)]
struct Properties {
    rows: Vec<(&'static str, String)>,
    missing: usize,
}

/// All values are observed from the current scene. No approximate bounding box
/// or derived lengths are presented as exact dimensions.
fn inspect(project: &Project, selection: &BTreeSet<ObjectId>) -> Properties {
    let mut missing = 0;
    let mut records = Vec::new();
    for id in selection {
        let Some(object) = project.cad_scene.get(*id) else {
            missing += 1;
            continue;
        };
        let metadata = object.metadata();
        let kind = match object.local_value(&|| false) {
            Ok(value) => value.kind().label().to_owned(),
            Err(_) => "取得不可".to_owned(),
        };
        let effective = project.cad_scene.cad_effective_presentation(*id);
        let state = effective
            .map(|p| {
                format!(
                    "{} / {}",
                    if p.visible { "表示" } else { "非表示" },
                    if p.locked { "ロック" } else { "編集可" }
                )
            })
            .unwrap_or_else(|| "取得不可".to_owned());
        let dimensions = match object.world_value(&|| false) {
            Ok(Value::Point(point)) => {
                format!("位置 X={} Y={} Z={} mm", point[0], point[1], point[2])
            }
            Ok(_) => "未取得（既存の寸法計測値なし）".to_owned(),
            Err(_) => "取得不可".to_owned(),
        };
        records.push([
            kind,
            if metadata.name.is_empty() {
                "(無題)".into()
            } else {
                metadata.name.clone()
            },
            metadata.layer.clone(),
            dimensions,
            state,
        ]);
    }
    let keys = ["種類", "名前", "レイヤー", "寸法・位置", "表示・ロック"];
    let rows = keys
        .into_iter()
        .enumerate()
        .map(|(i, key)| {
            let value = if records.is_empty() {
                "取得不可".to_owned()
            } else if records.iter().all(|row| row[i] == records[0][i]) {
                records[0][i].clone()
            } else {
                "複数の値".to_owned()
            };
            (key, value)
        })
        .collect();
    Properties { rows, missing }
}

/// Remove the current independent-object selection as a single document edit.
/// Existing cad_remove provides lock/reference validation and immutable snapshots.
/// Do not mutate selection until every deletion succeeds.
fn delete_selected(
    project: &mut Project,
    selection: &mut BTreeSet<ObjectId>,
) -> Result<usize, String> {
    if selection.is_empty() {
        return Ok(0);
    }
    let mut candidate = project.clone();
    for &id in selection.iter() {
        candidate.cad_remove(id)?;
    }
    let removed = selection.len();
    *project = candidate;
    selection.clear();
    Ok(removed)
}

/// Expose the actual GUI button response for pointer-driven regressions.
fn delete_button(
    ui: &mut egui::Ui,
    project: &mut Project,
    selection: &mut BTreeSet<ObjectId>,
) -> (egui::Response, Option<String>) {
    let response = ui.add_enabled(
        !selection.is_empty(),
        egui::Button::new("選択オブジェクトを削除"),
    );
    let error = if response.clicked() {
        delete_selected(project, selection).err()
    } else {
        None
    };
    (response, error)
}

pub(super) fn show(ui: &mut egui::Ui, project: &mut Project, selection: &mut BTreeSet<ObjectId>) {
    ui.heading("CAD オブジェクト情報・削除");
    let mut delete_error = None;
    ui.horizontal(|ui| {
        if ui.button("選択解除").clicked() {
            selection.clear();
        }
        let (_, error) = delete_button(ui, project, selection);
        delete_error = error;
        ui.label(format!("選択: {} 件", selection.len()));
    });
    if let Some(error) = delete_error {
        ui.label(format!("削除できません: {error}"));
    }
    // Inspect after mutation, so an all-object delete shows the empty state now.
    let known: BTreeSet<_> = project.cad_scene.objects().iter().map(|o| o.id()).collect();
    if known.is_empty() {
        ui.label("独立CADオブジェクトがありません。");
        selection.clear();
        return;
    }
    // The existing object list is the selection source until viewport picking
    // for independent CAD geometry is integrated.
    egui::ScrollArea::vertical()
        .max_height(140.0)
        .show(ui, |ui| {
            for object in project.cad_scene.objects() {
                let id = object.id();
                let mut selected = selection.contains(&id);
                let name = if object.metadata().name.is_empty() {
                    "(無題)"
                } else {
                    &object.metadata().name
                };
                if ui
                    .checkbox(&mut selected, format!("#{} {name}", id.0))
                    .changed()
                {
                    if selected {
                        selection.insert(id);
                    } else {
                        selection.remove(&id);
                    }
                }
            }
        });
    if selection.is_empty() {
        ui.label("オブジェクトを選択すると情報を表示します。");
        return;
    }
    let details = inspect(project, selection);
    if details.missing > 0 {
        ui.label(format!("削除済み・参照不可: {} 件", details.missing));
    }
    egui::Grid::new("cad_selected_properties")
        .striped(true)
        .show(ui, |ui| {
            for (name, value) in details.rows {
                ui.label(name);
                ui.label(value);
                ui.end_row();
            }
        });
    ui.small("寸法は既存の取得可能な値のみ表示します。形状の測定値を推測しません。");
}

#[cfg(test)]
mod tests {
    use super::*;
    use nodes::cad_scene::CadMetadata;
    use nodes::model::Graph;

    fn fixture() -> (Project, ObjectId, ObjectId) {
        let mut project = Project::new("selection properties", Graph::default());
        let a = project
            .cad_insert(
                &Value::Point([1.0, 2.0, 3.0]),
                CadMetadata {
                    name: "球の中心".into(),
                    layer: "設計/部品".into(),
                    ..Default::default()
                },
                &|| false,
            )
            .unwrap();
        let b = project
            .cad_insert(
                &Value::Point([4.0, 5.0, 6.0]),
                CadMetadata {
                    name: "別の点".into(),
                    layer: "設計/別".into(),
                    ..Default::default()
                },
                &|| false,
            )
            .unwrap();
        (project, a, b)
    }

    #[test]
    fn single_object_uses_stored_name_layer_and_point_coordinates() {
        let (project, a, _) = fixture();
        let before = project.clone();
        let view = inspect(&project, &BTreeSet::from([a]));
        assert_eq!(view.missing, 0);
        assert_eq!(view.rows[0], ("種類", "点".into()));
        assert_eq!(view.rows[1], ("名前", "球の中心".into()));
        assert_eq!(view.rows[2], ("レイヤー", "設計/部品".into()));
        assert!(view.rows[3].1.contains("X=1"));
        assert_eq!(project, before);
    }

    #[test]
    fn mixed_selection_never_picks_an_arbitrary_metadata_value() {
        let (project, a, b) = fixture();
        let view = inspect(&project, &BTreeSet::from([a, b]));
        assert_eq!(view.rows[0].1, "点");
        for index in [1, 2, 3] {
            assert_eq!(view.rows[index].1, "複数の値");
        }
    }

    #[test]
    fn missing_and_empty_selection_are_explicit_and_non_mutating() {
        let (project, a, _) = fixture();
        let missing = ObjectId(u64::MAX);
        let view = inspect(&project, &BTreeSet::from([a, missing]));
        assert_eq!(view.missing, 1);
        assert_eq!(view.rows[1].1, "球の中心");
        assert_eq!(inspect(&project, &BTreeSet::new()).rows[0].1, "取得不可");
    }

    #[test]
    fn widget_shows_empty_and_multi_selection_without_editing_project() {
        let (mut project, a, b) = fixture();
        let original = project.clone();
        let ctx = egui::Context::default();
        let mut selection = BTreeSet::from([a, b]);
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                show(ui, &mut project, &mut selection);
            });
        });
        assert_eq!(selection, BTreeSet::from([a, b]));
        assert_eq!(project, original);
    }
    #[test]
    fn delete_one_object_updates_selection_and_read_only_properties() {
        let (mut project, a, b) = fixture();
        let other = project.cad_scene.get(b).unwrap().clone();
        let mut selection = BTreeSet::from([a]);
        assert_eq!(delete_selected(&mut project, &mut selection).unwrap(), 1);
        assert!(selection.is_empty());
        assert!(project.cad_scene.get(a).is_none());
        assert_eq!(project.cad_scene.get(b), Some(&other));
        assert_eq!(project.cad_scene.objects().len(), 1);
        assert_eq!(inspect(&project, &selection).rows[0].1, "取得不可");
        assert_eq!(project.graph, Graph::default());
    }

    #[test]
    fn delete_multiple_objects_and_empty_selection_are_deterministic() {
        let (mut project, a, b) = fixture();
        let c = project
            .cad_insert(
                &Value::Point([7.0, 8.0, 9.0]),
                CadMetadata::default(),
                &|| false,
            )
            .unwrap();
        let survivor = project.cad_scene.get(c).unwrap().clone();
        let mut selection = BTreeSet::from([b, a]);
        assert_eq!(delete_selected(&mut project, &mut selection).unwrap(), 2);
        assert!(selection.is_empty());
        assert_eq!(project.cad_scene.objects(), &[survivor]);
        let after = project.clone();
        assert_eq!(delete_selected(&mut project, &mut selection).unwrap(), 0);
        assert_eq!(project, after);
        assert!(selection.is_empty());
    }

    #[test]
    fn deletion_is_atomic_for_stale_and_referenced_ids() {
        let (mut project, a, b) = fixture();
        let mut selection = BTreeSet::from([a, ObjectId(u64::MAX)]);
        let original = project.clone();
        assert!(delete_selected(&mut project, &mut selection).is_err());
        assert_eq!(project, original);
        assert_eq!(selection, BTreeSet::from([a, ObjectId(u64::MAX)]));

        let reference = project.cad_reference(b, [20.0, 0.0], &|| false).unwrap();
        selection = BTreeSet::from([a, b]);
        let original = project.clone();
        assert!(delete_selected(&mut project, &mut selection).is_err());
        assert_eq!(project, original);
        assert_eq!(selection, BTreeSet::from([a, b]));
        project.cad_detach_reference(reference).unwrap();
        assert_eq!(delete_selected(&mut project, &mut selection).unwrap(), 2);
        assert!(project.cad_scene.objects().is_empty());
    }

    #[test]
    fn deleting_selected_properties_repaints_empty_state() {
        let (mut project, a, b) = fixture();
        let ctx = egui::Context::default();
        let mut selection = BTreeSet::from([a, b]);
        let snapshot = project.clone();
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                show(ui, &mut project, &mut selection);
            });
        });
        assert_eq!(project, snapshot);
        assert_eq!(delete_selected(&mut project, &mut selection).unwrap(), 2);
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                show(ui, &mut project, &mut selection);
            });
        });
        assert!(selection.is_empty());
        assert!(project.cad_scene.objects().is_empty());
    }

    #[test]
    fn inherited_lock_refuses_the_entire_selection_without_partial_delete() {
        use nodes::cad_scene::CadLayerStyle;

        let (mut project, a, b) = fixture();
        project
            .cad_set_layer_style(
                "設計/別",
                CadLayerStyle {
                    locked: true,
                    ..Default::default()
                },
            )
            .unwrap();
        let original = project.clone();
        let mut selection = BTreeSet::from([a, b]);
        assert!(delete_selected(&mut project, &mut selection).is_err());
        assert_eq!(project, original);
        assert_eq!(selection, BTreeSet::from([a, b]));
        project.cad_clear_layer_style("設計/別").unwrap();
        assert_eq!(delete_selected(&mut project, &mut selection).unwrap(), 2);
        assert!(selection.is_empty());
    }

    #[test]
    fn gui_delete_button_pointer_click_commits_and_clears_properties_selection() {
        let (mut project, a, b) = fixture();
        let survivor = project.cad_scene.get(b).unwrap().clone();
        let ctx = egui::Context::default();
        let mut selection = BTreeSet::from([a]);
        let mut frame = |events: Vec<egui::Event>| {
            let mut center = egui::Pos2::ZERO;
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(600.0, 400.0),
                    )),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let (response, _) = delete_button(ui, &mut project, &mut selection);
                        center = response.rect.center();
                    });
                },
            );
            center
        };
        let center = frame(Vec::new());
        let event = |pressed| egui::Event::PointerButton {
            pos: center,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        frame(vec![egui::Event::PointerMoved(center), event(true)]);
        frame(vec![event(false)]);
        assert!(selection.is_empty());
        assert_eq!(project.cad_scene.objects(), &[survivor]);
        assert_eq!(inspect(&project, &selection).rows[0].1, "取得不可");
    }

    /// Drive the real deletion button, existing frame edit tracker, and the
    /// application's Undo/Redo handlers. A nonempty source graph makes an
    /// accidental node or wire deletion observable in every snapshot.
    fn history_deletion_case(multiple: bool) {
        use crate::app::{EditTracker, NodesApp};
        use nodes::cad_scene::SourceSlot;
        use nodes::engine::Evaluator;
        use nodes::model::{Mesh, NodeKind, Tree};
        use std::sync::Arc;

        let (mut project, a, b) = fixture();
        let source = project.graph.add(NodeKind::Reroute, [0., 0.]).unwrap();
        let sink = project.graph.add(NodeKind::Reroute, [100., 0.]).unwrap();
        let expected = Value::Mesh(Arc::new(Mesh {
            vertices: vec![[0., 0., 0.], [2., 0., 0.], [0., 3., 0.]],
            triangles: vec![[0, 1, 2]],
        }));
        project
            .graph
            .bake_node(source, &Tree::single(expected.clone()))
            .unwrap();
        project.graph.connect(source, sink, "value").unwrap();
        let baked = project
            .cad_bake(
                SourceSlot {
                    node: source,
                    path: vec![0],
                    index: 0,
                },
                CadMetadata::default(),
                &|| false,
            )
            .unwrap();
        let before = project.clone();
        assert!(before.cad_scene.get(baked).unwrap().source().is_some());
        let check_graph = |project: &Project| {
            assert_eq!(project.graph, before.graph);
            assert_eq!(project.controls, before.controls);
            let evaluation = Evaluator::default().evaluate(&project.graph, &|| false);
            assert_eq!(
                evaluation.outputs[&source],
                Ok(Tree::single(expected.clone()))
            );
            assert_eq!(
                evaluation.outputs[&sink],
                Ok(Tree::single(expected.clone()))
            );
        };
        check_graph(&project);
        let survivor = project.cad_scene.get(b).unwrap().clone();
        let mut targets = BTreeSet::from([baked]);
        if multiple {
            targets.insert(a);
        }

        let ctx = egui::Context::default();
        let cc = eframe::CreationContext::_new_kittest(ctx.clone());
        let mut app = NodesApp::new(
            &cc,
            None,
            Some(std::env::temp_dir().join("nodes-cad-delete-history-test.png")),
        );
        app.project = project;
        app.edits = EditTracker::new(&app.project);
        app.cad_object_selection = targets.clone();
        app.canvas.select_only(source);

        let frame = |app: &mut NodesApp, events: Vec<egui::Event>, down: bool| {
            app.edits.begin(&app.project, down);
            let mut center = egui::Pos2::ZERO;
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(600.0, 400.0),
                    )),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let (response, error) =
                            delete_button(ui, &mut app.project, &mut app.cad_object_selection);
                        assert!(error.is_none());
                        center = response.rect.center();
                    });
                },
            );
            let (_, recalculate) = app
                .edits
                .finish(&app.project, down, false, &mut app.history);
            assert!(
                !recalculate,
                "CAD-only deletion must not change graph calculation"
            );
            center
        };
        let center = frame(&mut app, Vec::new(), false);
        let event = |pressed| egui::Event::PointerButton {
            pos: center,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        frame(
            &mut app,
            vec![egui::Event::PointerMoved(center), event(true)],
            true,
        );
        assert!(!app.history.can_undo());
        frame(&mut app, vec![event(false)], false);
        assert!(app.history.can_undo());
        assert!(app.cad_object_selection.is_empty());
        check_graph(&app.project);
        assert!(app.canvas.selected.contains(&source));
        assert_eq!(app.project.cad_scene.get(b), Some(&survivor));
        for id in &targets {
            assert!(app.project.cad_scene.get(*id).is_none());
        }
        assert_eq!(
            app.project.cad_scene.objects().len(),
            before.cad_scene.objects().len() - targets.len()
        );
        let deleted = app.project.clone();

        let _ = ctx.run(egui::RawInput::default(), |ctx| app.undo(ctx));
        assert!(app.suppress_history);
        assert_eq!(app.project, before);
        check_graph(&app.project);
        assert!(app.cad_object_selection.is_empty());
        assert!(
            !app.history.can_undo(),
            "one click must create just one checkpoint"
        );
        assert!(app.history.can_redo());
        assert_eq!(
            app.edits
                .finish(&app.project, false, app.suppress_history, &mut app.history),
            (false, false)
        );
        app.suppress_history = false;

        // Empty deletion is a no-op and cannot invalidate the pending Redo.
        assert_eq!(
            delete_selected(&mut app.project, &mut app.cad_object_selection).unwrap(),
            0
        );
        assert_eq!(
            app.edits
                .finish(&app.project, false, false, &mut app.history),
            (false, false)
        );
        assert!(app.history.can_redo());
        // A rejected stale-ID batch must also leave the redo entry intact.
        app.cad_object_selection = BTreeSet::from([baked, ObjectId(u64::MAX)]);
        let stale_selection = app.cad_object_selection.clone();
        app.edits.begin(&app.project, false);
        assert!(delete_selected(&mut app.project, &mut app.cad_object_selection).is_err());
        assert_eq!(
            app.edits
                .finish(&app.project, false, false, &mut app.history),
            (false, false)
        );
        assert_eq!(app.project, before);
        assert_eq!(app.cad_object_selection, stale_selection);
        assert!(app.history.can_redo());
        assert!(!app.history.can_undo());
        check_graph(&app.project);

        // Select restored objects plus a surviving object before Redo.
        app.cad_object_selection = targets;
        app.cad_object_selection.insert(b);
        app.edits.begin(&app.project, false);
        let _ = ctx.run(egui::RawInput::default(), |ctx| app.redo(ctx));
        assert!(app.suppress_history);
        assert_eq!(app.project, deleted);
        check_graph(&app.project);
        assert_eq!(app.cad_object_selection, BTreeSet::from([b]));
        assert_eq!(inspect(&app.project, &app.cad_object_selection).missing, 0);
        assert_eq!(
            inspect(&app.project, &app.cad_object_selection).rows[1].1,
            "別の点"
        );
        assert!(!app.history.can_redo());
        assert!(app.history.can_undo());
        assert_eq!(
            app.edits
                .finish(&app.project, false, app.suppress_history, &mut app.history),
            (false, false)
        );
        app.suppress_history = false;
        app.edits.begin(&app.project, false);
        let _ = ctx.run(egui::RawInput::default(), |ctx| app.undo(ctx));
        assert!(app.suppress_history);
        assert_eq!(app.project, before);
        assert_eq!(app.cad_object_selection, BTreeSet::from([b]));
        assert!(!app.history.can_undo());
        assert!(app.history.can_redo());
        check_graph(&app.project);
    }

    #[test]
    fn single_baked_deletion_undo_redo_preserves_source_graph() {
        history_deletion_case(false);
    }

    #[test]
    fn multiple_deletion_undo_redo_prunes_only_deleted_selection() {
        history_deletion_case(true);
    }
}
