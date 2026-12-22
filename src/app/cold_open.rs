//! A cold-open failure must not disappear while an Explorer launch is still loading.
use eframe::egui;
use nodes::persistence::{self, Project};
use std::path::{Path, PathBuf};

#[derive(Debug)]
pub(super) struct Failure {
    basename: String,
    reason: String,
    details_open: std::cell::Cell<bool>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Action {
    Dismiss,
    Retry,
}

impl Failure {
    fn new(path: &Path, reason: String) -> Self {
        Self {
            basename: path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_else(|| "ファイル名不明".into()),
            reason,
            details_open: std::cell::Cell::new(false),
        }
    }
}

/// Validate and read the requested file without changing it or assigning it to a fallback project.
pub(super) fn load(path: PathBuf) -> Result<(Project, PathBuf, Vec<u8>), Failure> {
    if let Some(reason) = crate::file_picker::path_validation_error(&path) {
        return Err(Failure::new(&path, reason.to_owned()));
    }
    match persistence::load_with_bytes(&path) {
        Ok((project, bytes)) => Ok((project, path, bytes)),
        Err(reason) => Err(Failure::new(&path, reason)),
    }
}

// Presentation-only: never pass untrusted OS paths or credentials to labels/clipboard.
// The error source and persisted project remain untouched.
fn redact_details(input: &str) -> String {
    // Prefer hiding too much rather than leaking potentially sensitive diagnostics.
    // Preserve whitespace and benign Japanese descriptions.
    fn sensitive_piece(piece: &str) -> bool {
        let lower = piece.to_ascii_lowercase();
        const KEYS: &[&str] = &[
            "token",
            "password",
            "passwd",
            "secret",
            "api_key",
            "apikey",
            "authorization",
            "bearer",
            "cookie",
            "credential",
            "private_key",
            "access_key",
            "session",
            "home=",
            "user=",
            "username=",
        ];
        if piece == "[非表示]" {
            return false;
        }
        KEYS.iter().any(|key| lower.contains(key))
            || lower.contains("://")
            || lower.contains('@')
            || lower.starts_with('/')
            || lower.starts_with("~/")
            || lower.starts_with("\\\\")
            || lower.contains('\\')
            || lower.contains('/')
            || (lower.len() >= 2 && lower.as_bytes()[1] == b':')
    }
    input
        .split_inclusive(char::is_whitespace)
        .map(|chunk| {
            let trimmed = chunk.trim_end_matches(char::is_whitespace);
            let whitespace = &chunk[trimmed.len()..];
            if sensitive_piece(trimmed) {
                format!("[非表示]{whitespace}")
            } else {
                chunk.to_owned()
            }
        })
        .collect()
}

impl Failure {
    fn copy_text(&self) -> String {
        format!(
            "指定された作品を開けませんでした\n{}\n{}",
            redact_details(&self.basename),
            redact_details(&self.reason)
        )
    }

    pub(super) fn show(&self, ctx: &egui::Context) -> Option<Action> {
        let response = egui::Modal::new(egui::Id::new("cold_open_failure")).show(ctx, |ui| {
            ui.set_width((ctx.content_rect().width() - 64.0).clamp(260.0, 440.0));
            ui.heading("指定された作品を開けませんでした");
            ui.label(egui::RichText::new(redact_details(&self.basename)).strong());
            ui.label("読み込みに失敗しました。形式とファイルの状態を確認してください。");
            ui.label("元のファイルは変更していません。");
            ui.add_space(6.0);
            let expanded = self.details_open.get();
            if ui
                .button(if expanded {
                    "技術詳細を閉じる"
                } else {
                    "技術詳細を表示"
                })
                .clicked()
            {
                self.details_open.set(!expanded);
            }
            if expanded {
                let details = redact_details(&self.reason);
                egui::ScrollArea::vertical()
                    .max_height(180.0)
                    .show(ui, |ui| {
                        ui.add(egui::Label::new(details).wrap());
                    });
            }
            ui.add_space(8.0);
            let mut action = None;
            ui.horizontal_wrapped(|ui| {
                if ui.button("内容をコピー").clicked() {
                    ui.ctx().copy_text(self.copy_text());
                }
                if ui.button("別の作品を開く").clicked() {
                    action = Some(Action::Retry);
                }
                if ui.button("閉じる").clicked() {
                    action = Some(Action::Dismiss);
                }
            });
            action
        });
        response
            .inner
            .or_else(|| response.should_close().then_some(Action::Dismiss))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        fs, io,
        path::Path,
        sync::atomic::{AtomicU64, Ordering},
        time::{SystemTime, UNIX_EPOCH},
    };

    static NEXT_TEMP_DIR: AtomicU64 = AtomicU64::new(0);

    struct Temp(PathBuf);
    impl Temp {
        fn new() -> Self {
            let now = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            Self::create_unique(&std::env::temp_dir(), now, &NEXT_TEMP_DIR).unwrap()
        }

        fn candidate(parent: &Path, now: u128, id: u64) -> PathBuf {
            parent.join(format!("nodes-cold-open-{}-{now}-{id}", std::process::id()))
        }

        fn create_unique(parent: &Path, now: u128, sequence: &AtomicU64) -> io::Result<Self> {
            loop {
                let id = sequence.fetch_add(1, Ordering::Relaxed);
                let path = Self::candidate(parent, now, id);
                // Create atomically and only take ownership of a directory
                // we created, even if the clock or an old fixture name repeats.
                match fs::create_dir(&path) {
                    Ok(()) => return Ok(Self(path)),
                    Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                    Err(error) => return Err(error),
                }
            }
        }
    }
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn temp_dir_retries_a_colliding_slot_without_touching_its_contents() {
        let parent = Temp::new();
        let sequence = AtomicU64::new(0);
        let now = 123;
        let occupied = Temp::candidate(&parent.0, now, 0);
        fs::create_dir(&occupied).unwrap();
        let marker = occupied.join("belongs-to-the-existing-fixture");
        fs::write(&marker, b"do not touch").unwrap();

        let owned = Temp::create_unique(&parent.0, now, &sequence).unwrap();
        let claimed = Temp::candidate(&parent.0, now, 1);
        assert_eq!(owned.0, claimed);
        assert!(claimed.is_dir());
        drop(owned);

        assert!(!claimed.exists());
        assert_eq!(fs::read(marker).unwrap(), b"do not touch");
    }

    #[test]
    fn temp_dir_propagates_errors_other_than_an_existing_slot() {
        let parent = Temp::new();
        let missing = parent.0.join("no-such-parent");
        let sequence = AtomicU64::new(0);
        assert!(matches!(
            Temp::create_unique(&missing, 123, &sequence),
            Err(ref error) if error.kind() == io::ErrorKind::NotFound
        ));
        assert_eq!(sequence.load(Ordering::Relaxed), 1);
        assert!(!missing.exists());
    }

    #[test]
    fn failure_keeps_only_the_basename_and_never_writes_the_requested_project() {
        let folder = Temp::new();
        let path = folder.0.join("未対応の 作品.MORPH");
        let original = b"{\"schema_version\":999}\n";
        fs::write(&path, original).unwrap();
        let failure = load(path.clone()).unwrap_err();
        assert_eq!(failure.basename, "未対応の 作品.MORPH");
        assert!(failure.reason.contains("v999"));
        assert!(!format!("{failure:?}").contains(&*folder.0.to_string_lossy()));
        assert_eq!(fs::read(path).unwrap(), original);

        let missing = folder.0.join("存在しない 作品.MORPH");
        assert_eq!(
            load(missing.clone()).unwrap_err().basename,
            "存在しない 作品.MORPH"
        );
        assert!(!missing.exists());
    }

    #[test]
    fn valid_requested_file_retains_its_project_and_path() {
        let folder = Temp::new();
        let path = folder.0.join("正常な 曲線.MORPH");
        let bytes = include_bytes!("../../examples/omega43-exact-curve-array.morph");
        fs::write(&path, bytes).unwrap();
        let (project, returned_path, source) = load(path.clone()).unwrap();
        assert_eq!(path, returned_path);
        assert_eq!(source.as_slice(), &bytes[..]);
        assert!(!project.graph.nodes.is_empty());
        assert_eq!(fs::read(path).unwrap(), bytes);
    }

    #[cfg(windows)]
    #[test]
    fn windows_invalid_requested_paths_fail_validation_before_loading() {
        let folder = Temp::new();
        for (name, expected) in [
            ("base:secret.morph", "コロン"),
            ("bad?.morph", "禁止文字"),
            ("bad\u{0001}.morph", "制御文字"),
            ("CON.morph", "予約"),
        ] {
            let path = folder.0.join(name);
            let failure = load(path).unwrap_err();
            assert!(failure.reason.contains(expected), "{}", failure.reason);
        }
    }

    fn label(shape: &egui::Shape, text: &str) -> Option<egui::Pos2> {
        match shape {
            egui::Shape::Text(printed) if printed.galley.job.text == text => {
                Some(printed.pos + printed.galley.size() / 2.0)
            }
            egui::Shape::Vec(shapes) => shapes.iter().find_map(|shape| label(shape, text)),
            _ => None,
        }
    }

    #[test]
    fn display_fixture_redacts_paths_credentials_and_long_details() {
        let failure = Failure {
            basename: "作品.morph".into(),
            reason: format!(
                "読み込み失敗 token=SECRET password=PASS C:\\Users\\name\\private.morph https://example.test/path foo@example.test {}",
                "非常に長い診断内容".repeat(300)
            ),
            details_open: std::cell::Cell::new(false),
        };
        let copied = failure.copy_text();
        for secret in [
            "SECRET",
            "PASS",
            "example.test",
            "private.morph",
            "foo@example.test",
        ] {
            assert!(!copied.contains(secret), "{secret} leaked");
        }
        assert!(copied.contains("[非表示]"));
        let ctx = egui::Context::default();
        let paint = |time| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(480., 320.),
                    )),
                    time: Some(time),
                    ..Default::default()
                },
                |ctx| {
                    failure.show(ctx);
                },
            )
        };
        // A newly opened egui Modal is laid out invisibly on its first frame.
        let _ = paint(0.);
        let compact = paint(0.5);
        assert!(
            compact
                .shapes
                .iter()
                .any(|s| label(&s.shape, "技術詳細を表示").is_some())
        );
        assert!(
            !compact
                .shapes
                .iter()
                .any(|s| label(&s.shape, "読み込み失敗").is_some())
        );
        failure.details_open.set(true);
        let expanded = paint(1.);
        assert!(
            expanded
                .shapes
                .iter()
                .any(|s| label(&s.shape, "技術詳細を閉じる").is_some())
        );
    }

    #[test]
    fn sanitizer_is_idempotent_and_preserves_safe_japanese() {
        let original = "不明な形式です\npassword=SECRET\nC:\\Users\\test\\file.morph\n日本語";
        let clean = redact_details(original);
        assert_eq!(redact_details(&clean), clean);
        assert!(!clean.contains("SECRET"));
        assert!(clean.contains("不明な形式です"));
        assert!(clean.contains("日本語"));
    }

    #[test]
    fn failed_cold_open_remains_actionable_after_elapsed_frames() {
        let failure = Failure {
            basename: "作品.MORPH".into(),
            reason: "読み込めない形式です".into(),
            details_open: std::cell::Cell::new(false),
        };
        for (button, expected) in [
            ("別の作品を開く", Action::Retry),
            ("閉じる", Action::Dismiss),
        ] {
            let context = egui::Context::default();
            let frame = |time, events| {
                let mut action = None;
                let output = context.run(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(720.0, 440.0),
                        )),
                        time: Some(time),
                        events,
                        ..Default::default()
                    },
                    |ctx| action = action.or_else(|| failure.show(ctx)),
                );
                (output, action)
            };
            frame(0.0, vec![]);
            let (elapsed, action) = frame(30.0, vec![]);
            assert!(action.is_none());
            let find = |text| {
                elapsed
                    .shapes
                    .iter()
                    .find_map(|shape| label(&shape.shape, text))
            };
            assert!(find(&failure.basename).is_some());
            assert!(
                find("読み込みに失敗しました。形式とファイルの状態を確認してください。").is_some()
            );
            let pos = find(button).unwrap();
            let click = |pressed| egui::Event::PointerButton {
                pos,
                pressed,
                button: egui::PointerButton::Primary,
                modifiers: egui::Modifiers::NONE,
            };
            assert!(
                frame(30.1, vec![egui::Event::PointerMoved(pos), click(true)])
                    .1
                    .is_none()
            );
            assert_eq!(frame(30.2, vec![click(false)]).1, Some(expected));
        }
    }
}
