//! Pure Windows window-placement policy. All values use signed native screen
//! pixels, never egui points. This file also runs standalone with rustc --test.

use std::cmp::Reverse;

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(crate) struct Rect {
    pub(crate) left: i32,
    pub(crate) top: i32,
    pub(crate) right: i32,
    pub(crate) bottom: i32,
}

impl Rect {
    pub(crate) fn new(left: i32, top: i32, right: i32, bottom: i32) -> Option<Self> {
        let rect = Self {
            left,
            top,
            right,
            bottom,
        };
        let width = i64::from(right) - i64::from(left);
        let height = i64::from(bottom) - i64::from(top);
        (width > 0 && height > 0 && width <= i64::from(i32::MAX) && height <= i64::from(i32::MAX))
            .then_some(rect)
    }

    pub(crate) fn width(self) -> i32 {
        self.right - self.left
    }

    pub(crate) fn height(self) -> i32 {
        self.bottom - self.top
    }

    fn contains(self, other: Self) -> bool {
        self.left <= other.left
            && self.top <= other.top
            && self.right >= other.right
            && self.bottom >= other.bottom
    }

    fn overlap(self, other: Self) -> (i64, i64) {
        (
            (i64::from(self.right.min(other.right)) - i64::from(self.left.max(other.left))).max(0),
            (i64::from(self.bottom.min(other.bottom)) - i64::from(self.top.max(other.top))).max(0),
        )
    }

    fn distance_squared(self, other: Self) -> i128 {
        let dx = (i64::from(self.left) - i64::from(other.right))
            .max(i64::from(other.left) - i64::from(self.right))
            .max(0);
        let dy = (i64::from(self.top) - i64::from(other.bottom))
            .max(i64::from(other.top) - i64::from(self.bottom))
            .max(0);
        i128::from(dx).pow(2) + i128::from(dy).pow(2)
    }

    pub(crate) fn encode(self) -> String {
        format!("{} {} {} {}\n", self.left, self.top, self.right, self.bottom)
    }

    pub(crate) fn decode(text: &str) -> Option<Self> {
        let mut fields = text.split_ascii_whitespace();
        let left = fields.next()?.parse().ok()?;
        let top = fields.next()?.parse().ok()?;
        let right = fields.next()?.parse().ok()?;
        let bottom = fields.next()?.parse().ok()?;
        if fields.next().is_some() {
            return None;
        }
        Self::new(left, top, right, bottom)
    }
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(crate) struct Monitor {
    pub(crate) work: Rect,
    pub(crate) primary: bool,
}

/// A complete window already on a monitor is unchanged. Otherwise use the
/// largest real work-area intersection, then closest work area, then primary,
/// then coordinates for deterministic ties. Never use a virtual bounding box:
/// it contains holes in staggered monitor layouts.
pub(crate) fn fit(window: Rect, monitors: &[Monitor]) -> Option<Rect> {
    if monitors.iter().any(|m| m.work.contains(window)) {
        return Some(window);
    }
    let work = monitors
        .iter()
        .min_by_key(|m| {
            let (w, h) = window.overlap(m.work);
            (
                Reverse(w * h),
                window.distance_squared(m.work),
                !m.primary,
                m.work,
            )
        })?
        .work;
    let width = window.width().min(work.width());
    let height = window.height().min(work.height());
    let left = window.left.clamp(work.left, work.right - width);
    let top = window.top.clamp(work.top, work.bottom - height);
    Rect::new(left, top, left + width, top + height)
}

/// Require a usable portion of the top band in a single monitor work area.
/// DPI affects the size of the grab target, not the signed desktop origin.
/// A normally placed window may straddle screens during ordinary movement.
pub(crate) fn title_reachable(window: Rect, monitors: &[Monitor], dpi: u32) -> bool {
    let scale = |dip: i64| ((dip * i64::from(dpi.clamp(48, 768)) + 95) / 96) as i32;
    let band = Rect {
        bottom: window.top + window.height().min(scale(40)),
        ..window
    };
    monitors.iter().any(|monitor| {
        let (width, height) = band.overlap(monitor.work);
        width >= i64::from(scale(96).min(window.width()).min(monitor.work.width()))
            && height >= i64::from(scale(24).min(band.height()).min(monitor.work.height()))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(l: i32, t: i32, r: i32, b: i32) -> Rect {
        Rect::new(l, t, r, b).unwrap()
    }

    fn primary() -> Monitor {
        Monitor {
            work: rect(0, 0, 1920, 1040),
            primary: true,
        }
    }

    fn monitor(l: i32, t: i32, r: i32, b: i32) -> Monitor {
        Monitor {
            work: rect(l, t, r, b),
            primary: false,
        }
    }

    #[test]
    fn window_placement_negative_left_and_above_are_valid() {
        let screens = [
            primary(),
            monitor(-2560, -200, 0, 1200),
            monitor(0, -1440, 1920, 0),
        ];
        for window in [
            rect(-2200, 100, -1000, 820),
            rect(100, -1300, 1300, -580),
        ] {
            assert_eq!(fit(window, &screens), Some(window));
            assert!(title_reachable(window, &screens, 144));
            assert_eq!(Rect::decode(&window.encode()), Some(window));
        }
    }

    #[test]
    fn window_placement_unplug_and_resolution_shrink() {
        let saved = rect(-1800, 150, -600, 870);
        assert_eq!(fit(saved, &[primary()]), Some(rect(0, 150, 1200, 870)));
        let small = [monitor(0, 0, 1024, 728)];
        assert_eq!(
            fit(rect(1300, 700, 2500, 1500), &small),
            Some(rect(0, 0, 1024, 728))
        );
    }

    #[test]
    fn window_placement_gap_is_not_a_real_monitor() {
        let screens = [primary(), monitor(1920, 800, 3200, 1800)];
        let gap = rect(2200, 100, 3000, 600);
        assert!(!title_reachable(gap, &screens, 96));
        assert_eq!(fit(gap, &screens), Some(rect(2200, 800, 3000, 1300)));
    }

    #[test]
    fn window_placement_uses_largest_overlap_and_stable_ties() {
        let left = monitor(-1920, 0, 0, 1040);
        let spanning = rect(-200, 100, 1000, 800);
        assert_eq!(
            fit(spanning, &[left, primary()]),
            Some(rect(0, 100, 1200, 800))
        );
        let tie = rect(-300, 100, 300, 800);
        assert_eq!(fit(tie, &[left, primary()]), fit(tie, &[primary(), left]));
        assert_eq!(fit(tie, &[left, primary()]), Some(rect(0, 100, 600, 800)));
    }

    #[test]
    fn window_placement_title_band_scales_not_origin() {
        let left = monitor(-1920, 0, 0, 1040);
        let screens = [left];
        let window = rect(-100, 100, 700, 700);
        assert!(title_reachable(window, &screens, 96));
        assert!(!title_reachable(window, &screens, 192));
        assert_eq!(fit(window, &screens), Some(rect(-800, 100, 0, 700)));
        assert!(!title_reachable(rect(-800, -80, 0, 600), &screens, 144));
    }

    #[test]
    fn window_placement_taskbar_and_no_topology() {
        let top_bar = [monitor(0, 48, 1600, 1000)];
        let window = rect(200, 0, 1400, 720);
        assert!(!title_reachable(window, &top_bar, 96));
        assert_eq!(fit(window, &top_bar), Some(rect(200, 48, 1400, 768)));
        assert_eq!(fit(window, &[]), None);
        assert!(!title_reachable(window, &[], 96));
    }

    #[test]
    fn window_placement_rejects_invalid_and_extreme_saved_rectangles() {
        for invalid in [
            "",
            "1 2 3",
            "1 2 3 4 5",
            "1 2 1 5",
            "1 2 3 1",
            "-2147483648 0 2147483647 10",
            "NaN 0 10 10",
            "2147483648 0 20 20",
        ] {
            assert_eq!(Rect::decode(invalid), None, "{invalid}");
        }
        let extreme = rect(i32::MIN, i32::MIN, i32::MIN + 800, i32::MIN + 600);
        assert_eq!(fit(extreme, &[primary()]), Some(rect(0, 0, 800, 600)));
    }

    #[test]
    fn window_placement_fits_and_is_idempotent_over_layout_matrix() {
        let layouts = [
            vec![primary()],
            vec![primary(), monitor(-1600, -900, 0, 0)],
            vec![monitor(-800, -600, 0, 0), monitor(0, 200, 900, 700)],
        ];
        for screens in layouts {
            for x in [-4000, -1600, -20, 0, 500, 3000] {
                for y in [-3000, -900, 0, 100, 1300] {
                    for (w, h) in [(800, 540), (1200, 720), (3200, 2400)] {
                        let fitted = fit(rect(x, y, x + w, y + h), &screens).unwrap();
                        assert!(screens.iter().any(|m| m.work.contains(fitted)));
                        assert_eq!(fit(fitted, &screens), Some(fitted));
                    }
                }
            }
        }
    }
}
