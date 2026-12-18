#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]
// Every `unsafe` block must state its invariant in a `// SAFETY:` comment (#1391).
#![deny(clippy::undocumented_unsafe_blocks)]
mod app;
mod cad_multi_properties;
mod cage_edit;
mod canvas;
#[cfg(test)]
mod canvas_interaction_bench;
mod canvas_menu_placement;
mod canvas_touch;
mod command_palette;
mod control_focus;
mod control_panel;
mod data_view;
mod diagnostics_ui;
#[cfg(test)]
mod dpi_audit_tests;
mod file_picker;
mod gcode_ui;
mod getting_started;
mod help;
mod lock_visual;
mod math_mapper_ui;
mod melt;
mod native_port_inspector;
mod node_icons;
mod node_icons_pm;
mod node_search_view;
mod node_shelf;
mod operation_manual;
mod output_port_metadata;
mod panel_layout;
mod port_inspector;
mod recent_projects_ui;
mod script_ui;
mod shortcut_help;
mod sketch_ui;
mod startup;
mod stl_export_ui;
mod text_ui;
mod theme;
mod tutorial;
mod typed_port_editor;
mod ui_polish;
mod ui_profile;
#[cfg(test)]
#[path = "ui_resource_fixture_tests.rs"]
mod ui_resource_fixture_tests;
mod viewport;

use nodes::{engine::Evaluator, model::NodeKind, persistence, templates};
use std::path::{Path, PathBuf};

fn main() -> eframe::Result<()> {
    let process_entry = std::time::Instant::now();
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let command = args.first().and_then(|arg| arg.to_str());
    if command == Some("--version") {
        use std::io::Write;

        if args.len() != 1 {
            eprintln!("Usage: NODES --version");
            std::process::exit(2);
        }
        let report = serde_json::json!({
            "app_version": env!("CARGO_PKG_VERSION"),
            "release_channel": null,
        });
        if writeln!(std::io::stdout().lock(), "{report}").is_err() {
            std::process::exit(1);
        }
        return Ok(());
    }
    if command == Some("--node-catalog") {
        match serde_json::to_string_pretty(&nodes::graph_api::catalog()) {
            Ok(json) => println!("{json}"),
            Err(e) => {
                eprintln!("{e}");
                std::process::exit(1);
            }
        }
        return Ok(());
    }
    if command == Some("--build-graph") {
        let result = match (args.get(1), args.get(2), args.len()) {
            (Some(input), Some(output), 3) => {
                nodes::graph_api::build_file(Path::new(input), Path::new(output))
            }
            _ => Err("Usage: --build-graph request.json output.morph".into()),
        };
        if let Err(e) = result {
            eprintln!("{e}");
            std::process::exit(1);
        }
        return Ok(());
    }
    if matches!(command, Some("--inspect-ghx" | "--convert-ghx")) {
        let result = match (args.get(1), args.get(2), args.len()) {
            (Some(input), Some(output), 3) if command == Some("--inspect-ghx") => {
                nodes::ghx::inspect_file(Path::new(input), Path::new(output))
            }
            (Some(input), Some(output), 3) => {
                nodes::ghx::convert_file(Path::new(input), Path::new(output))
            }
            _ => Err(
                "Usage: --inspect-ghx input.ghx report.json | --convert-ghx input.ghx output.morph"
                    .into(),
            ),
        };
        if let Err(e) = result {
            eprintln!("{e}");
            std::process::exit(1);
        }
        return Ok(());
    }
    if command == Some("--export-demos") {
        let path = args
            .get(1)
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("examples"));
        if let Err(e) = export_demos(&path) {
            eprintln!("{e}");
            std::process::exit(1);
        }
        return Ok(());
    }
    if command == Some("--validate") {
        let result = args
            .get(1)
            .ok_or_else(|| "ファイルを指定してください".to_string())
            .and_then(|p| persistence::load(Path::new(p)))
            .and_then(|p| {
                let e = Evaluator::default().evaluate(&p.graph, &|| false);
                let failures: Vec<_> = e
                    .outputs
                    .iter()
                    .filter_map(|(id, r)| r.as_ref().err().map(|m| format!("{id}: {m}")))
                    .collect();
                if failures.is_empty() {
                    println!(
                        "OK: {} · {} nodes · {:.3} ms",
                        p.name,
                        p.graph.nodes.len(),
                        e.elapsed_ms
                    );
                    Ok(())
                } else {
                    Err(failures.join("\n"))
                }
            });
        if let Err(e) = result {
            eprintln!("{e}");
            std::process::exit(1);
        }
        return Ok(());
    }
    if command == Some("--edit-ports") {
        if args.len() != 2 {
            startup::fail("Usage: NODES --edit-ports PROJECT.morph");
        }
        return typed_port_editor::launch(Path::new(&args[1]), icon());
    }
    if command == Some("--inspect-native-ports") {
        if args.len() != 2 {
            startup::fail("Usage: NODES --inspect-native-ports PROJECT.morph");
        }
        return native_port_inspector::launch(Path::new(&args[1]), icon());
    }
    if command == Some("--inspect-ports") {
        if args.len() != 2 {
            startup::fail("Usage: NODES --inspect-ports PROJECT.morph");
        }
        return port_inspector::launch(Path::new(&args[1]), icon());
    }
    if command == Some("--reset-settings") {
        if args.len() != 1 {
            startup::fail("Usage: NODES --reset-settings");
        }
        match startup::reset_settings() {
            Ok(Some(backup)) => eprintln!("Settings backup: {}", backup.display()),
            Ok(None) => eprintln!("No settings file to reset."),
            Err(error) => startup::fail(&format!("Settings reset failed: {error}")),
        }
        return Ok(());
    }
    if command == Some("--startup-check") {
        if args.len() != 2 {
            startup::fail("Usage: --startup-check NEW_REPORT_DIRECTORY");
        }
        match startup::check(Path::new(&args[1])) {
            Ok(true) => return Ok(()),
            Ok(false) => startup::fail("Neither requested graphics mode passed the startup probe."),
            Err(error) => startup::fail(&format!("Startup check failed: {error}")),
        }
    }
    if command == Some("--startup-probe") {
        let software = args.get(2).is_some_and(|arg| arg == "--software-rendering");
        if args.len() != 2 && !(args.len() == 3 && software) {
            startup::fail("Usage: --startup-probe NEW_REPORT_FILE [--software-rendering]");
        }
        return startup::launch(
            startup::GuiArgs {
                software,
                compact: true,
                ..Default::default()
            },
            Some(PathBuf::from(&args[1])),
            icon(),
        );
    }
    let mut gui_args = args.clone();
    let profile_path = match gui_args
        .iter()
        .position(|arg| arg.to_str() == Some("--ui-profile"))
    {
        Some(index) => {
            let Some(path) = gui_args.get(index + 1).map(PathBuf::from) else {
                eprintln!("Usage: --ui-profile new-report.json");
                std::process::exit(2);
            };
            if let Err(error) = ui_profile::validate_destination(&path) {
                eprintln!("{error}");
                std::process::exit(2);
            }
            gui_args.drain(index..=index + 1);
            Some(path)
        }
        None => None,
    };
    let options = startup::GuiArgs::parse(&gui_args).unwrap_or_else(|error| startup::fail(&error));
    let Some(path) = profile_path else {
        return startup::launch(options, None, icon());
    };
    ui_profile::start(process_entry);
    let result = startup::launch(options, None, icon());
    if let Err(error) = ui_profile::finish(&path) {
        eprintln!("UI profile: {error}");
        if result.is_ok() {
            std::process::exit(1);
        }
    }
    result
}

fn icon() -> eframe::egui::IconData {
    let mut rgba = vec![0u8; 64 * 64 * 4];
    for y in 0..64 {
        for x in 0..64 {
            let i = (y * 64 + x) * 4;
            let dx = x as f32 - 31.5;
            let dy = y as f32 - 31.5;
            let inside = dx.abs() < 29.
                && dy.abs() < 29.
                && (dx.abs() < 21.
                    || dy.abs() < 21.
                    || ((dx.abs() - 21.).powi(2) + (dy.abs() - 21.).powi(2)) < 64.);
            if inside {
                rgba[i..i + 4].copy_from_slice(&[28, 48, 48, 255]);
            }
            let d = ((dx.abs() - dy * 0.50 - 6.).abs() < 2.7) && dy > -16. && dy < 17.;
            if d {
                rgba[i..i + 4].copy_from_slice(&[172, 220, 182, 255]);
            }
            if dx * dx + (dy - 7.).powi(2) < 16. {
                rgba[i..i + 4].copy_from_slice(&[232, 201, 120, 255]);
            }
        }
    }
    eframe::egui::IconData {
        rgba,
        width: 64,
        height: 64,
    }
}

fn export_demos(dir: &Path) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    for (index, template) in templates::TEMPLATES.iter().enumerate() {
        let p = templates::create(index);
        persistence::save(&dir.join(format!("{:02}.morph", index + 1)), &p)?;
        let e = Evaluator::default().evaluate(&p.graph, &|| false);
        for (id, r) in &e.outputs {
            if let Err(message) = r {
                return Err(format!("{} #{id}: {message}", template.name));
            }
        }
        let trees: Vec<_> = p
            .graph
            .nodes
            .iter()
            .filter(|n| n.kind == NodeKind::Output)
            .filter_map(|n| e.outputs.get(&n.id).and_then(|v| v.as_ref().ok()).cloned())
            .collect();
        if trees.iter().any(|t| {
            t.branches.values().flatten().any(|v| {
                matches!(
                    v,
                    nodes::model::Value::Mesh(_) | nodes::model::Value::Brep(_)
                )
            })
        }) {
            let r = persistence::export_stl(&dir.join(format!("{:02}.stl", index + 1)), &trees)?;
            println!(
                "{}: {} triangles / {} open edges / {:.3} ms",
                template.name, r.triangles, r.open_edges, e.elapsed_ms
            );
        } else {
            println!("{}: curve preview / {:.3} ms", template.name, e.elapsed_ms);
        }
    }
    Ok(())
}

#[cfg(test)]
mod search_port_contract_tests;
#[cfg(test)]
mod windows_hidpi_tests;
