use super::*;

#[test]
fn versions_sort_by_number() {
    assert!(version_key("0.10.0") > version_key("0.9.3"));
    assert!(version_key("0.78.0") > version_key("0.78.0-beta.1"));
}

#[test]
fn shapes_keep_geometry_and_count_the_rest() {
    let curve = Curve {
        points: vec![[0.; 3], [10., 0., 0.], [10., 10., 0.]],
        closed: true,
        geometry: None,
    };
    let tree = Tree {
        branches: [(
            vec![0],
            vec![Value::Curve(Arc::new(curve)), Value::Number(1.)],
        )]
        .into(),
    };
    let shapes = Shapes::from_trees(&[tree]);
    assert_eq!((shapes.curves.len(), shapes.skipped), (1, 1));
    let step = curve_step(&shapes.curves[0], &|| false).unwrap().unwrap();
    assert_eq!(step["command"], "sketch.line3d");
    assert_eq!(step["params"]["points"].as_array().unwrap().len(), 4);
}

#[test]
fn a_failed_link_update_is_an_error() {
    let mut warnings = Vec::new();
    let reply = json!({"results": [{"failed": [], "warnings": ["w"]}]});
    collect_problems(&reply, &mut warnings).unwrap();
    assert_eq!(warnings, ["w"]);
    let reply = json!({"results": [{"result": {"failed": [{"component": "a"}]}}]});
    assert!(collect_problems(&reply, &mut warnings).is_err());
}

// The tests below drive a real SolidCraft: `cargo test solidcraft_link -- --ignored`.

fn box_shapes(height: f64) -> Shapes {
    let brep = kb::box_solid(40., 40., height, &|| false).unwrap();
    Shapes {
        meshes: vec![brep.preview().as_ref().clone()],
        breps: vec![Arc::new(brep)],
        curves: vec![Arc::new(Curve {
            points: vec![[0.; 3], [0., 0., height]],
            closed: false,
            geometry: None,
        })],
        skipped: 0,
    }
}

fn volumes(values: impl IntoIterator<Item = Value>) -> Vec<f64> {
    let mut list: Vec<f64> = values
        .into_iter()
        .map(|value| match value {
            // NaN, an open body, fails every comparison.
            Value::Brep(brep) => brep.volume().unwrap_or(f64::NAN),
            _ => panic!("expected a B-rep"),
        })
        .collect();
    list.sort_by(f64::total_cmp);
    list
}

fn close(actual: &[f64], expected: &[f64]) {
    assert_eq!(actual.len(), expected.len(), "{actual:?}");
    for (a, e) in actual.iter().zip(expected) {
        assert!((a - e).abs() < e * 1e-4, "{actual:?} != {expected:?}");
    }
}

#[test]
#[ignore = "needs SolidCraft"]
fn installed_version_has_every_command() {
    assert_eq!(
        check(&find(&|| false).unwrap()).unwrap(),
        Vec::<String>::new()
    );
}

#[test]
#[ignore = "needs SolidCraft"]
fn resending_replaces_only_the_link_and_keeps_later_features() {
    let installation = find(&|| false).unwrap();
    let scratch = Scratch::new().unwrap();
    let folder = scratch.path().join("part.solidcraft");
    let file = scratch.path().join("設計.sc");
    let target = Target::File(file.clone());
    let stop: Stop = &|| false;
    let push = |height, care| {
        send(
            &installation,
            &box_shapes(height),
            "箱",
            &folder,
            &target,
            care,
            stop,
        )
    };

    assert!(push(10., Care::Automatic).is_err(), "nothing to update yet");
    assert!(!file.exists());
    let first = push(10., Care::Ask).unwrap();
    assert_eq!(
        (first.solids, first.meshes, first.curves, first.updated),
        (1, 1, 1, false)
    );

    // The user adds a body of their own and drills the linked solid.
    let mut session = open_target(&installation, &target, &folder, false, stop).unwrap();
    let design = session.tool("inspect_design", json!({"measure": true}), stop);
    let design = design.unwrap();
    let linked = design["bodies"]
        .as_array()
        .unwrap()
        .iter()
        .find(|body| body["face_types"]["plane"] == json!(6))
        .unwrap();
    session
        .command(
            "solid.box",
            json!({"length": 3, "width": 3, "height": 3, "corner": [100, 0, 0], "name": "Mine"}),
            stop,
        )
        .unwrap();
    let cut = session
        .command(
            "solid.cylinder",
            json!({"base": [0, 0, -50], "radius": 2, "height": 200, "operation": "cut",
                "targets": [linked["name"]]}),
            stop,
        )
        .unwrap();
    assert_eq!(cut["changed_bodies"].as_array().unwrap().len(), 1, "{cut}");
    session
        .tool("save", json!({"path": utf8(&file).unwrap()}), stop)
        .unwrap();
    session.close();

    let second = push(20., Care::Automatic).unwrap();
    assert!(second.updated, "{second:?}");
    assert_eq!((second.solids, second.meshes, second.curves), (1, 1, 1));
    let back = scratch.path().join("back.step");
    receive(&installation, &target, &back, stop).unwrap();
    let tree = crate::nurbs_nodes::read_step(utf8(&back).unwrap(), stop).unwrap();
    let hole = std::f64::consts::PI * 4. * 20.;
    close(
        &volumes(tree.branches.into_values().flatten()),
        &[27., 40. * 40. * 20. - hole],
    );
}

#[test]
#[ignore = "needs SolidCraft"]
fn a_swapped_or_failed_send_leaves_the_design_and_files_alone() {
    let installation = find(&|| false).unwrap();
    let scratch = Scratch::new().unwrap();
    let folder = scratch.path().join("part.solidcraft");
    let file = scratch.path().join("part.sc");
    let target = Target::File(file.clone());
    let stop: Stop = &|| false;
    let block = |x: f64| {
        let body = kb::box_solid(10., 10., 10., stop).unwrap();
        Arc::new(kb::translate(&body, [x, 0., 0.], stop).unwrap())
    };
    let push = |bodies: Vec<Arc<BrepValue>>, care| {
        let shapes = Shapes {
            breps: bodies,
            ..Shapes::default()
        };
        send(&installation, &shapes, "箱", &folder, &target, care, stop)
    };
    push(vec![block(0.), block(40.)], Care::Ask).unwrap();
    let state = || {
        ["model.step", "link.json"]
            .map(|name| std::fs::read(folder.join(name)).unwrap())
            .into_iter()
            .chain([std::fs::read(&file).unwrap()])
            .collect::<Vec<_>>()
    };
    let before = state();
    let swapped = push(vec![block(40.), block(0.)], Care::Ask);
    assert!(matches!(swapped, Err(SendError::Doubt(_))), "{swapped:?}");
    let automatic = push(vec![block(0.)], Care::Automatic);
    assert!(matches!(automatic, Err(SendError::Doubt(_))));
    assert!(before == state());

    // Cancelled at each successive check: never a half-done file or record.
    for allowed in [1, 5, 20, 60] {
        let calls = std::cell::Cell::new(0);
        let late: Stop = &|| {
            calls.set(calls.get() + 1);
            calls.get() > allowed
        };
        let shapes = box_shapes(30.);
        let sent = send(
            &installation,
            &shapes,
            "箱",
            &folder,
            &target,
            Care::Force,
            late,
        );
        if sent.is_err() {
            assert!(before == state(), "after {allowed} checks");
        } else {
            break;
        }
    }
    let forced = push(vec![block(40.), block(0.)], Care::Force).unwrap();
    assert_eq!(forced.warnings.len(), 1, "{forced:?}");
}

#[test]
#[ignore = "needs SolidCraft"]
fn objects_of_the_user_with_similar_names_survive() {
    let installation = find(&|| false).unwrap();
    let scratch = Scratch::new().unwrap();
    let folder = scratch.path().join("part.solidcraft");
    let target = Target::File(scratch.path().join("part.sc"));
    let stop: Stop = &|| false;
    let push = || {
        send(
            &installation,
            &box_shapes(10.),
            "箱",
            &folder,
            &target,
            Care::Ask,
            stop,
        )
    };
    push().unwrap();
    push().unwrap();
    let record = Record::load(&folder, "箱").unwrap();
    let edit = |id: &str, params: Json| {
        let mut session = open_target(&installation, &target, &folder, false, stop).unwrap();
        session.command(id, params, stop).unwrap();
        let Target::File(file) = &target else {
            unreachable!()
        };
        session
            .tool("save", json!({"path": utf8(file).unwrap()}), stop)
            .unwrap();
        session.close();
    };
    edit(
        "solid.box",
        json!({"length": 3, "width": 3, "height": 3, "name": "NODES curves 箱"}),
    );
    push().unwrap();
    let back = scratch.path().join("back.step");
    receive(&installation, &target, &back, stop).unwrap();
    let tree = crate::nurbs_nodes::read_step(utf8(&back).unwrap(), stop).unwrap();
    close(
        &volumes(tree.branches.into_values().flatten()),
        &[27., 16_000.],
    );
    // A body the user put into the mesh component would be deleted with it.
    edit(
        "component.activate",
        json!({"component": record.mesh_name()}),
    );
    assert!(receive(&installation, &target, &scratch.path().join("a.sc"), stop).is_err());
}

#[test]
#[ignore = "needs SolidCraft"]
fn work_below_the_mesh_and_in_another_design_is_safe() {
    let installation = find(&|| false).unwrap();
    let scratch = Scratch::new().unwrap();
    let folder = scratch.path().join("part.solidcraft");
    let stop: Stop = &|| false;
    let [first, second] = ["a.sc", "b.sc"].map(|name| Target::File(scratch.path().join(name)));
    let push = |target: &Target, height, care| {
        send(
            &installation,
            &box_shapes(height),
            "箱",
            &folder,
            target,
            care,
            stop,
        )
    };
    push(&first, 10., Care::Ask).unwrap();
    push(&second, 20., Care::Ask).unwrap();
    // The first design still holds the older solids, about which the record says nothing.
    let back = push(&first, 30., Care::Ask);
    assert!(matches!(back, Err(SendError::Doubt(_))), "{back:?}");
    push(&first, 30., Care::Force).unwrap();
    push(&first, 40., Care::Automatic).unwrap();

    // A component of the user below the mesh component.
    let mut session = open_target(&installation, &first, &folder, false, stop).unwrap();
    let query = json!({"compact": true});
    let list = session.command("component.list", query, stop).unwrap();
    let mesh = list["components"].as_array().unwrap().iter();
    let mesh = mesh
        .clone()
        .find(|c| c["name"].as_str().unwrap().starts_with("NODES mesh"))
        .unwrap();
    let steps = json!([
        {"command": "component.create", "params": {"name": "Mine", "parent": mesh["id"]}},
    ]);
    session
        .tool("batch", json!({"commands": steps}), stop)
        .unwrap();
    let Target::File(file) = &first else {
        unreachable!()
    };
    session
        .tool("save", json!({"path": utf8(file).unwrap()}), stop)
        .unwrap();
    session.close();
    let before = std::fs::read(file).unwrap();
    let refused = push(&first, 50., Care::Force);
    assert!(matches!(refused, Err(SendError::Failed(_))), "{refused:?}");
    assert!(before == std::fs::read(file).unwrap());
}

#[test]
#[ignore = "needs SolidCraft"]
fn every_preset_makes_solids() {
    let installation = find(&|| false).unwrap();
    let stop: Stop = &|| false;
    let block = |x: f64, w: f64, d: f64, h: f64| {
        let body = kb::box_solid(w, d, h, stop).unwrap();
        Value::Brep(Arc::new(kb::translate(&body, [x, 0., 0.], stop).unwrap()))
    };
    let mut failures = Vec::new();
    for preset in presets() {
        // Two overlapping plates suit every preset that reads bodies.
        let mut bodies = vec![block(0., 40., 30., 10.), block(20., 40., 30., 10.)];
        if preset.id == "finger_joint" {
            // Two upright plates that cross.
            bodies = vec![block(0., 40., 4., 30.), block(0., 4., 40., 30.)];
        }
        bodies.truncate(preset.bodies);
        let mut inputs = vec![Tree {
            branches: [(vec![0], bodies)].into(),
        }];
        for key in ["a", "b", "c", "d"] {
            let value = preset.numbers.get(key).map_or(1., |(_, value)| *value);
            inputs.push(Tree::single(Value::Number(value)));
        }
        let made = command_node::run_with(
            &|_| Ok(installation.clone()),
            &preset.script,
            preset.bodies > 0,
            &inputs,
            stop,
        );
        match made {
            Ok(tree) if tree.item_count() > 0 => {
                let mut bodies = tree.branches.values().flatten();
                let solid = bodies.all(|value| match value {
                    Value::Brep(body) => body.native_is_closed(),
                    _ => false,
                });
                let list = volumes(tree.branches.values().flatten().cloned());
                println!("{}: {list:?}", preset.id);
                // The display mesh of these two has gaps, so NODES gives no volume for them.
                let gaps = ["thread_m10", "variable_fillet"].contains(&preset.id.as_str());
                if !solid || list.iter().any(|v| *v <= 0. || (v.is_nan() && !gaps)) {
                    failures.push(format!("{}: solid {solid}, {list:?}", preset.id));
                }
            }
            Ok(_) => failures.push(format!("{}: nothing", preset.id)),
            Err(error) => failures.push(format!("{}: {error}", preset.id)),
        }
    }
    assert!(presets().len() >= 25);
    assert!(failures.is_empty(), "{failures:#?}");
}

#[test]
#[ignore = "needs SolidCraft"]
fn command_node_runs_per_branch() {
    let installation = find(&|| false).unwrap();
    let boxes = Tree {
        branches: [10., 20.]
            .into_iter()
            .enumerate()
            .map(|(i, h)| {
                (
                    vec![i as u32],
                    vec![Value::Brep(box_shapes(h).breps[0].clone())],
                )
            })
            .collect(),
    };
    let numbers = Tree::single(Value::Number(2.));
    let made = command_node::run_with(
        &|_| Ok(installation.clone()),
        DEFAULT_COMMANDS,
        true,
        &[boxes, numbers.clone()],
        &|| false,
    )
    .unwrap();
    let made: Vec<_> = made.branches.into_values().map(|b| volumes(b)[0]).collect();
    assert!(made[0] < 16_000. && made[0] > 15_000., "{made:?}");
    assert!(made[1] < 32_000. && made[1] > 31_000., "{made:?}");

    let made = command_node::run_with(
        &|_| Ok(installation.clone()),
        "solid.box {\"length\": \"$a * 2\", \"width\": 5, \"height\": 5}",
        false,
        &[Tree::default(), numbers.clone()],
        &|| false,
    )
    .unwrap();
    close(&volumes(made.branches.into_values().flatten()), &[100.]);

    let error = command_node::run_with(
        &|_| Ok(installation.clone()),
        "solid.box {}\nsolid.fillet {\"edges\": $edges4}",
        false,
        &[Tree::default(), numbers],
        &|| false,
    )
    .unwrap_err();
    assert!(error.contains("行目"), "{error}");

    // A list of numbers makes one result per number; an empty wired branch stays empty.
    let list = Tree {
        branches: [
            (vec![0], vec![Value::Number(2.), Value::Number(3.)]),
            (vec![1], vec![Value::Number(4.)]),
        ]
        .into(),
    };
    let made = command_node::run_with(
        &|_| Ok(installation.clone()),
        "solid.box {\"length\": $a, \"width\": 1, \"height\": 1}",
        false,
        &[Tree::default(), list],
        &|| false,
    )
    .unwrap();
    let sizes: Vec<_> = made.branches.into_values().map(volumes).collect();
    close(&sizes[0], &[2., 3.]);
    close(&sizes[1], &[4.]);
}
