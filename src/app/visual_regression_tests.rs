#![cfg(test)]
//! Headless shape snapshots. These are not pixel screenshots: they verify
//! painted primitives and visible Japanese text via egui's existing UI harness.
//! The separate raster comparator is required for genuine PNG visual diffs.
use super::*;
use eframe::egui;
use nodes::model::Graph;

#[derive(Clone, Copy, Debug)]
struct VisualCase {
    name: &'static str,
    width: f32,
    height: f32,
    ppp: f32,
    theme: theme::Mode,
    multi: bool,
    panels: bool,
    menu: bool,
}

const CASES: &[VisualCase] = &[
    VisualCase {
        name: "canvas-light-compact",
        width: 960.,
        height: 640.,
        ppp: 1.,
        theme: theme::Mode::Light,
        multi: false,
        panels: false,
        menu: false,
    },
    VisualCase {
        name: "canvas-dark-wide",
        width: 1440.,
        height: 900.,
        ppp: 1.,
        theme: theme::Mode::Dark,
        multi: false,
        panels: false,
        menu: false,
    },
    VisualCase {
        name: "multi-output-light-125",
        width: 1280.,
        height: 800.,
        ppp: 1.25,
        theme: theme::Mode::Light,
        multi: true,
        panels: false,
        menu: false,
    },
    VisualCase {
        name: "multi-output-dark-200",
        width: 1440.,
        height: 900.,
        ppp: 2.,
        theme: theme::Mode::Dark,
        multi: true,
        panels: false,
        menu: false,
    },
    VisualCase {
        name: "panels-light-150",
        width: 1280.,
        height: 800.,
        ppp: 1.5,
        theme: theme::Mode::Light,
        multi: false,
        panels: true,
        menu: false,
    },
    VisualCase {
        name: "panels-dark-100",
        width: 1280.,
        height: 800.,
        ppp: 1.,
        theme: theme::Mode::Dark,
        multi: false,
        panels: true,
        menu: false,
    },
    VisualCase {
        name: "menu-light-100",
        width: 1280.,
        height: 800.,
        ppp: 1.,
        theme: theme::Mode::Light,
        multi: false,
        panels: false,
        menu: true,
    },
    VisualCase {
        name: "menu-dark-150",
        width: 1280.,
        height: 800.,
        ppp: 1.5,
        theme: theme::Mode::Dark,
        multi: false,
        panels: false,
        menu: true,
    },
];

fn collect_text(shape: &egui::Shape, out: &mut Vec<String>) {
    match shape {
        egui::Shape::Text(t) => out.push(t.galley.text().to_owned()),
        egui::Shape::Vec(shapes) => {
            for item in shapes {
                collect_text(item, out);
            }
        }
        _ => {}
    }
}

fn paint(case: VisualCase) -> (egui::FullOutput, Vec<String>) {
    let ctx = egui::Context::default();
    let cc = eframe::CreationContext::_new_kittest(ctx.clone());
    // A screenshot path disables saved layout/scale, without writing a PNG.
    let mut app = NodesApp::new(
        &cc,
        None,
        Some(std::env::temp_dir().join("visual-fixture-not-written.png")),
    );
    app.theme_mode = case.theme;
    theme::configure(&ctx, case.theme);
    ctx.set_zoom_factor(1.);
    app.workspace_mode = WorkspaceMode::Advanced;
    app.show_library = case.panels;
    app.show_workspace = case.panels;
    app.show_inspector = case.panels;
    app.canvas.hide_minimap = false;
    if case.multi {
        app.project.graph = Graph::default();
        let origin = app.project.graph.add(NodeKind::Point, [32., 60.]).unwrap();
        app.project.graph.node_mut(origin).unwrap().name = "座標の元".into();
        let split = app
            .project
            .graph
            .add(NodeKind::PointComponent, [320., 60.])
            .unwrap();
        app.project.graph.node_mut(split).unwrap().name = "X Y Z の複数出力".into();
        app.project.graph.connect(origin, split, "point").unwrap();
        app.canvas.fit_requested = true;
    }
    if case.menu {
        app.shortcuts_open = true;
    }
    let raw = || egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(case.width, case.height),
        )),
        ..Default::default()
    };
    let mut frame = eframe::Frame::_new_kittest();
    ctx.set_pixels_per_point(case.ppp);
    let _ = ctx.run(raw(), |ctx| eframe::App::update(&mut app, ctx, &mut frame));
    let result = ctx.run(raw(), |ctx| eframe::App::update(&mut app, ctx, &mut frame));
    let mut texts = Vec::new();
    for p in &result.shapes {
        collect_text(&p.shape, &mut texts);
    }
    (result, texts)
}

#[test]
fn headless_visual_inventory_covers_canvas_multi_output_panels_menus_and_themes() {
    for case in CASES {
        let (output, texts) = paint(*case);
        assert!(
            !output.shapes.is_empty(),
            "{} produced no paint primitives",
            case.name
        );
        assert!(
            texts.iter().any(|s| s.contains("ノード")),
            "{} lacks native UI labels",
            case.name
        );
        if case.multi {
            assert!(
                texts
                    .iter()
                    .any(|s| s.contains("X Y Z") || s.contains("座標の元")),
                "{} missing multi-output fixture",
                case.name
            );
        }
        if case.menu {
            assert!(
                texts.iter().any(|s| s.contains("ショートカット")),
                "{} missing menu/dialog fixture",
                case.name
            );
        }
    }
}

#[test]
fn fixture_matrix_has_no_duplicates_and_covers_dpi_theme_and_sizes() {
    let mut names = std::collections::BTreeSet::new();
    for c in CASES {
        assert!(names.insert(c.name));
        assert!(c.width >= 960. && c.height >= 640.);
        assert!([1., 1.25, 1.5, 2.].contains(&c.ppp));
    }
    for mode in [theme::Mode::Dark, theme::Mode::Light] {
        assert!(CASES.iter().any(|c| c.theme == mode && c.multi));
        assert!(CASES.iter().any(|c| c.theme == mode && c.panels));
        assert!(CASES.iter().any(|c| c.theme == mode && c.menu));
    }
}
