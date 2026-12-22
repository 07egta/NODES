//! App-level keyboard commands. Panel-specific gestures keep their own input.
use crate::ui_polish::{self, SettingsSnapshot};
use eframe::egui::{self, Event, Key, Modifiers};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Mods {
    Plain,
    Shift,
    Command,
    CommandShift,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Chord {
    key: Key,
    mods: Mods,
}

impl Chord {
    pub(super) const fn new(key: Key, mods: Mods) -> Self {
        Self { key, mods }
    }

    fn matches(self, key: Key, modifiers: Modifiers) -> bool {
        let command = modifiers.command || modifiers.ctrl || modifiers.mac_cmd;
        self.key == key
            && !modifiers.alt
            && command == matches!(self.mods, Mods::Command | Mods::CommandShift)
            && modifiers.shift == matches!(self.mods, Mods::Shift | Mods::CommandShift)
    }

    fn label(self) -> String {
        let prefix = match self.mods {
            Mods::Plain => "",
            Mods::Shift => "Shift+",
            Mods::Command => "Ctrl+",
            Mods::CommandShift => "Ctrl+Shift+",
        };
        format!("{prefix}{:?}", self.key)
    }

    /// Match the modifiers of the actual key event, not end-of-frame state.
    /// Multiple matching presses are consumed as one action per frame.
    pub(super) fn take(self, input: &mut egui::InputState) -> bool {
        take_matching(input, |key, mods| self.matches(key, mods))
    }
}

fn take_matching(input: &mut egui::InputState, matches: impl Fn(Key, Modifiers) -> bool) -> bool {
    let mut pressed = false;
    input.events.retain(|event| {
        if let Event::Key {
            key,
            modifiers,
            pressed: true,
            ..
        } = event
            && matches(*key, *modifiers)
        {
            pressed = true;
            false
        } else {
            true
        }
    });
    pressed
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Action {
    Save,
    SaveAs,
    Open,
    Find,
    Undo,
    Redo,
    Duplicate,
    RepeatAdd,
    ToggleOff,
    TogglePreview,
    Snap,
    Group,
    Ungroup,
    Invert,
    Upstream,
    Downstream,
    FitCanvas,
    Delete,
    SelectAll,
    FitSelection,
    FitAll,
    ConnectedSearch,
    NodeSearch,
    CommandSearch,
    NextNode,
    PreviousNode,
    Help,
}

const ALL: &[Action] = &[
    Action::Save,
    Action::SaveAs,
    Action::Open,
    Action::Find,
    Action::Undo,
    Action::Redo,
    Action::Duplicate,
    Action::RepeatAdd,
    Action::ToggleOff,
    Action::TogglePreview,
    Action::Snap,
    Action::Group,
    Action::Ungroup,
    Action::Invert,
    Action::Upstream,
    Action::Downstream,
    Action::FitCanvas,
    Action::Delete,
    Action::SelectAll,
    Action::FitSelection,
    Action::FitAll,
    Action::ConnectedSearch,
    Action::NodeSearch,
    Action::CommandSearch,
    Action::NextNode,
    Action::PreviousNode,
    Action::Help,
];

impl Action {
    fn id(self) -> &'static str {
        match self {
            Self::Save => "project.save",
            Self::SaveAs => "project.save_as",
            Self::Open => "project.open",
            Self::Find => "project.find",
            Self::Undo => "edit.undo",
            Self::Redo => "edit.redo",
            Self::Duplicate => "edit.duplicate",
            Self::RepeatAdd => "edit.repeat_add",
            Self::ToggleOff => "edit.toggle_off",
            Self::TogglePreview => "edit.toggle_preview",
            Self::Snap => "view.snap",
            Self::Group => "edit.group",
            Self::Ungroup => "edit.ungroup",
            Self::Invert => "edit.invert_selection",
            Self::Upstream => "edit.select_upstream",
            Self::Downstream => "edit.select_downstream",
            Self::FitCanvas => "view.canvas_fit",
            Self::Delete => "edit.delete",
            Self::SelectAll => "edit.select_all",
            Self::FitSelection => "view.fit_selection",
            Self::FitAll => "view.fit",
            Self::ConnectedSearch => "search.connected",
            Self::NodeSearch => "search.nodes",
            Self::CommandSearch => "search.commands",
            Self::NextNode => "edit.select_next",
            Self::PreviousNode => "edit.select_previous",
            Self::Help => "help.dictionary",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Save => "保存",
            Self::SaveAs => "名前を付けて保存",
            Self::Open => "作品を開く",
            Self::Find => "作品内検索",
            Self::Undo => "元に戻す",
            Self::Redo => "やり直す",
            Self::Duplicate => "選択ノードを複製",
            Self::RepeatAdd => "直前のノード種類を追加",
            Self::ToggleOff => "選択ノードの有効・無効",
            Self::TogglePreview => "選択ノードのプレビュー",
            Self::Snap => "格子への吸着",
            Self::Group => "グループを作成",
            Self::Ungroup => "グループを解除",
            Self::Invert => "選択を反転",
            Self::Upstream => "上流ノードへ選択移動",
            Self::Downstream => "下流ノードへ選択移動",
            Self::FitCanvas => "キャンバス全体表示",
            Self::Delete => "選択ノードを削除",
            Self::SelectAll => "すべて選択",
            Self::FitSelection => "選択にズーム",
            Self::FitAll => "全体表示",
            Self::ConnectedSearch => "接続するノードを検索",
            Self::NodeSearch => "ノード検索",
            Self::CommandSearch => "コマンド検索",
            Self::NextNode => "次のノードを選択",
            Self::PreviousNode => "前のノードを選択",
            Self::Help => "ノード辞典",
        }
    }

    fn defaults(self) -> &'static [Chord] {
        match self {
            Self::Save => const { &[Chord::new(Key::S, Mods::Command)] },
            Self::SaveAs => const { &[Chord::new(Key::S, Mods::CommandShift)] },
            Self::Open => const { &[Chord::new(Key::O, Mods::Command)] },
            Self::Find => const { &[Chord::new(Key::F, Mods::Command)] },
            Self::Undo => const { &[Chord::new(Key::Z, Mods::Command)] },
            Self::Redo => {
                const {
                    &[
                        Chord::new(Key::Z, Mods::CommandShift),
                        Chord::new(Key::Y, Mods::Command),
                    ]
                }
            }
            Self::Duplicate => const { &[Chord::new(Key::D, Mods::Command)] },
            Self::RepeatAdd => const { &[Chord::new(Key::R, Mods::Command)] },
            Self::ToggleOff => const { &[Chord::new(Key::E, Mods::Command)] },
            Self::TogglePreview => const { &[Chord::new(Key::Q, Mods::Command)] },
            Self::Snap => const { &[Chord::new(Key::G, Mods::CommandShift)] },
            Self::Group => const { &[Chord::new(Key::G, Mods::Command)] },
            Self::Ungroup => const { &[Chord::new(Key::U, Mods::CommandShift)] },
            Self::Invert => const { &[Chord::new(Key::I, Mods::Command)] },
            Self::Upstream => const { &[Chord::new(Key::ArrowLeft, Mods::Command)] },
            Self::Downstream => const { &[Chord::new(Key::ArrowRight, Mods::Command)] },
            Self::FitCanvas => const { &[Chord::new(Key::Home, Mods::Plain)] },
            Self::Delete => {
                const {
                    &[
                        Chord::new(Key::Delete, Mods::Plain),
                        Chord::new(Key::Backspace, Mods::Plain),
                    ]
                }
            }
            Self::SelectAll => const { &[Chord::new(Key::A, Mods::Command)] },
            Self::FitSelection => const { &[Chord::new(Key::F, Mods::Shift)] },
            Self::FitAll => const { &[Chord::new(Key::F, Mods::Plain)] },
            Self::ConnectedSearch => const { &[Chord::new(Key::K, Mods::CommandShift)] },
            Self::NodeSearch => const { &[Chord::new(Key::K, Mods::Command)] },
            Self::CommandSearch => const { &[Chord::new(Key::P, Mods::CommandShift)] },
            Self::NextNode => const { &[Chord::new(Key::PageDown, Mods::Command)] },
            Self::PreviousNode => const { &[Chord::new(Key::PageUp, Mods::Command)] },
            Self::Help => const { &[Chord::new(Key::F1, Mods::Plain)] },
        }
    }

    // Preserve the established document shortcuts even when a text field owns
    // focus. Reassigned chords are not allowed to steal input from that field.
    fn default_allowed_in_text(self) -> bool {
        matches!(self, Self::Save | Self::SaveAs | Self::Open | Self::Find)
    }
}

// Only command-modified letter chords may be assigned. Native clipboard
// shortcuts (C/V/X), quick export (Ctrl+Shift+E), and all local gesture keys
// (Tab, Space, arrows, Escape, etc.) remain owned by the existing handlers.
fn choices() -> Vec<Chord> {
    let keys = [
        Key::A,
        Key::B,
        Key::D,
        Key::E,
        Key::F,
        Key::G,
        Key::H,
        Key::I,
        Key::J,
        Key::K,
        Key::L,
        Key::M,
        Key::N,
        Key::O,
        Key::P,
        Key::Q,
        Key::R,
        Key::S,
        Key::T,
        Key::U,
        Key::W,
        Key::Y,
        Key::Z,
    ];
    keys.into_iter()
        .flat_map(|key| {
            [
                Chord::new(key, Mods::Command),
                Chord::new(key, Mods::CommandShift),
            ]
        })
        .filter(|chord| *chord != Chord::new(Key::E, Mods::CommandShift))
        .collect()
}

#[derive(Clone, Default)]
pub(super) struct Bindings {
    // Absent = defaults (including aliases); None = explicitly disabled.
    overrides: BTreeMap<Action, Option<Chord>>,
    composing: bool,
    pub(super) ime_blocked: bool,
}

impl Bindings {
    pub(super) fn load(settings: &SettingsSnapshot) -> (Self, Option<String>) {
        let Some(text) = settings.get("keyboard_bindings") else {
            return (Self::default(), None);
        };
        match Self::decode(&text) {
            Ok(bindings) => (bindings, None),
            Err(error) => (Self::default(), Some(error)),
        }
    }

    fn decode(text: &str) -> Result<Self, String> {
        let saved: BTreeMap<String, String> =
            serde_json::from_str(text).map_err(|_| "ショートカット設定が正しくありません。")?;
        let mut result = Self::default();
        let choices = choices();
        for (id, value) in saved {
            let action = ALL
                .iter()
                .copied()
                .find(|action| action.id() == id)
                .ok_or_else(|| format!("不明な操作ID: {id}"))?;
            let chord = if value == "disabled" {
                None
            } else {
                Some(
                    choices
                        .iter()
                        .copied()
                        .find(|chord| chord.label() == value)
                        .ok_or_else(|| format!("使用できないキー: {value}"))?,
                )
            };
            result.overrides.insert(action, chord);
        }
        result.validate()?;
        Ok(result)
    }

    fn encode(&self) -> Result<String, String> {
        let values: BTreeMap<_, _> = self
            .overrides
            .iter()
            .map(|(action, chord)| {
                (
                    action.id(),
                    chord.map_or_else(|| "disabled".to_owned(), Chord::label),
                )
            })
            .collect();
        serde_json::to_string(&values).map_err(|error| error.to_string())
    }

    fn effective(&self, action: Action) -> &[Chord] {
        match self.overrides.get(&action) {
            None => action.defaults(),
            Some(Some(chord)) => std::slice::from_ref(chord),
            Some(None) => &[],
        }
    }

    /// Current key text for `action`, for tooltips and hints. None when unassigned.
    pub(super) fn hint(&self, action: Action) -> Option<String> {
        let labels: Vec<_> = self.effective(action).iter().map(|c| c.label()).collect();
        (!labels.is_empty()).then(|| labels.join(" / "))
    }

    /// History menus use the same labels as Settings. Keep Ctrl+Y as the
    /// compact default Redo hint; Ctrl+Shift+Z remains active as its alias.
    pub(super) fn history_shortcut_label(&self, action: Action) -> Option<String> {
        let effective = self.effective(action);
        let preferred = match action {
            Action::Redo => effective.last(),
            _ => effective.first(),
        };
        preferred.map(|chord| chord.label())
    }

    fn validate(&self) -> Result<(), String> {
        for (index, action) in ALL.iter().copied().enumerate() {
            for other in ALL[index + 1..].iter().copied() {
                for chord in self.effective(action) {
                    if self.effective(other).contains(chord) {
                        return Err(format!(
                            "{} は「{}」と「{}」で重複しています。",
                            chord.label(),
                            action.label(),
                            other.label()
                        ));
                    }
                }
            }
        }
        Ok(())
    }

    pub(super) fn assign(
        &mut self,
        action: Action,
        choice: Option<Option<Chord>>,
    ) -> Result<(), String> {
        if let Some(Some(chord)) = choice
            && !choices().contains(&chord)
        {
            return Err("このキーは変更できません。".into());
        }
        let mut candidate = self.clone();
        match choice {
            None => {
                candidate.overrides.remove(&action);
            }
            Some(chord) => {
                candidate.overrides.insert(action, chord);
            }
        }
        candidate.validate()?;
        self.overrides = candidate.overrides;
        Ok(())
    }

    pub(super) fn observe_frame(&mut self, ctx: &egui::Context) {
        self.ime_blocked = ctx.input(|input| {
            if !input.focused {
                self.composing = false;
                return true;
            }
            let mut event_seen = false;
            for event in &input.events {
                if let Event::Ime(ime) = event {
                    event_seen = true;
                    match ime {
                        egui::ImeEvent::Preedit(text) => self.composing = !text.is_empty(),
                        egui::ImeEvent::Commit(_) | egui::ImeEvent::Disabled => {
                            self.composing = false;
                        }
                        egui::ImeEvent::Enabled => {}
                    }
                }
            }
            event_seen || self.composing
        });
    }

    pub(super) fn take(&self, ctx: &egui::Context, action: Action, text_owned: bool) -> bool {
        if self.ime_blocked
            || (text_owned
                && (!action.default_allowed_in_text() || self.overrides.contains_key(&action)))
        {
            return false;
        }
        let chords = self.effective(action);
        ctx.input_mut(|input| {
            take_matching(input, |key, mods| {
                chords.iter().any(|chord| chord.matches(key, mods))
            })
        })
    }

    fn persist(&self) -> Result<(), String> {
        ui_polish::save_setting_line(&format!("keyboard_bindings={}", self.encode()?))
    }

    // Changes apply only after both validation and the existing atomic settings write.
    pub(super) fn editor(&mut self, ui: &mut egui::Ui) -> Result<(), String> {
        if ui.button("すべて既定に戻す").clicked() {
            let mut candidate = self.clone();
            candidate.overrides.clear();
            candidate.persist()?;
            self.overrides.clear();
        }
        ui.label("競合するキーは設定できません。変更・解除は即時保存します。");
        ui.label("文字入力中は既定の保存・開く・作品内検索だけが有効です。");
        let choices = choices();
        let mut requested = None;
        egui::Grid::new("keyboard_binding_editor")
            .num_columns(2)
            .spacing([8., 6.])
            .show(ui, |ui| {
                for action in ALL.iter().copied() {
                    ui.label(action.label()).on_hover_text(action.id());
                    let original = self.overrides.get(&action).copied();
                    let mut choice = original;
                    let default = action
                        .defaults()
                        .iter()
                        .map(|chord| chord.label())
                        .collect::<Vec<_>>()
                        .join(" / ");
                    let label = match choice {
                        None => format!("既定: {default}"),
                        Some(None) => "未割り当て".to_owned(),
                        Some(Some(chord)) => chord.label(),
                    };
                    egui::ComboBox::from_id_salt(("keyboard_binding", action.id()))
                        .selected_text(label)
                        .width(165.)
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut choice, None, format!("既定: {default}"));
                            ui.selectable_value(&mut choice, Some(None), "未割り当て");
                            for chord in &choices {
                                ui.selectable_value(&mut choice, Some(Some(*chord)), chord.label());
                            }
                        });
                    if choice != original {
                        requested = Some((action, choice));
                    }
                    ui.end_row();
                }
            });
        if let Some((action, choice)) = requested {
            let mut candidate = self.clone();
            candidate.assign(action, choice)?;
            candidate.persist()?;
            self.overrides = candidate.overrides;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(key: Key, modifiers: Modifiers) -> Event {
        Event::Key {
            key,
            physical_key: Some(key),
            modifiers,
            pressed: true,
            repeat: false,
        }
    }

    #[test]
    fn defaults_are_unique_and_have_stable_ids() {
        let bindings = Bindings::default();
        assert!(bindings.validate().is_ok());
        let ids: std::collections::BTreeSet<_> = ALL.iter().map(|action| action.id()).collect();
        assert_eq!(ids.len(), ALL.len());
    }

    #[test]
    fn overrides_are_transactional_and_round_trip() {
        let mut bindings = Bindings::default();
        let old = bindings.encode().unwrap();
        let occupied = Chord::new(Key::S, Mods::Command);
        assert!(
            bindings
                .assign(Action::Duplicate, Some(Some(occupied)))
                .is_err()
        );
        assert_eq!(bindings.encode().unwrap(), old);
        let custom = Chord::new(Key::J, Mods::Command);
        bindings
            .assign(Action::Duplicate, Some(Some(custom)))
            .unwrap();
        bindings.assign(Action::Redo, Some(None)).unwrap();
        let restored = Bindings::decode(&bindings.encode().unwrap()).unwrap();
        assert_eq!(restored.effective(Action::Duplicate), &[custom]);
        assert!(restored.effective(Action::Redo).is_empty());
        bindings.assign(Action::Redo, None).unwrap();
        assert_eq!(bindings.effective(Action::Redo), Action::Redo.defaults());
        assert!(Bindings::decode(r#"{"edit.duplicate":"Ctrl+S"}"#).is_err());
        assert!(Bindings::decode(r#"{"edit.duplicate":"Ctrl+Shift+E"}"#).is_err());
        assert!(Bindings::decode(r#"{"edit.duplicate":"Ctrl+C"}"#).is_err());
        assert!(Bindings::decode(r#"{"unknown":"disabled"}"#).is_err());
    }

    #[test]
    fn hints_follow_the_effective_binding() {
        let mut bindings = Bindings::default();
        assert_eq!(bindings.hint(Action::ToggleOff).as_deref(), Some("Ctrl+E"));
        let custom = Chord::new(Key::J, Mods::Command);
        bindings
            .assign(Action::ToggleOff, Some(Some(custom)))
            .unwrap();
        assert_eq!(bindings.hint(Action::ToggleOff).as_deref(), Some("Ctrl+J"));
        bindings.assign(Action::ToggleOff, Some(None)).unwrap();
        assert_eq!(bindings.hint(Action::ToggleOff), None);
    }

    #[test]
    fn exact_modifiers_and_consumption_are_event_based() {
        let ctx = egui::Context::default();
        let mut bindings = Bindings::default();
        let events = vec![
            key(Key::G, Modifiers::COMMAND | Modifiers::SHIFT),
            key(Key::G, Modifiers::COMMAND | Modifiers::ALT),
            key(Key::Delete, Modifiers::SHIFT),
        ];
        let _ = ctx.run(
            egui::RawInput {
                events,
                focused: true,
                ..Default::default()
            },
            |ctx| {
                bindings.observe_frame(ctx);
                assert!(!bindings.take(ctx, Action::Group, false));
                assert!(bindings.take(ctx, Action::Snap, false));
                assert!(!bindings.take(ctx, Action::Snap, false));
                assert!(!bindings.take(ctx, Action::Delete, false));
                assert_eq!(ctx.input(|i| i.events.len()), 2);
            },
        );
    }

    #[test]
    fn text_focus_and_ime_protect_local_commands() {
        let ctx = egui::Context::default();
        let mut bindings = Bindings::default();
        let events = vec![
            key(Key::D, Modifiers::COMMAND),
            key(Key::S, Modifiers::COMMAND),
        ];
        let _ = ctx.run(
            egui::RawInput {
                events,
                focused: true,
                ..Default::default()
            },
            |ctx| {
                bindings.observe_frame(ctx);
                assert!(!bindings.take(ctx, Action::Duplicate, true));
                assert!(bindings.take(ctx, Action::Save, true));
            },
        );
        let events = vec![
            Event::Ime(egui::ImeEvent::Preedit("に".into())),
            key(Key::S, Modifiers::COMMAND),
        ];
        let _ = ctx.run(
            egui::RawInput {
                events,
                focused: true,
                ..Default::default()
            },
            |ctx| {
                bindings.observe_frame(ctx);
                assert!(!bindings.take(ctx, Action::Save, false));
            },
        );
        let _ = ctx.run(
            egui::RawInput {
                events: vec![key(Key::D, Modifiers::COMMAND)],
                focused: true,
                ..Default::default()
            },
            |ctx| {
                bindings.observe_frame(ctx);
                assert!(!bindings.take(ctx, Action::Duplicate, false));
            },
        );
    }
}
