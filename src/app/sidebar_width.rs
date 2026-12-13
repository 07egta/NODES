//! Sidebar layout bounds in egui points (DPI-independent logical units).
//! Keep this independent of docking, project persistence and canvas transforms.

use eframe::egui;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct SidebarBounds {
    pub min: f32,
    pub max: f32,
    pub initial: f32,
}

impl SidebarBounds {
    fn new(available: f32, minimum: f32, preferred: f32, fraction: f32, cap: f32) -> Self {
        let available = if available.is_finite() {
            available.max(0.0)
        } else {
            0.0
        };
        // Never advertise a minimum larger than the physical space left for
        // the panel. Keep a small center area even on a compact viewport.
        let max = (available - CANVAS_RESERVE).max(0.0).min(cap);
        let min = minimum.min(max);
        let initial = (available * fraction).min(preferred).clamp(min, max);
        Self { min, max, initial }
    }

    pub(super) fn range(self) -> egui::Rangef {
        egui::Rangef::new(self.min, self.max)
    }
}

const CANVAS_RESERVE: f32 = 120.0;

pub(super) fn library(remaining: f32) -> SidebarBounds {
    SidebarBounds::new(remaining, 140.0, 205.0, 0.33, 290.0)
}

pub(super) fn workspace(remaining: f32) -> SidebarBounds {
    SidebarBounds::new(remaining, 150.0, 850.0, 0.42, 850.0)
}

/// Retain the pre-shrink user drag preference while egui clamps a panel.
/// A constrained-width panel is not an intentional user resize.
#[derive(Default)]
pub(super) struct SidebarWidths {
    library: Option<f32>,
    workspace: Option<f32>,
    last_library_bounds: Option<SidebarBounds>,
    last_workspace_bounds: Option<SidebarBounds>,
    library_visible_last_frame: bool,
    workspace_visible_last_frame: bool,
    library_restore_pending: bool,
    workspace_restore_pending: bool,
}

impl SidebarWidths {
    pub(super) fn hidden(&mut self, name: &'static str) {
        if name == "library" {
            self.library_visible_last_frame = false;
            self.library_restore_pending = true;
        } else {
            self.workspace_visible_last_frame = false;
            self.workspace_restore_pending = true;
        }
    }

    pub(super) fn prepare(
        &mut self,
        ctx: &egui::Context,
        name: &'static str,
        bounds: SidebarBounds,
    ) {
        let (stored, previous_bounds, was_visible, restore_pending) = if name == "library" {
            (
                &mut self.library,
                &mut self.last_library_bounds,
                &mut self.library_visible_last_frame,
                &mut self.library_restore_pending,
            )
        } else {
            (
                &mut self.workspace,
                &mut self.last_workspace_bounds,
                &mut self.workspace_visible_last_frame,
                &mut self.workspace_restore_pending,
            )
        };
        let id = egui::Id::new(name);
        if let Some(mut state) = egui::containers::panel::PanelState::load(ctx, id) {
            let observed = state.size().x;
            let dragged = ctx
                .read_response(id.with("__resize"))
                .is_some_and(|response| response.dragged());
            // Only accept widths recorded during an unconstrained previous
            // frame. If a resize happened while screen width was restricted,
            // preserve the last known user preference.
            if *was_visible
                && let Some(old) = *previous_bounds
                && observed.is_finite()
                && old.max - old.min > 0.5
                && observed >= old.min
                && observed <= old.max
                && (dragged || !stored.is_some_and(|saved| saved > old.max))
                && (dragged || !*restore_pending)
            {
                *stored = Some(observed);
            }
            if !dragged
                && let Some(preference) = *stored
                && preference.is_finite()
                && bounds.max >= preference
                && bounds.min <= preference
                && (observed - preference).abs() > 0.5
            {
                if name == "library" {
                    state.rect.max.x = state.rect.min.x + preference;
                } else {
                    state.rect.min.x = state.rect.max.x - preference;
                }
                ctx.data_mut(|data| data.insert_persisted(id, state));
                *restore_pending = false;
            } else if !stored.is_some_and(|saved| saved > bounds.max) {
                *restore_pending = false;
            }
        }
        *previous_bounds = Some(bounds);
        *was_visible = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn screen_size_fixtures() {
        let cases: serde_json::Value = serde_json::from_str(include_str!(
            "../../tests/fixtures/sidebar_screen_sizes.json"
        ))
        .expect("fixture JSON");
        for case in cases.as_array().expect("fixture array") {
            let width = case["screen_px"].as_f64().unwrap() as f32
                / case["pixels_per_point"].as_f64().unwrap() as f32;
            let layout = case["panel"].as_str().unwrap();
            let bounds = if layout == "library" {
                library(width)
            } else {
                workspace(width)
            };
            let expected = &case["expected"];
            let check = |field: &str, actual: f32| {
                let want = expected[field].as_f64().unwrap() as f32;
                assert!(
                    (actual - want).abs() < 0.01,
                    "{}: {} actual={} expected={}",
                    case["id"],
                    field,
                    actual,
                    want
                );
            };
            check("min", bounds.min);
            check("max", bounds.max);
            check("initial", bounds.initial);
            assert!(bounds.min <= bounds.initial && bounds.initial <= bounds.max);
            assert!(bounds.max <= (width - CANVAS_RESERVE).max(0.0));
        }
    }

    #[test]
    fn actual_egui_sidepanel_respects_screen_and_dpi_bounds() {
        let ctx = egui::Context::default();
        let cases: serde_json::Value = serde_json::from_str(include_str!(
            "../../tests/fixtures/sidebar_screen_sizes.json"
        ))
        .expect("fixture JSON");
        for (index, case) in cases.as_array().unwrap().iter().enumerate() {
            let physical_width = case["screen_px"].as_f64().unwrap() as f32;
            let ppp = case["pixels_per_point"].as_f64().unwrap() as f32;
            let logical_width = physical_width / ppp;
            let bounds = if case["panel"] == "library" {
                library(logical_width)
            } else {
                workspace(logical_width)
            };
            let panel_id = format!("fixture-panel-{index}");
            let mut got = 0.0;
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(logical_width, 480.0),
                    )),
                    ..Default::default()
                },
                |ctx| {
                    let panel = if case["panel"] == "library" {
                        egui::SidePanel::left(egui::Id::new(&panel_id))
                    } else {
                        egui::SidePanel::right(egui::Id::new(&panel_id))
                    };
                    panel
                        .default_width(bounds.initial)
                        .width_range(bounds.range())
                        .resizable(true)
                        .show(ctx, |ui| {
                            // Exercise panel geometry, not text's minimum content width.
                            ui.allocate_space(egui::vec2(1.0, 1.0));
                        });
                    egui::CentralPanel::default().show(ctx, |_ui| {});
                    got = egui::containers::panel::PanelState::load(ctx, egui::Id::new(&panel_id))
                        .unwrap()
                        .size()
                        .x;
                },
            );
            assert!(
                got >= bounds.min - 1.0 && got <= bounds.max + 1.0,
                "case {} actual={got} limits={bounds:?}",
                case["id"]
            );
        }
    }

    #[test]
    fn resizing_window_does_not_convert_automatic_clamp_into_user_preference() {
        let ctx = egui::Context::default();
        let id = egui::Id::new("library");
        let state_with_width = |width: f32| egui::containers::panel::PanelState {
            rect: egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width, 300.)),
        };
        ctx.data_mut(|data| data.insert_persisted(id, state_with_width(260.)));
        let mut widths = SidebarWidths::default();
        widths.prepare(&ctx, "library", library(1200.));
        widths.prepare(&ctx, "library", library(1200.));
        // The frame shrinks first; egui applies the new range during show().
        widths.prepare(&ctx, "library", library(300.));
        ctx.data_mut(|data| data.insert_persisted(id, state_with_width(180.)));
        widths.prepare(&ctx, "library", library(300.));
        // Growing the window restores the last unconstrained drag width.
        widths.prepare(&ctx, "library", library(1200.));
        assert_eq!(
            egui::containers::panel::PanelState::load(&ctx, id)
                .unwrap()
                .size()
                .x,
            260.
        );
        // An intentional change at full size becomes the new preference.
        ctx.data_mut(|data| data.insert_persisted(id, state_with_width(275.)));
        widths.prepare(&ctx, "library", library(1200.));
        widths.prepare(&ctx, "library", library(300.));
        ctx.data_mut(|data| data.insert_persisted(id, state_with_width(180.)));
        widths.prepare(&ctx, "library", library(1200.));
        assert_eq!(
            egui::containers::panel::PanelState::load(&ctx, id)
                .unwrap()
                .size()
                .x,
            275.
        );
    }

    #[test]
    fn workspace_right_edge_and_drag_width_survive_compact_collapse() {
        let ctx = egui::Context::default();
        let id = egui::Id::new("workspace");
        let original = egui::containers::panel::PanelState {
            rect: egui::Rect::from_min_size(egui::pos2(900., 0.), egui::vec2(370., 300.)),
        };
        ctx.data_mut(|data| data.insert_persisted(id, original));
        let mut widths = SidebarWidths::default();
        widths.prepare(&ctx, "workspace", workspace(1200.));
        widths.prepare(&ctx, "workspace", workspace(1200.));
        widths.hidden("workspace");
        let compact = egui::containers::panel::PanelState {
            rect: egui::Rect::from_min_size(egui::pos2(1100., 0.), egui::vec2(150., 300.)),
        };
        ctx.data_mut(|data| data.insert_persisted(id, compact));
        widths.prepare(&ctx, "workspace", workspace(300.));
        assert_eq!(
            egui::containers::panel::PanelState::load(&ctx, id)
                .unwrap()
                .rect,
            compact.rect
        );
        widths.prepare(&ctx, "workspace", workspace(1200.));
        let restored = egui::containers::panel::PanelState::load(&ctx, id).unwrap();
        assert_eq!(restored.rect.width(), 370.);
        assert_eq!(restored.rect.right(), compact.rect.right());
    }

    #[test]
    fn hide_show_restores_native_panel_state_without_resizing_other_panels() {
        let ctx = egui::Context::default();
        let id = egui::Id::new("library");
        let right = egui::Id::new("workspace");
        let initial = egui::containers::panel::PanelState {
            rect: egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(260., 300.)),
        };
        let right_state = egui::containers::panel::PanelState {
            rect: egui::Rect::from_min_size(egui::pos2(900., 0.), egui::vec2(300., 300.)),
        };
        ctx.data_mut(|data| {
            data.insert_persisted(id, initial);
            data.insert_persisted(right, right_state);
        });
        let mut widths = SidebarWidths::default();
        widths.prepare(&ctx, "library", library(1200.));
        // The next visible frame would observe the user-sized 260 pt width.
        widths.prepare(&ctx, "library", library(1200.));
        widths.hidden("library");
        // egui temporarily writes a narrower panel during window shrink.
        let shrunk = egui::containers::panel::PanelState {
            rect: egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(140., 300.)),
        };
        ctx.data_mut(|data| data.insert_persisted(id, shrunk));
        widths.prepare(&ctx, "library", library(300.));
        assert_eq!(
            egui::containers::panel::PanelState::load(&ctx, id)
                .unwrap()
                .size()
                .x,
            140.,
        );
        // After returning to a wide window, the user's 260-point drag resumes.
        widths.prepare(&ctx, "library", library(1200.));
        let got = egui::containers::panel::PanelState::load(&ctx, id).unwrap();
        assert_eq!(got.size().x, 260.);
        assert_eq!(
            egui::containers::panel::PanelState::load(&ctx, right)
                .unwrap()
                .rect,
            right_state.rect
        );
    }
}
