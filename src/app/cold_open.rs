//! A cold-open failure must not disappear while an Explorer launch is still loading.
use eframe::egui;
use nodes::persistence::{self, Project};
use std::path::PathBuf;

#[derive(Debug)]
pub(super) struct Failure {
    basename: String,
    reason: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Action {
    Dismiss,
    Retry,
}

/// Read the requested file without changing it or assigning it to a fallback project.
pub(super) fn load(path: PathBuf) -> Result<(Project, PathBuf), Failure> {
    match persistence::load(&path) {
        Ok(project) => Ok((project, path)),
        Err(reason) => Err(Failure {
            basename: path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_else(|| "ファイル名不明".into()),
            reason,
        }),
    }
}

impl Failure {
    pub(super) fn show(&self, ctx: &egui::Context) -> Option<Action> {
        let response = egui::Modal::new(egui::Id::new("cold_open_failure")).show(ctx, |ui| {
            ui.set_width((ctx.content_rect().width() - 64.0).clamp(260.0, 440.0));
            ui.heading("指定された作品を開けませんでした");
            ui.label(egui::RichText::new(&self.basename).strong());
            ui.label(&self.reason);
            ui.label("元のファイルは変更していません。");
            ui.add_space(8.0);
            let mut action = None;
            ui.horizontal(|ui| {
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
        fs,
        time::{SystemTime, UNIX_EPOCH},
    };

    struct Temp(PathBuf);
    impl Temp {
        fn new() -> Self {
            let now = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let path =
                std::env::temp_dir().join(format!("nodes-cold-open-{}-{now}", std::process::id()));
            fs::create_dir(&path).unwrap();
            Self(path)
        }
    }
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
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
        let (project, returned_path) = load(path.clone()).unwrap();
        assert_eq!(path, returned_path);
        assert!(!project.graph.nodes.is_empty());
        assert_eq!(fs::read(path).unwrap(), bytes);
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
    fn failed_cold_open_remains_actionable_after_elapsed_frames() {
        let failure = Failure {
            basename: "作品.MORPH".into(),
            reason: "読み込めない形式です".into(),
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
            assert!(find(&failure.reason).is_some());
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
