//! Explicit layout recovery. No project, setting-file, or global egui memory reset.

use eframe::egui::{self, Id, containers::panel::PanelState};

const SIDE_PANELS: [&str; 2] = ["library", "workspace"];

#[derive(Clone, Copy)]
pub(crate) enum FloatingPanel {
    Values,
    Diagnostics,
    Control,
    Help,
}

impl FloatingPanel {
    const ALL: [Self; 4] = [Self::Values, Self::Diagnostics, Self::Control, Self::Help];

    fn id(self) -> Id {
        Id::new(match self {
            Self::Values => "values_window",
            Self::Diagnostics => "graph_diagnostics",
            Self::Control => "operation_control_panel",
            Self::Help => "ヘルプ · ノード辞典",
        })
    }

    fn pending_id(self) -> Id {
        self.id().with("nodes_panel_layout_reset")
    }

    fn take_pending(self, ctx: &egui::Context) -> bool {
        ctx.data_mut(|data| {
            let key = self.pending_id();
            let pending = data.get_temp::<bool>(key).unwrap_or(false);
            data.remove::<bool>(key);
            pending
        })
    }

    /// Keep the original stable IDs and default builders in normal operation.
    /// A hidden window consumes its pending reset only the next time it is shown.
    pub(crate) fn window<'open>(self, ctx: &egui::Context) -> egui::Window<'open> {
        let (title, size, offset) = match self {
            Self::Values => ("値を見る", egui::vec2(420., 460.), 0.),
            Self::Diagnostics => ("問題と処理時間", egui::vec2(590., 460.), 12.),
            Self::Control => (
                crate::control_panel::PANEL_TITLE,
                egui::vec2(430., 360.),
                24.,
            ),
            Self::Help => ("ヘルプ · ノード辞典", egui::vec2(760., 540.), 36.),
        };
        let id = self.id();
        // Keep every floating panel reachable inside the content area (#1647).
        let mut window = egui::Window::new(title)
            .id(id)
            .constrain_to(ctx.content_rect())
            .default_size(size)
            .resizable(true);
        if matches!(self, Self::Diagnostics | Self::Control) {
            window = window.min_width(300.);
        }
        if matches!(self, Self::Help) {
            window = window.collapsible(false);
        }
        if self.take_pending(ctx) {
            // Egui 0.33.3 stores window resize state in a private type.
            // A single fixed-size pass clamps that state, without changing IDs
            // or clearing unrelated widgets' memory. The next frame is resizable.
            let rect = ctx.content_rect();
            let inset = egui::vec2(16. + offset, 56. + offset);
            let room = (rect.size() - inset - egui::vec2(24., 44.)).max(egui::vec2(32., 32.));
            window = window
                .fixed_pos(rect.min + inset)
                .fixed_size(size.min(room));
            ctx.request_repaint();
        }
        window
    }
}

pub(crate) fn reset_geometry(ctx: &egui::Context) {
    ctx.data_mut(|data| {
        // A hidden side panel still has a cached width. Forget both explicitly.
        for name in SIDE_PANELS {
            data.remove::<PanelState>(Id::new(name));
        }
        for panel in FloatingPanel::ALL {
            data.insert_temp(panel.pending_id(), true);
        }
    });
    // Only the four panel title bars, never other collapsing headers or dialogs.
    for panel in FloatingPanel::ALL {
        let id = panel.id().with("collapsing");
        if let Some(mut state) = egui::collapsing_header::CollapsingState::load(ctx, id) {
            state.set_open(true);
            state.store(ctx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(width: f32, height: f32) -> egui::RawInput {
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(width, height),
            )),
            ..Default::default()
        }
    }

    fn rect(width: f32, height: f32) -> egui::Rect {
        egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width, height))
    }

    #[test]
    fn panel_reset_forgets_only_the_two_side_panel_widths_even_when_hidden() {
        let ctx = egui::Context::default();
        let unrelated = Id::new("unrelated_dialog_state");
        ctx.data_mut(|data| {
            data.insert_persisted(
                Id::new("library"),
                PanelState {
                    rect: rect(1., 400.),
                },
            );
            data.insert_persisted(
                Id::new("workspace"),
                PanelState {
                    rect: rect(9000., 400.),
                },
            );
            data.insert_persisted(
                unrelated,
                PanelState {
                    rect: rect(123., 456.),
                },
            );
            data.insert_temp(Id::new("non_layout_preference"), 42_u32);
        });
        reset_geometry(&ctx);
        for name in SIDE_PANELS {
            assert!(PanelState::load(&ctx, Id::new(name)).is_none());
        }
        assert_eq!(
            PanelState::load(&ctx, unrelated).unwrap().size(),
            egui::vec2(123., 456.)
        );
        assert_eq!(
            ctx.data(|data| data.get_temp::<u32>(Id::new("non_layout_preference"))),
            Some(42)
        );
        // The next real egui panel render uses its new default rather than the
        // previous extreme width, including a panel hidden during the reset.
        for (width, height) in [(640., 480.), (1600., 900.)] {
            let _ = ctx.run(input(width, height), |ctx| {
                egui::SidePanel::left("library")
                    .default_width(205.)
                    .min_width(140.)
                    .max_width(290.)
                    .show(ctx, |ui| {
                        ui.label("Library");
                    });
                egui::SidePanel::right("workspace")
                    .default_width(240.)
                    .min_width(150.)
                    .max_width(850.)
                    .show(ctx, |ui| {
                        ui.label("Workspace");
                    });
            });
            for (name, max) in [("library", 290.), ("workspace", 850.)] {
                let width = PanelState::load(&ctx, Id::new(name)).unwrap().size().x;
                assert!(width > 100. && width <= max, "{name}: {width}");
            }
        }
    }

    #[test]
    fn panel_reset_reopens_collapsed_title_bars_and_is_lazy_for_hidden_windows() {
        let ctx = egui::Context::default();
        let other = Id::new("unrelated_collapsing_header");
        for id in FloatingPanel::ALL
            .into_iter()
            .map(|panel| panel.id().with("collapsing"))
            .chain([other])
        {
            let state =
                egui::collapsing_header::CollapsingState::load_with_default_open(&ctx, id, false);
            state.store(&ctx);
        }
        reset_geometry(&ctx);
        for panel in FloatingPanel::ALL {
            assert!(
                egui::collapsing_header::CollapsingState::load(&ctx, panel.id().with("collapsing"))
                    .unwrap()
                    .is_open()
            );
            assert!(panel.take_pending(&ctx));
            assert!(!panel.take_pending(&ctx));
        }
        assert!(
            !egui::collapsing_header::CollapsingState::load(&ctx, other)
                .unwrap()
                .is_open()
        );
        reset_geometry(&ctx);
        assert!(FloatingPanel::Help.take_pending(&ctx));
    }

    #[test]
    fn panel_reset_shrinks_an_extreme_floating_window_after_resolution_change() {
        let ctx = egui::Context::default();
        let panel = FloatingPanel::Values;
        let _ = ctx.run(input(2000., 1200.), |ctx| {
            egui::Window::new("fixture")
                .id(panel.id())
                .fixed_pos(egui::pos2(700., 200.))
                .fixed_size(egui::vec2(1100., 800.))
                .show(ctx, |ui| {
                    ui.allocate_space(egui::vec2(1100., 800.));
                });
        });
        let before = ctx.memory(|memory| memory.area_rect(panel.id())).unwrap();
        assert!(before.width() > 1000. && before.height() > 700.);
        reset_geometry(&ctx);
        for _ in 0..3 {
            let _ = ctx.run(input(640., 480.), |ctx| {
                panel.window(ctx).show(ctx, |ui| {
                    ui.label("Values");
                });
            });
        }
        let after = ctx.memory(|memory| memory.area_rect(panel.id())).unwrap();
        assert!(after.width() < before.width() && after.height() < before.height());
        assert!(
            rect(640., 480.).expand(1.).contains_rect(after),
            "{after:?}"
        );
        assert!(!panel.take_pending(&ctx));
        // A panel that was never opened is still pending; opening values did
        // not consume the reset intended for help/diagnostics/control.
        assert!(FloatingPanel::Help.take_pending(&ctx));
    }
}
