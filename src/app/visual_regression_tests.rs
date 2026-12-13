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

fn compact_chrome(mode: theme::Mode) -> (egui::Context, NodesApp) {
    let ctx = egui::Context::default();
    let cc = eframe::CreationContext::_new_kittest(ctx.clone());
    // No recovery scan; use the interactive layout, including the AI menu.
    let mut app = NodesApp::new_with_recovery_path(&cc, None, None, None);
    app.workspace_mode = WorkspaceMode::Advanced;
    app.theme_mode = mode;
    theme::configure(&ctx, mode);
    theme::set_reduce_motion(&ctx, true);
    (ctx, app)
}

fn compact_input(native: f32, zoom: f32) -> egui::RawInput {
    let mut input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(800., 540.) / zoom,
        )),
        ..Default::default()
    };
    input
        .viewports
        .get_mut(&egui::ViewportId::ROOT)
        .unwrap()
        .native_pixels_per_point = Some(native);
    input
}

#[test]
fn compact_status_keeps_diagnostics_and_focus_separate() {
    let (ctx, mut app) = compact_chrome(theme::Mode::Melt);
    let mut graph = Graph::default();
    let id = graph.add(NodeKind::Number, [0., 0.]).unwrap();
    app.project.graph = graph;
    let mut evaluation = Evaluation::default();
    evaluation.outputs.insert(
        id,
        Err("曲線が閉じていないため平面を作成できません。始点と終点が一致することを確認してください。".into()),
    );
    app.evaluation = Some(evaluation);
    app.result_revision = app.revision;
    app.pending_compute = false;
    app.focus_mode = true;
    app.partial_3dm_notices
        .push(("example.3dm".into(), "警告".into()));
    for (native, zoom) in [(1.5, 1.), (2., 1.35)] {
        ctx.set_zoom_factor(zoom);
        let mut frame = || ctx.run(compact_input(native, zoom), |ctx| app.statusbar(ctx));
        let _ = frame();
        let output = frame();
        assert!((output.pixels_per_point - native * zoom).abs() < 1e-4);
        let mut labels = Vec::new();
        let mut bounds = Vec::<egui::Rect>::new();
        for shape in &output.shapes {
            if let egui::Shape::Text(text) = &shape.shape {
                let rect = text.visual_bounding_rect();
                assert!(shape.clip_rect.contains_rect(rect));
                assert!(
                    !bounds.iter().any(|before| before.intersects(rect)),
                    "overlap at {zoom}: {labels:?} and {}",
                    text.galley.text()
                );
                bounds.push(rect);
                labels.push(text.galley.text());
            }
        }
        for required in [
            "診断",
            "エラー",
            "集中",
            "3DM 一部省略",
            "AI接続",
            "時間",
            "吸着",
        ] {
            assert!(
                labels.iter().any(|label| label.contains(required)),
                "{required} missing: {labels:?}"
            );
        }
    }
}

#[test]
fn compact_topbar_keeps_file_and_view_hit_targets_separate() {
    // At the minimum window size the buttons are icon-only. Use their real
    // keyboard identities and hit rectangles, not guessed pixel coordinates.
    let zoom = 1.35;
    for (native, mode) in [(1.5, theme::Mode::Melt), (2., theme::Mode::HighContrast)] {
        let (ctx, mut app) = compact_chrome(mode);
        ctx.set_zoom_factor(zoom);
        let _ = ctx.run(compact_input(native, zoom), |ctx| app.topbar(ctx));
        app.execute_command(CommandAction::FocusFileToolbar, &ctx);
        let mut tools = BTreeMap::new();
        for step in 0..10 {
            let mut input = compact_input(native, zoom);
            if step > 0 {
                input.events = [true, false]
                    .map(|pressed| egui::Event::Key {
                        key: egui::Key::Tab,
                        physical_key: None,
                        pressed,
                        repeat: false,
                        modifiers: egui::Modifiers::NONE,
                    })
                    .into();
            }
            let frame = ctx.run(input, |ctx| app.topbar(ctx));
            assert!((frame.pixels_per_point - native * zoom).abs() < 1e-4);
            if let Some(label) = frame
                .platform_output
                .events
                .iter()
                .find_map(|event| match event {
                    egui::output::OutputEvent::FocusGained(info) => info.label.as_deref(),
                    _ => None,
                })
                && let Some(id) = ctx.memory(|memory| memory.focused())
            {
                let rect = ctx.read_response(id).unwrap().interact_rect;
                tools.insert(label.to_owned(), rect);
            }
        }
        for label in ["開く", "保存", "書き出し", "全体"] {
            assert!(tools.contains_key(label), "{label} missing: {tools:?}");
        }
        let export = tools["書き出し"];
        for label in ["全体", "診断", "地図", "格子", "3D", "ライブラリ"] {
            if let Some(rect) = tools.get(label) {
                assert!(
                    rect.is_positive() && rect.left() >= export.right() + 4.,
                    "{mode:?}: {label} overlaps export: {tools:?}"
                );
            }
        }
    }
}
