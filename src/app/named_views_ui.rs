use super::NodesApp;
use crate::named_views::NamedViews;
use eframe::egui;

impl NodesApp {
    pub(super) fn named_views_ui(&mut self, ui: &mut egui::Ui) {
        ui.separator();
        ui.label("名前付きビュー");
        if let Some(error) = self.named_views_error.as_deref() {
            ui.label(format!(
                "保存データを読み込めません。元のファイルは上書きしません: {error}"
            ));
            return;
        }

        let mut register = false;
        ui.horizontal_wrapped(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.named_view_name)
                    .desired_width(160.0)
                    .hint_text("ビュー名"),
            );
            if ui
                .button("現在の視点を登録 / 更新")
                .on_hover_text("同じ名前のビューは更新します")
                .clicked()
            {
                register = true;
            }
        });
        if register {
            self.register_named_view();
        }

        if self.named_views.is_empty() {
            ui.label("登録済みビューはありません。");
        } else {
            let views = self.named_views.views().to_vec();
            let selected_exists = self
                .selected_named_view
                .as_deref()
                .is_some_and(|name| self.named_views.find(name).is_some());
            let mut recall = false;
            let mut delete = false;
            ui.horizontal_wrapped(|ui| {
                egui::ComboBox::from_id_salt("named-view-picker")
                    .selected_text(
                        self.selected_named_view
                            .as_deref()
                            .unwrap_or("ビューを選択"),
                    )
                    .show_ui(ui, |ui| {
                        for view in &views {
                            ui.selectable_value(
                                &mut self.selected_named_view,
                                Some(view.name.clone()),
                                &view.name,
                            );
                        }
                    });
                if ui
                    .add_enabled(selected_exists, egui::Button::new("呼び出す"))
                    .clicked()
                {
                    recall = true;
                }
                if ui
                    .add_enabled(selected_exists, egui::Button::new("削除"))
                    .clicked()
                {
                    delete = true;
                }
            });
            if recall {
                self.recall_named_view();
            }
            if delete {
                self.delete_named_view();
            }
        }

        if self.file_path.is_none() {
            ui.label("未保存の作品ではメモリ上に保持し、作品の初回保存時に保存します。");
        } else {
            ui.label("作品名.morph.views.json に保存（.morph 本体の形式は変更しません）。");
        }
    }

    fn register_named_view(&mut self) {
        let camera = self.viewport.camera_state();
        let mut next = self.named_views.clone();
        let name = match next.upsert(&self.named_view_name, camera) {
            Ok(name) => name,
            Err(error) => {
                self.notify(error, true);
                return;
            }
        };
        if let Some(path) = self.file_path.as_deref()
            && let Err(error) = next.save_for_project(path)
        {
            self.notify(format!("名前付きビューを保存できませんでした: {error}"), true);
            return;
        }
        self.named_views = next;
        self.named_view_name = name.clone();
        self.selected_named_view = Some(name.clone());
        if self.file_path.is_some() {
            self.notify(format!("名前付きビュー「{name}」を保存しました。"), false);
        } else {
            self.notify(
                format!("名前付きビュー「{name}」を登録しました。作品の初回保存時に保存します。"),
                false,
            );
        }
    }

    fn recall_named_view(&mut self) {
        let Some(name) = self.selected_named_view.clone() else {
            return;
        };
        let Some(view) = self.named_views.find(&name).cloned() else {
            self.notify("呼び出す名前付きビューが見つかりません。", true);
            return;
        };
        match self.viewport.restore_camera_state(view.camera) {
            Ok(()) => self.notify(format!("名前付きビュー「{}」を呼び出しました。", view.name), false),
            Err(error) => self.notify(format!("名前付きビューを呼び出せません: {error}"), true),
        }
    }

    fn delete_named_view(&mut self) {
        let Some(name) = self.selected_named_view.clone() else {
            return;
        };
        let mut next = self.named_views.clone();
        if !next.remove(&name) {
            self.notify("削除する名前付きビューが見つかりません。", true);
            return;
        }
        if let Some(path) = self.file_path.as_deref()
            && let Err(error) = next.save_for_project(path)
        {
            self.notify(format!("名前付きビューを削除できませんでした: {error}"), true);
            return;
        }
        self.named_views = next;
        self.selected_named_view = self.named_views.views().first().map(|view| view.name.clone());
        self.notify(format!("名前付きビュー「{name}」を削除しました。"), false);
    }
}
