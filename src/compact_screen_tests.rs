//! Current-main acceptance fixtures at fixed 100% logical scale.
//! These exercise the real panels and dialogs, not a replacement layout model.
use super::{Graph, NodesApp, PendingAction, Project, persistence, visible_panels};
use crate::{
    file_picker::{FilePicker, FileTask, PickerEvent},
    theme,
};
use eframe::egui::{self, Event, FullOutput, Modifiers, Pos2, Rect, Shape, Vec2};
use std::{
    fs,
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

// Client-area dimensions in egui points, NOT physical monitor resolutions.
// The 800 x 540 floor is the native minimum in src/startup.rs.
// The same context survives the shrink and regrow sequence.
const SCREEN_SIZES: [[f32; 2]; 5] = [
    [1200., 720.],
    [800., 540.],
    [1024., 600.],
    [1366., 768.],
    [800., 540.],
];

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "nodes-compact-{}-{nonce}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

struct Screen {
    ctx: egui::Context,
    rect: Rect,
    tick: u32,
}

impl Screen {
    fn new() -> Self {
        let ctx = egui::Context::default();
        theme::configure(&ctx, theme::Mode::Melt);
        ctx.set_zoom_factor(1.);
        Self {
            ctx,
            rect: Rect::from_min_size(Pos2::ZERO, Vec2::from(SCREEN_SIZES[0])),
            tick: 0,
        }
    }

    fn resize(&mut self, size: [f32; 2]) {
        self.rect = Rect::from_min_size(Pos2::ZERO, Vec2::from(size));
    }

    fn frame(&mut self, events: Vec<Event>, draw: impl FnMut(&egui::Context)) -> FullOutput {
        self.tick += 1;
        let mut raw = egui::RawInput {
            screen_rect: Some(self.rect),
            focused: true,
            time: Some(f64::from(self.tick) * 0.15),
            events,
            ..Default::default()
        };
        raw.viewports
            .get_mut(&egui::ViewportId::ROOT)
            .unwrap()
            .native_pixels_per_point = Some(1.);
        let output = self.ctx.run(raw, draw);
        assert!((self.ctx.pixels_per_point() - 1.).abs() < 0.001);
        output
    }

    fn settle(&mut self, mut draw: impl FnMut(&egui::Context)) -> FullOutput {
        self.frame(vec![], &mut draw);
        self.frame(vec![], &mut draw);
        self.frame(vec![], draw)
    }

    fn label(&self, output: &FullOutput, label: &str) -> Pos2 {
        fn bounds(shape: &Shape, label: &str) -> Option<Rect> {
            match shape {
                Shape::Text(text) if text.galley.text() == label => {
                    Some(text.visual_bounding_rect())
                }
                Shape::Vec(children) => children.iter().find_map(|child| bounds(child, label)),
                _ => None,
            }
        }

        output
            .shapes
            .iter()
            .find_map(|clipped| {
                let bounds = bounds(&clipped.shape, label)?;
                (bounds.width() > 0.
                    && bounds.height() > 0.
                    && self.rect.intersect(clipped.clip_rect).contains_rect(bounds))
                .then_some(bounds.center())
            })
            .unwrap_or_else(|| panic!("{label:?} clipped or absent in {:?}", self.rect.size()))
    }

    fn click(&mut self, pos: Pos2, mut draw: impl FnMut(&egui::Context)) {
        self.frame(vec![Event::PointerMoved(pos)], &mut draw);
        for pressed in [true, false] {
            self.frame(
                vec![Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::NONE,
                }],
                &mut draw,
            );
        }
    }

    fn app(&self, root: &Scratch) -> NodesApp {
        let path = root.0.join("original.morph");
        persistence::save(&path, &Project::new("compact fixture", Graph::default())).unwrap();
        let cc = eframe::CreationContext::_new_kittest(self.ctx.clone());
        let app = NodesApp::new(&cc, Some(path), Some(root.0.join("unused.png")));
        // Force the default palette after construction; no settings writes.
        theme::configure(&self.ctx, theme::Mode::Melt);
        app
    }
}

#[test]
fn compact_picker_actions_stay_inside_client_area_after_resize() {
    let root = Scratch::new();
    let original = root.0.join("open.morph");
    fs::write(&original, b"fixture").unwrap();
    for (task, filename, title, action, cancel) in [
        (FileTask::Open, "open.morph", "作品を開く", "開く", false),
        (FileTask::Save, "new.morph", "作品を保存", "保存", false),
        (FileTask::Save, "new.morph", "作品を保存", "保存", true),
        (
            FileTask::ExportStl,
            "new.stl",
            "STL に書き出す",
            "書き出す",
            false,
        ),
    ] {
        let mut screen = Screen::new();
        let mut picker = FilePicker::new(task, root.0.clone(), filename.into());
        let mut event = None;
        let mut draw = |ctx: &egui::Context| {
            if event.is_none() {
                event = picker.show(ctx);
            }
        };
        for size in SCREEN_SIZES {
            screen.resize(size);
            let output = screen.settle(&mut draw);
            for label in [title, "閉じる", "ファイル名", "キャンセル", action] {
                screen.label(&output, label);
            }
        }
        let output = screen.settle(&mut draw);
        let target = screen.label(&output, if cancel { "キャンセル" } else { action });
        screen.click(target, &mut draw);
        if cancel {
            assert!(matches!(event, Some(PickerEvent::Cancelled)));
        } else {
            assert!(
                matches!(event, Some(PickerEvent::Chosen(path)) if path == root.0.join(filename))
            );
        }
        assert_eq!(fs::read(&original).unwrap(), b"fixture");
        assert!(!root.0.join("new.morph").exists());
        assert!(!root.0.join("new.stl").exists());
    }
}

#[test]
fn compact_unsaved_confirmation_back_is_reachable_after_resize() {
    let root = Scratch::new();
    let mut screen = Screen::new();
    let mut app = screen.app(&root);
    let original = app.project.graph.clone();
    let original_bytes = fs::read(root.0.join("original.morph")).unwrap();
    app.dirty = true;
    app.confirm_action = Some(PendingAction::New);
    let mut draw = |ctx: &egui::Context| app.confirm_dialog(ctx);
    for size in SCREEN_SIZES {
        screen.resize(size);
        let output = screen.settle(&mut draw);
        for label in ["保存して進む", "保存せず進む", "戻る"] {
            screen.label(&output, label);
        }
    }
    let output = screen.settle(&mut draw);
    let back = screen.label(&output, "戻る");
    screen.click(back, &mut draw);
    assert!(app.confirm_action.is_none());
    assert!(app.dirty);
    assert_eq!(app.project.graph, original);
    assert_eq!(
        fs::read(root.0.join("original.morph")).unwrap(),
        original_bytes
    );
}

#[test]
fn compact_recovery_skip_remains_visible_with_long_list() {
    let root = Scratch::new();
    let mut screen = Screen::new();
    let mut app = screen.app(&root);
    let original = app.project.graph.clone();
    let bytes = fs::read(root.0.join("original.morph")).unwrap();
    let paths: Vec<_> = (0..12)
        .map(|index| {
            let path = root.0.join(format!(
                "recovery-{index:02}-long-project-name-for-compact-window.morph"
            ));
            fs::write(&path, &bytes).unwrap();
            path
        })
        .collect();
    app.recovery = paths.clone();
    let mut draw = |ctx: &egui::Context| app.recovery_dialog(ctx);
    for size in SCREEN_SIZES {
        screen.resize(size);
        let output = screen.settle(&mut draw);
        screen.label(&output, "復旧ファイル 1 を開く");
        screen.label(&output, "今回は開かない（復旧ファイルを保持）");
    }
    let output = screen.settle(&mut draw);
    let skip = screen.label(&output, "今回は開かない（復旧ファイルを保持）");
    screen.click(skip, &mut draw);
    assert!(app.recovery.is_empty());
    assert_eq!(app.project.graph, original);
    assert_eq!(fs::read(root.0.join("original.morph")).unwrap(), bytes);
    for path in paths {
        assert_eq!(fs::read(path).unwrap(), bytes);
    }
}

#[test]
fn compact_main_panel_layout_preserves_center_and_preferences() {
    let root = Scratch::new();
    let mut screen = Screen::new();
    let mut app = screen.app(&root);
    let original = app.project.graph.clone();
    app.show_library = true;
    app.show_workspace = true;
    app.show_inspector = true;

    for size in SCREEN_SIZES {
        screen.resize(size);
        let mut center = Rect::NOTHING;
        let output = screen.settle(|ctx| {
            app.topbar(ctx);
            app.statusbar(ctx);
            let (library, workspace) = visible_panels(
                app.focus_mode,
                app.show_library,
                app.show_workspace,
                ctx.available_rect().width(),
            );
            if library {
                app.library(ctx);
            }
            if workspace {
                app.right_panel(ctx);
            }
            center = ctx.available_rect();
        });
        // Current-main policy temporarily hides the library under 850 points
        // when 3D is also requested. Do not demand that both fit at 800.
        assert!(screen.rect.contains_rect(center), "{center:?}");
        assert!(center.width() >= 120., "canvas width: {center:?}");
        assert!(center.height() > 0., "canvas height: {center:?}");
        screen.label(&output, "3D プレビュー");
        screen.label(&output, "詳細設定を表示");
        if size[0] >= 850. {
            screen.label(&output, "ライブラリ");
        }
        assert!(app.show_library && app.show_workspace && app.show_inspector);
    }

    // Exercise the existing library-only layout at minimum size. This is a
    // state injection, not proof of the toolbar/menu click route.
    app.show_workspace = false;
    let output = screen.settle(|ctx| {
        app.topbar(ctx);
        app.statusbar(ctx);
        app.library(ctx);
    });
    screen.label(&output, "ライブラリ");
    assert_eq!(app.project.graph, original);
}
