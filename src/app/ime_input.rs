//! Keep egui's mutable preedit buffer out of committed application data.
use eframe::egui::{self, Event, ImeEvent, Key};

#[derive(Default, Debug)]
struct Composition {
    active: bool,
    guarded: bool,
    canceled: bool,
}

impl Composition {
    fn scan(active: bool, focused: bool, events: &[Event]) -> Self {
        let mut state = Self {
            active,
            guarded: active,
            canceled: false,
        };
        for event in events {
            match event {
                Event::Ime(ime) => {
                    state.guarded = true;
                    match ime {
                        ImeEvent::Enabled => {}
                        ImeEvent::Preedit(_) => state.active = true,
                        ImeEvent::Commit(text) => {
                            state.canceled = text.is_empty() && state.active;
                            state.active = false;
                        }
                        ImeEvent::Disabled => {
                            state.canceled |= state.active;
                            state.active = false;
                        }
                    }
                }
                Event::WindowFocused(false) => {
                    state.canceled |= state.active;
                    state.active = false;
                    state.guarded = true;
                }
                _ => {}
            }
        }
        if !focused {
            state.canceled |= state.active;
            state.active = false;
            state.guarded = true;
        }
        state
    }
}

/// Search popups must see the original native events even if another widget
/// already consumed the mutable input queue. A terminal frame is still guarded.
pub(crate) fn search_guard(ctx: &egui::Context, active: &mut bool) -> bool {
    let state = ctx.input(|i| Composition::scan(*active, i.raw.focused, &i.raw.events));
    *active = state.active;
    // A held conversion-confirmation key must not activate the result next frame.
    ctx.input_mut(|i| {
        i.events.retain(|event| {
            !matches!(
                event,
                Event::Key {
                    key: Key::Enter | Key::Escape,
                    repeat: true,
                    ..
                }
            )
        });
    });
    state.guarded
}

/// Composition state for one identified text widget. Only the focused widget
/// consumes the raw IME events; losing focus drops a stale composition flag.
pub(crate) fn focused_guard(ctx: &egui::Context, id: egui::Id, active: &mut bool) -> bool {
    if !ctx.memory(|memory| memory.has_focus(id)) {
        *active = false;
        return false;
    }
    search_guard(ctx, active)
}

/// Per-widget composition guard stored in egui temp data. Use it before drawing
/// the widget with [`singleline`]; repeated confirmation keys are discarded and
/// the returned flag marks the composition and its terminal frame.
pub(crate) fn field_guard(ui: &egui::Ui, id: egui::Id) -> bool {
    let key = id.with("ime_active");
    let mut active = ui.data(|data| data.get_temp::<bool>(key).unwrap_or(false));
    let guarded = focused_guard(ui.ctx(), id, &mut active);
    ui.data_mut(|data| data.insert_temp(key, active));
    guarded
}

#[derive(Clone)]
struct Draft {
    base: String,
    text: String,
    frame: u64,
}

pub(crate) fn discard(ui: &mut egui::Ui, id: egui::Id) {
    discard_ctx(ui.ctx(), id);
}

pub(crate) fn discard_ctx(ctx: &egui::Context, id: egui::Id) {
    ctx.data_mut(|data| {
        data.remove::<Draft>(id.with("ime_draft"));
        data.remove::<egui::text_edit::TextEditState>(id);
        data.remove::<bool>(id.with("ime_active"));
    });
}

/// Draw the ordinary native TextEdit against a temporary buffer. Only ordinary
/// edits or completed compositions are published to the caller. The widget, not
/// NODES, lays out the preedit and provides the platform candidate anchor.
pub(crate) fn singleline(
    ui: &mut egui::Ui,
    id: egui::Id,
    value: &str,
    add: impl FnOnce(&mut egui::Ui, &mut String, egui::Id) -> egui::Response,
) -> (egui::Response, Option<String>) {
    text_field(ui, id, value, false, add)
}

/// Draw a native multiline TextEdit with the same IME isolation as
/// [`singleline`]. Set `lock_tab` to preserve a code editor's Tab focus lock;
/// ordinary multiline fields leave Tab as focus navigation.
pub(crate) fn multiline(
    ui: &mut egui::Ui,
    id: egui::Id,
    value: &str,
    lock_tab: bool,
    add: impl FnOnce(&mut egui::Ui, &mut String, egui::Id) -> egui::Response,
) -> (egui::Response, Option<String>) {
    text_field(ui, id, value, lock_tab, add)
}

fn text_field(
    ui: &mut egui::Ui,
    id: egui::Id,
    value: &str,
    lock_tab: bool,
    add: impl FnOnce(&mut egui::Ui, &mut String, egui::Id) -> egui::Response,
) -> (egui::Response, Option<String>) {
    let frame = ui.ctx().cumulative_frame_nr();
    let focused = ui.memory(|memory| memory.has_focus(id));
    let draft = ui.data(|data| data.get_temp::<Draft>(id.with("ime_draft")));
    let valid = draft.as_ref().is_some_and(|draft| {
        focused && draft.base == value && frame.saturating_sub(draft.frame) <= 1
    });
    if draft.is_some() && !valid {
        discard(ui, id);
    }
    let mut text = if valid {
        draft.expect("validated draft").text
    } else {
        value.to_owned()
    };
    let (state, escape) = ui.input(|i| {
        let events = if focused {
            i.raw.events.as_slice()
        } else {
            &[]
        };
        (
            Composition::scan(valid, i.raw.focused, events),
            events.iter().any(|event| {
                matches!(
                    event,
                    Event::Key {
                        key: Key::Escape,
                        pressed: true,
                        repeat: false,
                        ..
                    }
                )
            }),
        )
    });
    if focused && state.guarded {
        // The OS has already received these keys. Do not let the app's edit
        // widget surrender focus, insert a newline or move the preedit cursor.
        ui.input_mut(|i| {
            i.events.retain(|event| {
                !matches!(
                    event,
                    Event::Key {
                        key: Key::Enter
                            | Key::Escape
                            | Key::ArrowUp
                            | Key::ArrowDown
                            | Key::ArrowLeft
                            | Key::ArrowRight
                            | Key::Backspace,
                        ..
                    }
                )
            });
        });
    }
    let response = add(ui, &mut text, id);
    if response.has_focus() {
        // egui normally drops focus on Escape before widgets are drawn. Reserve
        // it here and explicitly surrender on an ordinary (non-IME) Escape.
        ui.memory_mut(|memory| {
            memory.set_focus_lock_filter(
                id,
                egui::EventFilter {
                    tab: lock_tab,
                    horizontal_arrows: true,
                    vertical_arrows: true,
                    escape: true,
                },
            );
            if escape && !state.guarded {
                memory.surrender_focus(id);
            }
        });
    }
    if state.active && response.has_focus() {
        ui.data_mut(|data| {
            data.insert_temp(
                id.with("ime_draft"),
                Draft {
                    base: value.to_owned(),
                    text,
                    frame,
                },
            );
        });
        return (response, None);
    }
    if state.canceled || (state.active && !response.has_focus()) {
        discard(ui, id);
        ui.ctx().request_repaint();
        return (response, None);
    }
    ui.data_mut(|data| data.remove::<Draft>(id.with("ime_draft")));
    let committed = (response.changed() && text != value).then_some(text);
    (response, committed)
}

pub(super) fn text_parameter(
    ui: &mut egui::Ui,
    node: u64,
    key: &str,
    value: &mut String,
    limit: usize,
) {
    let id = ui.make_persistent_id(("ime_text_parameter", node, key));
    let (_, committed) = singleline(ui, id, value, |ui, text, id| {
        ui.add(egui::TextEdit::singleline(text).id(id).char_limit(limit))
    });
    if let Some(text) = committed {
        *value = text;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ime(event: ImeEvent) -> Event {
        Event::Ime(event)
    }

    fn key(key: Key, repeat: bool) -> Event {
        Event::Key {
            key,
            physical_key: Some(key),
            pressed: true,
            repeat,
            modifiers: egui::Modifiers::NONE,
        }
    }

    #[test]
    fn preedit_persists_and_terminal_frame_remains_guarded() {
        let start = Composition::scan(
            false,
            true,
            &[
                ime(ImeEvent::Enabled),
                ime(ImeEvent::Preedit("へんかん".into())),
            ],
        );
        assert!(start.active && start.guarded);
        let idle = Composition::scan(start.active, true, &[]);
        assert!(idle.active && idle.guarded);
        let end = Composition::scan(
            idle.active,
            true,
            &[
                key(Key::Enter, false),
                ime(ImeEvent::Commit("変換".into())),
                ime(ImeEvent::Disabled),
            ],
        );
        assert!(!end.active && end.guarded && !end.canceled);
        assert!(!Composition::scan(end.active, true, &[]).guarded);
    }

    #[test]
    fn canceled_empty_preedit_and_focus_loss_are_not_commits() {
        let end = Composition::scan(
            true,
            true,
            &[
                key(Key::Escape, false),
                ime(ImeEvent::Preedit(String::new())),
                ime(ImeEvent::Disabled),
            ],
        );
        assert!(end.canceled && end.guarded && !end.active);
        let blur = Composition::scan(true, false, &[Event::WindowFocused(false)]);
        assert!(blur.canceled && blur.guarded && !blur.active);
    }

    #[test]
    fn search_guard_observes_raw_events_and_blocks_repeated_enter() {
        let ctx = egui::Context::default();
        let mut active = false;
        let run = |active: &mut bool, events: Vec<Event>, expected: bool| {
            let _ = ctx.run(
                egui::RawInput {
                    focused: true,
                    events,
                    ..Default::default()
                },
                |ctx| {
                    ctx.input_mut(|i| i.events.retain(|e| !matches!(e, Event::Ime(_))));
                    assert_eq!(search_guard(ctx, active), expected);
                    assert!(!ctx.input(|i| {
                        i.events.iter().any(|e| {
                            matches!(
                                e,
                                Event::Key {
                                    key: Key::Enter,
                                    repeat: true,
                                    ..
                                }
                            )
                        })
                    }));
                },
            );
        };
        run(&mut active, vec![ime(ImeEvent::Preedit("円".into()))], true);
        run(
            &mut active,
            vec![ime(ImeEvent::Commit("円".into())), key(Key::Enter, false)],
            true,
        );
        run(&mut active, vec![key(Key::Enter, true)], false);
    }

    struct Field {
        ctx: egui::Context,
        id: egui::Id,
        value: String,
    }

    impl Field {
        fn new() -> Self {
            let mut field = Self {
                ctx: egui::Context::default(),
                id: egui::Id::new("ime_test_field"),
                value: "A".into(),
            };
            field.run(vec![]);
            field
                .ctx
                .memory_mut(|memory| memory.request_focus(field.id));
            let output = field.run(vec![]);
            assert!(output.platform_output.ime.is_some());
            field
        }

        fn run(&mut self, events: Vec<Event>) -> egui::FullOutput {
            self.ctx.run(
                egui::RawInput {
                    focused: true,
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(640., 400.),
                    )),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let (_, committed) =
                            singleline(ui, self.id, &self.value, |ui, text, id| {
                                ui.add(egui::TextEdit::singleline(text).id(id))
                            });
                        if let Some(text) = committed {
                            self.value = text;
                        }
                    });
                },
            )
        }
    }

    #[test]
    fn native_textedit_keeps_preedit_out_of_value_and_commits_once() {
        let mut field = Field::new();
        let preedit = field.run(vec![
            ime(ImeEvent::Enabled),
            ime(ImeEvent::Preedit("にほん".into())),
        ]);
        assert_eq!(field.value, "A");
        assert!(preedit.platform_output.ime.is_some());
        field.run(vec![ime(ImeEvent::Preedit("日本".into()))]);
        field.run(vec![key(Key::Enter, false)]);
        assert_eq!(field.value, "A");
        field.run(vec![
            ime(ImeEvent::Commit("日本".into())),
            ime(ImeEvent::Disabled),
            key(Key::Enter, false),
        ]);
        assert_eq!(field.value, "A日本");
        assert!(field.ctx.memory(|memory| memory.has_focus(field.id)));
        field.run(vec![Event::Text("B".into())]);
        assert_eq!(field.value, "A日本B");
    }

    #[test]
    fn native_textedit_cancellation_keeps_the_old_value_and_focus() {
        let mut field = Field::new();
        field.run(vec![
            ime(ImeEvent::Enabled),
            ime(ImeEvent::Preedit("未確定".into())),
        ]);
        field.run(vec![
            key(Key::Escape, false),
            ime(ImeEvent::Preedit(String::new())),
            ime(ImeEvent::Disabled),
        ]);
        assert_eq!(field.value, "A");
        assert!(field.ctx.memory(|memory| memory.has_focus(field.id)));
        // Release the cancellation key first: egui reports a second press of a
        // key that is still held as a repeat, which the guard deliberately ignores.
        field.run(vec![Event::Key {
            key: Key::Escape,
            physical_key: Some(Key::Escape),
            pressed: false,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }]);
        field.run(vec![key(Key::Escape, false)]);
        assert!(!field.ctx.memory(|memory| memory.has_focus(field.id)));
    }
}
