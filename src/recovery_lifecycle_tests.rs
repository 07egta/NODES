//! Exercise checkpoint lifecycle through isolated application-process launches.
use super::*;
use std::{fs, process::Command, time::SystemTime};

const PHASE: &str = "NODES_TEST_RECOVERY_LIFECYCLE_PHASE";
const ROOT: &str = "NODES_TEST_RECOVERY_LIFECYCLE_ROOT";
const CASE: &str = "NODES_TEST_RECOVERY_LIFECYCLE_CASE";
const TEST: &str = "app::recovery_lifecycle_tests::recovery_lifecycle_across_processes";

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        let stamp = SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        // The clock alone is too coarse on Windows: parallel tests can read the same tick.
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let stamp = format!(
            "{stamp}-{}",
            NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        );
        let root = std::env::temp_dir().join(format!(
            "nodes-recovery-lifecycle-{}-{stamp}",
            std::process::id()
        ));
        fs::create_dir(&root).unwrap();
        Self(root)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn version(x: f32) -> Project {
    let mut graph = Graph::default();
    graph.add(NodeKind::Number, [x, 50.]).unwrap();
    Project::new("work", graph)
}

fn frame(
    app: &mut NodesApp,
    ctx: &egui::Context,
    draw: fn(&mut NodesApp, &egui::Context),
    events: Vec<egui::Event>,
) -> egui::FullOutput {
    ctx.run(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1400., 1000.),
            )),
            events,
            ..Default::default()
        },
        |ctx| draw(app, ctx),
    )
}

fn label_position(output: &egui::FullOutput, label: &str) -> Option<egui::Pos2> {
    fn find(shape: &egui::Shape, clip: egui::Rect, label: &str) -> Option<egui::Pos2> {
        match shape {
            egui::Shape::Text(text) if text.galley.text() == label => {
                let pos = text.pos + text.galley.size() * 0.5;
                clip.contains(pos).then_some(pos)
            }
            egui::Shape::Vec(shapes) => shapes.iter().find_map(|shape| find(shape, clip, label)),
            _ => None,
        }
    }
    output
        .shapes
        .iter()
        .find_map(|shape| find(&shape.shape, shape.clip_rect, label))
}

fn click(
    app: &mut NodesApp,
    ctx: &egui::Context,
    draw: fn(&mut NodesApp, &egui::Context),
    label: &str,
) {
    frame(app, ctx, draw, vec![]);
    let output = frame(app, ctx, draw, vec![]);
    let pos = label_position(&output, label).expect("visible dialog button");
    frame(app, ctx, draw, vec![egui::Event::PointerMoved(pos)]);
    for pressed in [true, false] {
        frame(
            app,
            ctx,
            draw,
            vec![egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            }],
        );
    }
}

fn checkpoint(app: &mut NodesApp, x: f32) {
    app.project = version(x);
    app.dirty = true;
    app.last_autosave = Instant::now() - Duration::from_secs(20);
    app.save_recovery();
    let slot = app.recovery_slot.as_ref().expect("published slot");
    assert_eq!(persistence::load(slot.path()).unwrap(), version(x));
}

#[test]
fn live_autosave_rotates_from_readonly_previous_with_appropriate_notice() {
    for (read_only, expected_notice) in [
        (
            true,
            "読み取り専用の復旧ファイルを保持し、新しい自動保存を作成しました。",
        ),
        (
            false,
            "破損した復旧ファイルを保持し、新しい自動保存を作成しました。",
        ),
    ] {
        let root = Scratch::new();
        let slot = persistence::RecoverySlot::new(&root.0.join("recovery.morph")).unwrap();
        slot.save(&version(10.)).unwrap();
        slot.save(&version(20.)).unwrap();
        let latest = slot.path().to_path_buf();
        let previous = latest.with_file_name("previous.morph");
        let old_files = [
            latest.clone(),
            previous.clone(),
            latest.with_extension("morph.checksum"),
            previous.with_extension("morph.checksum"),
        ];
        let old_bytes = old_files.each_ref().map(|path| fs::read(path).unwrap());
        let permissions = fs::metadata(&previous).unwrap().permissions();
        if read_only {
            let mut readonly = permissions.clone();
            readonly.set_readonly(true);
            fs::set_permissions(&previous, readonly).unwrap();
        } else {
            fs::write(&previous, b"damaged recovery payload").unwrap();
        }

        let cc = eframe::CreationContext::_new_kittest(egui::Context::default());
        let mut app = NodesApp::new_with_recovery_path(&cc, None, None, None);
        app.toast = Default::default();
        app.recovery_slot = Some(slot);
        app.project = version(30.);
        app.dirty = true;
        app.last_autosave = Instant::now() - RECOVERY_INTERVAL;
        app.save_recovery();
        let still_readonly =
            fs::metadata(&previous).is_ok_and(|metadata| metadata.permissions().readonly());
        if read_only {
            fs::set_permissions(&previous, permissions).unwrap();
        }

        let new = app.recovery_slot.as_ref().unwrap().path().to_path_buf();
        assert_ne!(new, latest);
        assert_eq!(persistence::load_recovery(&new).unwrap(), version(30.));
        assert_eq!(persistence::load_recovery(&latest).unwrap(), version(20.));
        if read_only {
            assert!(still_readonly);
            assert_eq!(
                old_files.each_ref().map(|path| fs::read(path).unwrap()),
                old_bytes
            );
            assert_eq!(persistence::load_recovery(&previous).unwrap(), version(10.));
        } else {
            assert_eq!(fs::read(&previous).unwrap(), b"damaged recovery payload");
        }
        let notice = app.toast.active().expect("autosave rotation notice");
        assert!(!notice.error);
        assert_eq!(notice.message, expected_notice);
    }
}

fn write_case(root: &Path, case: &str) {
    let source = root.join("work.morph");
    let legacy = recovery_path().unwrap();
    assert!(legacy.starts_with(root), "isolated recovery root");
    persistence::save(&source, &version(0.)).unwrap();
    let original = fs::read(&source).unwrap();
    if case == "stale" {
        fs::create_dir_all(legacy.parent().unwrap()).unwrap();
        persistence::save(&legacy, &version(-1.)).unwrap();
        fs::File::options()
            .write(true)
            .open(&legacy)
            .unwrap()
            .set_modified(std::time::UNIX_EPOCH + Duration::from_secs(1_700_000_000))
            .unwrap();
    }
    let ctx = egui::Context::default();
    let cc = eframe::CreationContext::_new_kittest(ctx.clone());
    let mut app = NodesApp::new(&cc, Some(source.clone()), None);
    // An explicit open still offers existing snapshots (#2126) without
    // replacing the opened document; skip the offer through the real dialog.
    if case == "stale" {
        assert_eq!(app.recovery, vec![legacy.clone()]);
        assert_eq!(app.project, version(0.));
        click(
            &mut app,
            &ctx,
            NodesApp::recovery_dialog,
            "今回は開かない（復旧ファイルを保持）",
        );
        assert_eq!(app.project, version(0.));
    }
    assert!(app.recovery.is_empty());
    checkpoint(&mut app, 10.);
    checkpoint(&mut app, 20.);
    let latest = app.recovery_slot.as_ref().unwrap().path().to_owned();
    let previous = latest.with_file_name("previous.morph");
    assert_eq!(persistence::load(&previous).unwrap(), version(10.));
    assert_eq!(fs::read(&source).unwrap(), original);

    if case == "abrupt" {
        // Exit after complete checkpoint publication, not during a write.
        std::process::exit(73);
    }
    let _ = ctx.run(egui::RawInput::default(), |ctx| {
        app.request(PendingAction::Exit, ctx);
    });
    assert!(matches!(app.confirm_action, Some(PendingAction::Exit)));
    let label = if case == "discard" {
        "保存せず進む"
    } else {
        "保存して進む"
    };
    click(&mut app, &ctx, NodesApp::confirm_dialog, label);
    assert!(app.allow_close);
    assert!(app.confirm_action.is_none());
    if case == "discard" {
        assert_eq!(fs::read(&source).unwrap(), original);
        assert!(latest.exists());
        assert!(previous.exists());
    } else {
        assert!(!app.dirty);
        assert!(app.recovery_slot.is_none());
        assert_eq!(persistence::load(&source).unwrap(), version(20.));
        assert!(!latest.exists());
        assert!(!previous.exists());
    }
    // Return normally from this child test (no native event loop).
}

fn verify_case(root: &Path, case: &str) {
    let source = root.join("work.morph");
    let legacy = recovery_path().unwrap();
    assert!(legacy.starts_with(root));
    let expected = if matches!(case, "saved" | "stale") {
        version(20.)
    } else {
        version(0.)
    };
    assert_eq!(persistence::load(&source).unwrap(), expected);
    let original = fs::read(&source).unwrap();
    let paths = persistence::list_recovery_paths(&legacy).unwrap();
    match case {
        "saved" => assert!(paths.is_empty()),
        "stale" => assert_eq!(paths, vec![legacy.clone()]),
        "discard" | "abrupt" => {
            assert_eq!(paths.len(), 2);
            for path in &paths {
                let expected = if path.file_name().unwrap() == "previous.morph" {
                    version(10.)
                } else {
                    version(20.)
                };
                assert_eq!(persistence::load(path).unwrap(), expected);
            }
        }
        _ => panic!("unexpected case"),
    }

    // Actual constructor discovery with isolated environment, not injected lists.
    let ctx = egui::Context::default();
    let cc = eframe::CreationContext::_new_kittest(ctx.clone());
    let mut normal = NodesApp::new(&cc, None, None);
    assert_eq!(normal.recovery, paths);
    assert_eq!(fs::read(&source).unwrap(), original);

    let explicit_ctx = egui::Context::default();
    let explicit_cc = eframe::CreationContext::_new_kittest(explicit_ctx);
    let explicit = NodesApp::new(&explicit_cc, Some(source.clone()), None);
    // Recovery is offered after an explicit open too (#2126), but the opened
    // document stays in place until the user chooses a snapshot.
    assert_eq!(explicit.recovery, paths);
    assert_eq!(explicit.project, expected);
    assert_eq!(explicit.file_path.as_deref(), Some(source.as_path()));
    assert!(!explicit.dirty);
    drop(explicit);

    if case == "stale" {
        let legacy_bytes = fs::read(&legacy).unwrap();
        click(
            &mut normal,
            &ctx,
            NodesApp::recovery_dialog,
            "復旧ファイル 1 を開く",
        );
        assert_eq!(normal.project, version(-1.));
        assert!(normal.file_path.is_none());
        assert!(normal.dirty);
        assert!(!normal.save(false));
        assert_eq!(normal.file_picker.as_ref().unwrap().task, FileTask::Save);
        assert_eq!(fs::read(&source).unwrap(), original);

        // Exercise the existing picker with the conflicting name explicitly
        // selected; do not depend on the default suggested filename.
        normal.file_picker = Some(FilePicker::new(
            FileTask::Save,
            root.to_path_buf(),
            "work.morph".into(),
        ));
        click(&mut normal, &ctx, NodesApp::file_dialog, "保存");
        let output = frame(&mut normal, &ctx, NodesApp::file_dialog, vec![]);
        assert!(label_position(&output, "上書きする").is_some());
        assert_eq!(fs::read(&source).unwrap(), original);
        click(
            &mut normal,
            &ctx,
            NodesApp::file_dialog,
            "名前を変える・戻る",
        );
        click(&mut normal, &ctx, NodesApp::file_dialog, "閉じる");
        assert!(normal.file_picker.is_none());
        assert!(normal.file_path.is_none());
        assert!(normal.dirty);
        assert_eq!(fs::read(&source).unwrap(), original);

        // Use a fresh destination through the real picker.
        let copy = root.join("restored-copy.morph");
        normal.file_picker = Some(FilePicker::new(
            FileTask::Save,
            root.to_path_buf(),
            "restored-copy.morph".into(),
        ));
        click(&mut normal, &ctx, NodesApp::file_dialog, "保存");
        assert_eq!(persistence::load(&copy).unwrap(), version(-1.));
        assert_eq!(normal.file_path.as_deref(), Some(copy.as_path()));
        assert!(!normal.dirty);
        assert_eq!(fs::read(&source).unwrap(), original);
        assert_eq!(fs::read(&legacy).unwrap(), legacy_bytes);
    }
}

#[test]
fn recovery_lifecycle_across_processes() {
    if let Ok(phase) = std::env::var(PHASE) {
        let root = PathBuf::from(std::env::var_os(ROOT).unwrap());
        let case = std::env::var(CASE).unwrap();
        assert!(root.is_dir());
        match phase.as_str() {
            "write" => write_case(&root, &case),
            "verify" => verify_case(&root, &case),
            _ => panic!("unexpected child phase"),
        }
        return;
    }

    let scratch = Scratch::new();
    for case in ["saved", "discard", "abrupt", "stale"] {
        let root = scratch.0.join(case);
        fs::create_dir(&root).unwrap();
        for phase in ["write", "verify"] {
            // Do not mutate environment variables of the parallel test runner.
            let status = Command::new(std::env::current_exe().unwrap())
                .args(["--exact", TEST, "--nocapture"])
                .env(PHASE, phase)
                .env(ROOT, &root)
                .env(CASE, case)
                .env("LOCALAPPDATA", &root)
                .env("APPDATA", &root)
                .env("USERPROFILE", &root)
                .env("HOME", &root)
                .env("XDG_DATA_HOME", &root)
                .env("XDG_CONFIG_HOME", &root)
                .env("XDG_CACHE_HOME", &root)
                .env("XDG_STATE_HOME", &root)
                .status()
                .unwrap();
            let expected = if case == "abrupt" && phase == "write" {
                73
            } else {
                0
            };
            assert_eq!(status.code(), Some(expected), "{case}/{phase}");
        }
    }
}
