use nodes::collaboration::{Decision, Resolutions, Side, prepare};
use nodes::model::{Graph, NodeKind};
use nodes::persistence::{self, History, Project};
use serde_json::json;

fn fixture() -> Result<Project, String> {
    let mut graph = Graph::default();
    for (kind, position) in [
        (NodeKind::Number, [10., 20.]),
        (NodeKind::Number, [30., 40.]),
        (NodeKind::Add, [50., 60.]),
        (NodeKind::Add, [70., 80.]),
    ] {
        graph.add(kind, position)?;
    }
    graph.node_mut(0).unwrap().params.insert("value".into(), 1.);
    graph.node_mut(1).unwrap().params.insert("value".into(), 2.);
    Ok(Project::new("base", graph))
}

fn change_value(project: &mut Project, id: u64, value: f64) {
    project
        .graph
        .node_mut(id)
        .unwrap()
        .params
        .insert("value".into(), value);
}

#[test]
fn independent_fields_and_nodes_combine_without_history_mutation() -> Result<(), String> {
    let base = fixture()?;
    let mut ours = base.clone();
    let mut theirs = base.clone();
    change_value(&mut ours, 0, 17.);
    theirs.graph.node_mut(0).unwrap().name = "renamed".into();
    change_value(&mut theirs, 1, 23.);
    let plan = prepare(&base, &ours, &theirs, None, &|| false)?;
    assert!(plan.review.applicable);
    assert!(plan.review.conflicts.is_empty());
    assert_eq!(plan.review.changes.len(), 3);
    assert!(!plan.review.evaluation_performed);
    let mut expected = ours.clone();
    expected.graph.node_mut(0).unwrap().name = "renamed".into();
    change_value(&mut expected, 1, 23.);
    let mut current = ours.clone();
    let mut history = History::default();
    assert!(!history.can_undo());
    history.checkpoint(&current);
    plan.apply_to(&mut current)?;
    assert_eq!(current, expected);
    assert!(history.undo(&mut current));
    assert_eq!(current, ours);
    assert!(history.redo(&mut current));
    assert_eq!(current, expected);
    let encoded = persistence::encode_normal_copy(&current)?;
    assert_eq!(persistence::decode_project(&encoded)?, expected);
    Ok(())
}

#[test]
fn equal_edits_and_equal_wires_coalesce() -> Result<(), String> {
    let base = fixture()?;
    let mut ours = base.clone();
    change_value(&mut ours, 0, 7.);
    ours.graph.connect(0, 2, "a")?;
    let plan = prepare(&base, &ours, &ours, None, &|| false)?;
    assert!(plan.review.conflicts.is_empty());
    assert_eq!(plan.candidate(), Some(&ours));
    Ok(())
}

#[test]
fn divergent_parameter_requires_revision_bound_choice() -> Result<(), String> {
    let base = fixture()?;
    let mut ours = base.clone();
    let mut theirs = base.clone();
    change_value(&mut ours, 0, 5.);
    change_value(&mut theirs, 0, 8.);
    change_value(&mut theirs, 1, 21.);
    let plan = prepare(&base, &ours, &theirs, None, &|| false)?;
    assert!(!plan.review.applicable);
    assert!(plan.candidate().is_none());
    assert_eq!(plan.review.conflicts.len(), 1);
    assert_eq!(plan.review.conflicts[0].path, "/graph/nodes/0/params/value");
    assert_eq!(plan.review.changes[0].before, Some(json!(1.)));
    let resolution = Resolutions {
        revisions: plan.review.revisions,
        decisions: vec![Decision {
            path: "/graph/nodes/0/params/value".into(),
            take: Side::Theirs,
        }],
    };
    let resolved = prepare(&base, &ours, &theirs, Some(&resolution), &|| false)?;
    assert!(resolved.review.applicable);
    assert_eq!(resolved.review.conflicts[0].resolved, Some(Side::Theirs));
    assert_eq!(resolved.candidate(), Some(&theirs));
    change_value(&mut theirs, 1, 22.);
    assert!(prepare(&base, &ours, &theirs, Some(&resolution), &|| false).is_err());
    Ok(())
}

#[test]
fn delete_vs_update_blocks_and_preserves_both_originals() -> Result<(), String> {
    let base = fixture()?;
    let mut ours = base.clone();
    let mut theirs = base.clone();
    ours.graph.remove(0);
    change_value(&mut theirs, 0, 9.);
    let plan = prepare(&base, &ours, &theirs, None, &|| false)?;
    assert_eq!(plan.review.conflicts[0].reason, "delete_vs_update");
    assert_eq!(plan.review.conflicts[0].path, "/graph/nodes/0");
    let mut current = ours.clone();
    assert!(plan.apply_to(&mut current).is_err());
    assert_eq!(current, ours);
    assert_eq!(theirs.graph.node(0).unwrap().params["value"], 9.);
    Ok(())
}

#[test]
fn distinct_wires_to_one_input_conflict_but_different_ports_merge() -> Result<(), String> {
    let base = fixture()?;
    let mut ours = base.clone();
    let mut theirs = base.clone();
    ours.graph.connect(0, 2, "a")?;
    theirs.graph.connect(1, 2, "a")?;
    let plan = prepare(&base, &ours, &theirs, None, &|| false)?;
    assert_eq!(plan.review.conflicts[0].path, "/graph/nodes/2/inputs/a");
    assert!(plan.candidate().is_none());
    theirs.graph.disconnect(2, "a");
    theirs.graph.connect(1, 2, "b")?;
    let plan = prepare(&base, &ours, &theirs, None, &|| false)?;
    let candidate = plan.candidate().ok_or("expected candidate")?;
    assert_eq!(candidate.graph.node(2).unwrap().inputs["a"], 0);
    assert_eq!(candidate.graph.node(2).unwrap().inputs["b"], 1);
    Ok(())
}

#[test]
fn combined_cycle_and_dangling_reference_are_not_applicable() -> Result<(), String> {
    let base = fixture()?;
    let mut ours = base.clone();
    let mut theirs = base.clone();
    ours.graph.connect(2, 3, "a")?;
    theirs.graph.connect(3, 2, "a")?;
    let plan = prepare(&base, &ours, &theirs, None, &|| false)?;
    assert!(plan.review.validation_error.is_some());
    assert!(plan.candidate().is_none());
    ours = base.clone();
    theirs = base.clone();
    ours.graph.remove(0);
    theirs.graph.connect(0, 2, "a")?;
    let plan = prepare(&base, &ours, &theirs, None, &|| false)?;
    assert!(plan.review.validation_error.is_some());
    assert!(!plan.review.applicable);
    Ok(())
}

#[test]
fn concurrent_id_collision_cannot_retarget_wires_even_with_choice() -> Result<(), String> {
    let base = fixture()?;
    let mut ours = base.clone();
    let mut theirs = base.clone();
    let id = ours.graph.add(NodeKind::Number, [0., 0.])?;
    assert_eq!(theirs.graph.add(NodeKind::Number, [0., 0.])?, id);
    theirs.graph.connect(id, 2, "a")?;
    let plan = prepare(&base, &ours, &theirs, None, &|| false)?;
    assert!(plan.candidate().is_none());
    let conflict = &plan.review.conflicts[0];
    assert_eq!(conflict.reason, "id_collision");
    assert!(conflict.requires_source_edit);
    let resolution = Resolutions {
        revisions: plan.review.revisions.clone(),
        decisions: vec![Decision {
            path: conflict.path.clone(),
            take: Side::Ours,
        }],
    };
    assert!(prepare(&base, &ours, &theirs, Some(&resolution), &|| false).is_err());
    Ok(())
}

#[test]
fn distinct_new_ids_preserve_both_orders_and_high_water() -> Result<(), String> {
    let base = fixture()?;
    let mut ours = base.clone();
    let mut theirs = base.clone();
    let a = ours.graph.add(NodeKind::Number, [0., 0.])?;
    theirs.graph.next_id = 20;
    let b = theirs.graph.add(NodeKind::Number, [1., 1.])?;
    let plan = prepare(&base, &ours, &theirs, None, &|| false)?;
    let candidate = plan.candidate().ok_or("expected candidate")?;
    let ids: Vec<_> = candidate.graph.nodes.iter().map(|n| n.id).collect();
    assert_eq!(ids, [0, 1, 2, 3, a, b]);
    assert_eq!(candidate.graph.next_id, 21);
    Ok(())
}

#[test]
fn conflicting_node_orders_are_not_silently_reordered() -> Result<(), String> {
    let base = fixture()?;
    let mut ours = base.clone();
    let mut theirs = base.clone();
    ours.graph.nodes.swap(0, 1);
    theirs.graph.nodes.swap(1, 2);
    let plan = prepare(&base, &ours, &theirs, None, &|| false)?;
    assert_eq!(plan.review.conflicts[0].path, "/graph/nodes/@order");
    assert!(plan.candidate().is_none());
    Ok(())
}

#[test]
fn signed_zero_is_a_real_change_and_stale_application_is_rejected() -> Result<(), String> {
    let mut base = fixture()?;
    change_value(&mut base, 0, 0.);
    let mut theirs = base.clone();
    change_value(&mut theirs, 0, -0.);
    let plan = prepare(&base, &base, &theirs, None, &|| false)?;
    let candidate = plan.candidate().ok_or("expected candidate")?;
    assert_eq!(
        candidate.graph.node(0).unwrap().params["value"].to_bits(),
        (-0.0_f64).to_bits()
    );
    let mut stale = base.clone();
    stale.name = "after review".into();
    let expected = stale.clone();
    assert!(plan.apply_to(&mut stale).is_err());
    assert_eq!(stale, expected);
    assert!(prepare(&base, &base, &theirs, None, &|| true).is_err());
    Ok(())
}

#[test]
fn invalid_choice_and_unknown_nodes_are_rejected() -> Result<(), String> {
    let base = fixture()?;
    let plan = prepare(&base, &base, &base, None, &|| false)?;
    let resolutions = Resolutions {
        revisions: plan.review.revisions,
        decisions: vec![Decision {
            path: "/graph/nodes/999".into(),
            take: Side::Ours,
        }],
    };
    assert!(prepare(&base, &base, &base, Some(&resolutions), &|| false).is_err());
    let mut value = serde_json::to_value(&base).unwrap();
    value["graph"]["nodes"][0]["kind"] = json!("future_unsupported_node");
    assert!(persistence::decode_project(&serde_json::to_vec(&value).unwrap()).is_err());
    Ok(())
}
