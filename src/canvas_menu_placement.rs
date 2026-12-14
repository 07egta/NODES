//! Context-menu presentation constraints only. The existing egui Popup and
//! Area implement the actual screen-edge flip/clamp; this module limits
//! unusually wide text and validates their coordinate contracts.
use eframe::egui::{self, Rect};
#[cfg(test)]
use eframe::egui::{RectAlign, Vec2};

/// Keep a long (possibly Japanese) menu label from demanding more width
/// than this viewport can display. Values are egui logical points, not pixels.
/// Popups must still be placed by egui's native RectAlign/Area path.
pub(super) fn menu_max_width(viewport: Rect) -> f32 {
    (viewport.width() - 16.0).max(1.0)
}

/// Apply a presentation-only maximum width so long labels do not set a
/// larger *minimum* width in compact windows. egui keeps ownership of layout,
/// wrapping and clamping; command routing and popup state are unchanged.
pub(super) fn constrain_menu(ui: &mut egui::Ui) {
    // Only ever lower the menu's own maximum: raising it to the viewport would
    // stretch every justified menu button and move the popup between frames.
    let width = menu_max_width(ui.ctx().content_rect()).min(ui.max_rect().width());
    ui.set_max_width(width);
}

/// Pure reference oracle for the platform-independent egui placement path.
/// Respect the same alternatives as egui Popup: preferred, symmetries,
/// then MENU_ALIGNS. If no full fit is possible, egui Area constrains the
/// resulting popup rectangle to the active viewport. Tall menu scrolling and
/// the actual text layout need separate GUI acceptance.
#[cfg(test)]
fn expected_popup_rect(viewport: Rect, anchor: Rect, size: Vec2, preferred: RectAlign) -> Rect {
    let fit = RectAlign::find_best_align(
        std::iter::once(preferred)
            .chain(preferred.symmetries())
            .chain(RectAlign::MENU_ALIGNS),
        viewport,
        anchor,
        0.0,
        size,
    )
    .expect("placement always has a preferred candidate");
    let proposed = fit.align_rect(&anchor, size, 0.0);
    // Approximate egui Area's final position clamp for bounded test sizes.
    Rect::from_min_size(
        egui::pos2(
            proposed
                .min
                .x
                .clamp(viewport.min.x, viewport.max.x - size.x),
            proposed
                .min
                .y
                .clamp(viewport.min.y, viewport.max.y - size.y),
        ),
        size,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect::from_min_size(egui::pos2(x, y), egui::vec2(w, h))
    }

    #[test]
    fn all_four_corners_place_within_active_viewport() {
        let vp = rect(0.0, 0.0, 900.0, 620.0);
        for (x, y) in [(1., 1.), (899., 1.), (1., 619.), (899., 619.)] {
            let actual = expected_popup_rect(
                vp,
                rect(x, y, 0.0, 0.0),
                egui::vec2(250., 175.),
                RectAlign::BOTTOM_START,
            );
            assert!(vp.contains_rect(actual), "{x} {y}: {actual:?}");
        }
    }

    #[test]
    fn submenu_flips_left_at_right_edge_and_moves_up_at_bottom() {
        let vp = rect(0., 0., 960., 700.);
        let anchor = rect(925., 650., 30., 25.);
        let size = egui::vec2(260., 145.);
        let popup = expected_popup_rect(vp, anchor, size, RectAlign::RIGHT_START);
        assert!(vp.contains_rect(popup));
        assert!(
            popup.max.x <= anchor.min.x,
            "submenu must open left: {popup:?}"
        );
        assert!(popup.max.y <= vp.max.y);
    }

    #[test]
    fn long_japanese_and_small_window_keep_width_bounded() {
        let japanese = "入力パラメータを複数の枝ごとに再構成する（詳細な日本語の操作名）";
        assert!(japanese.chars().count() > 25);
        for vp in [rect(0., 0., 420., 320.), rect(0., 0., 180., 140.)] {
            let requested_width: f32 = 600.;
            let size = egui::vec2(requested_width.min(menu_max_width(vp)), 90.);
            let placed = expected_popup_rect(
                vp,
                rect(vp.max.x - 2., vp.max.y - 2., 0., 0.),
                size,
                RectAlign::BOTTOM_START,
            );
            assert!(vp.contains_rect(placed));
            assert!(size.x <= vp.width() - 16.);
        }
    }

    #[test]
    fn secondary_monitor_negative_origin_is_not_clamped_to_primary() {
        let vp = rect(-1920., -120., 1440., 900.);
        for point in [
            egui::pos2(-1918., -118.),
            egui::pos2(-482., -118.),
            egui::pos2(-1918., 778.),
            egui::pos2(-482., 778.),
        ] {
            let result = expected_popup_rect(
                vp,
                Rect::from_min_max(point, point),
                egui::vec2(290., 180.),
                RectAlign::BOTTOM_START,
            );
            assert!(vp.contains_rect(result), "{result:?}");
            assert!(result.max.x < 0.);
        }
    }

    #[test]
    fn logical_dpi_scaling_preserves_viewport_fit() {
        for pixels_per_point in [1.0_f32, 1.25, 1.5, 2.0, 2.5] {
            let vp = rect(
                -120.,
                30.,
                1280. / pixels_per_point,
                800. / pixels_per_point,
            );
            let size = egui::vec2(
                (350. / pixels_per_point).min(menu_max_width(vp)),
                140. / pixels_per_point,
            );
            let anchor = rect(vp.max.x - 1., vp.max.y - 1., 0., 0.);
            let placed = expected_popup_rect(vp, anchor, size, RectAlign::BOTTOM_START);
            assert!(vp.contains_rect(placed), "{pixels_per_point}: {placed:?}");
        }
    }

    #[test]
    fn preferred_alignment_avoids_unnecessary_repositioning() {
        let vp = rect(0., 0., 900., 700.);
        let anchor = rect(200., 200., 0., 0.);
        let size = egui::vec2(250., 200.);
        let placed = expected_popup_rect(vp, anchor, size, RectAlign::BOTTOM_START);
        assert_eq!(placed.min, anchor.min);
    }

    #[test]
    fn menu_width_is_logical_and_nonnegative_for_tiny_viewports() {
        assert_eq!(menu_max_width(rect(0., 0., 500., 600.)), 484.);
        assert_eq!(menu_max_width(rect(-300., 80., 12., 100.)), 1.);
    }
}
