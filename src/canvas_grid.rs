//! Display-only, world-anchored dot lattice for the node canvas.
//! No changes to snap, navigation or graph coordinates.

use super::GRID;
use crate::theme;
use eframe::egui::{self, Color32, Pos2, Rect};

const MIN_SPACING: f64 = 12.0;
const MIN_PHYSICAL_SPACING: f64 = 8.0;
const MAX_AXIS_DOTS: usize = 128;

#[derive(Clone, Copy)]
struct Axis {
    first: f64,
    count: usize,
    first_even: bool,
}

impl Axis {
    fn new(start: f32, end: f32, origin: f64, step: f64) -> Self {
        let start = f64::from(start);
        let end = f64::from(end);
        // Reduce by the coarse period, not the fine period: this preserves
        // the parity of world-lattice indices even after negative pans.
        let phase = (origin - start).rem_euclid(2.0 * step);
        let first_even = phase < step;
        let offset = if first_even { phase } else { phase - step };
        let first = start + offset;
        let count = ((end - first) / step).ceil().max(0.0) as usize;
        Self {
            first,
            count: count.min(MAX_AXIS_DOTS),
            first_even,
        }
    }

    fn even(self, index: usize) -> bool {
        self.first_even == index.is_multiple_of(2)
    }
}

struct GridPlan {
    x: Axis,
    y: Axis,
    step: f64,
    radius: f32,
    major: Color32,
    minor: Color32,
}

fn finite_rect(rect: Rect) -> bool {
    rect.is_positive()
        && rect.min.x.is_finite()
        && rect.min.y.is_finite()
        && rect.max.x.is_finite()
        && rect.max.y.is_finite()
}

fn mix_background(background: Color32, dot: Color32, weight: f64) -> Color32 {
    let channel = |a: u8, b: u8| {
        let value = f64::from(a) + (f64::from(b) - f64::from(a)) * weight;
        value.round() as u8
    };
    Color32::from_rgb(
        channel(background.r(), dot.r()),
        channel(background.g(), dot.g()),
        channel(background.b(), dot.b()),
    )
}

impl GridPlan {
    fn new(
        rect: Rect,
        clip: Rect,
        pan: [f32; 2],
        zoom: f32,
        pixels_per_point: f32,
        background: Color32,
        dot: Color32,
    ) -> Option<Self> {
        if !finite_rect(rect)
            || !pan.iter().all(|v| v.is_finite())
            || !zoom.is_finite()
            || zoom <= 0.0
            || !pixels_per_point.is_finite()
            || pixels_per_point <= 0.0
            || background == dot
        {
            return None;
        }

        // Keep the original antialiased dot silhouette, with at least a
        // two-physical-pixel diameter at ordinary desktop DPI (0.5 or above).
        // Do not round the center to a pixel: that would make pans jump.
        let radius = 0.8_f32.max(1.0 / pixels_per_point.max(0.5));
        // Include one physical pixel of antialias fringe across a clip edge.
        let clip_margin = radius + 1.0 / pixels_per_point.max(0.5);
        let visible = rect.intersect(clip.expand(clip_margin));
        if !finite_rect(visible) {
            return None;
        }

        // Derive density from the full canvas, never from an occluding clip.
        // A wide or high canvas must also have a bounded number of dots.
        let axis_intervals = (MAX_AXIS_DOTS - 1) as f64;
        let min_step = MIN_SPACING
            .max(MIN_PHYSICAL_SPACING / f64::from(pixels_per_point))
            .max((f64::from(rect.right()) - f64::from(rect.left())) / axis_intervals)
            .max((f64::from(rect.bottom()) - f64::from(rect.top())) / axis_intervals);
        let mut step = f64::from(GRID) * f64::from(zoom);
        while step < min_step {
            step *= 2.0;
        }

        // A level consists of the full-contrast even/even coarse lattice and
        // three interleaved fine-dot subsets. As spacing doubles, the subsets
        // fade in. The next level begins with exactly that same coarse lattice.
        let t = (step / min_step - 1.0).clamp(0.0, 1.0);
        let weight = t * t * (3.0 - 2.0 * t);
        let mut minor = mix_background(background, dot, weight);
        if minor == background {
            // At the transition (including RGB quantization) visit only the
            // visible coarse lattice. There is no invisible-dot submission.
            step *= 2.0;
            minor = dot;
        }

        Some(Self {
            x: Axis::new(
                visible.left(),
                visible.right(),
                f64::from(rect.left()) + f64::from(pan[0]),
                step,
            ),
            y: Axis::new(
                visible.top(),
                visible.bottom(),
                f64::from(rect.top()) + f64::from(pan[1]),
                step,
            ),
            step,
            radius,
            major: dot,
            minor,
        })
    }

    fn for_each(&self, mut draw: impl FnMut(Pos2, Color32)) {
        for ix in 0..self.x.count {
            let x = (self.x.first + ix as f64 * self.step) as f32;
            for iy in 0..self.y.count {
                let y = (self.y.first + iy as f64 * self.step) as f32;
                let color = if self.x.even(ix) && self.y.even(iy) {
                    self.major
                } else {
                    self.minor
                };
                draw(egui::pos2(x, y), color);
            }
        }
    }
}

pub(super) fn paint(
    painter: &egui::Painter,
    rect: Rect,
    pan: [f32; 2],
    zoom: f32,
    pixels_per_point: f32,
) {
    if let Some(plan) = GridPlan::new(
        rect,
        painter.clip_rect(),
        pan,
        zoom,
        pixels_per_point,
        theme::canvas_bg(),
        theme::grid_dot(),
    ) {
        plan.for_each(|position, color| {
            painter.circle_filled(position, plan.radius, color);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BG: Color32 = Color32::from_rgb(24, 24, 25);
    const DOT: Color32 = Color32::from_rgb(48, 48, 50);

    fn rect() -> Rect {
        Rect::from_min_max(egui::pos2(10.0, 20.0), egui::pos2(110.0, 120.0))
    }

    fn dots(plan: &GridPlan) -> Vec<(Pos2, Color32)> {
        let mut result = Vec::new();
        plan.for_each(|position, color| result.push((position, color)));
        result
    }

    #[test]
    fn background_grid_transition_keeps_coarse_dots_and_world_phase() {
        let rect = rect();
        let pan = [3.0, -5.0];
        let below = GridPlan::new(rect, rect, pan, 0.49999, 1.0, BG, DOT).unwrap();
        let at = GridPlan::new(rect, rect, pan, 0.5, 1.0, BG, DOT).unwrap();
        let above = GridPlan::new(rect, rect, pan, 0.50001, 1.0, BG, DOT).unwrap();
        let before = dots(&below);
        let after = dots(&above);
        let exact = dots(&at);
        assert_eq!(exact.len(), 20);
        assert_eq!(exact[0], (egui::pos2(13.0, 39.0), DOT));
        assert_eq!(before.len(), exact.len());
        assert_eq!(after.len(), exact.len());
        let neighboring_dots = before.iter().zip(&after);
        for ((p, color), ((b, bc), (a, ac))) in exact.iter().zip(neighboring_dots) {
            assert_eq!((*color, *bc, *ac), (DOT, DOT, DOT));
            assert!(p.distance(*b) < 0.01);
            assert!(p.distance(*a) < 0.01);
        }

        let middle = GridPlan::new(rect, rect, pan, 0.75, 1.0, BG, DOT).unwrap();
        assert_eq!(middle.step, 18.0);
        assert_eq!(middle.minor, Color32::from_rgb(36, 36, 38));
        let at_one = GridPlan::new(rect, rect, pan, 1.0, 1.0, BG, DOT).unwrap();
        assert_eq!(at_one.step, 24.0);
        assert_eq!(at_one.minor, DOT);
    }

    #[test]
    fn background_grid_clip_retains_phase_and_density() {
        let rect = rect();
        let clip = Rect::from_min_max(egui::pos2(39.0, 33.0), egui::pos2(80.0, 88.0));
        let pan = [-73.0, 53.0];
        let full = GridPlan::new(rect, rect, pan, 0.75, 1.0, BG, DOT).unwrap();
        let clipped = GridPlan::new(rect, clip, pan, 0.75, 1.0, BG, DOT).unwrap();
        let expanded = clip.expand(full.radius + 1.0);
        let expected: Vec<_> = dots(&full)
            .into_iter()
            .filter(|(p, _)| {
                p.x >= expanded.left()
                    && p.x < expanded.right()
                    && p.y >= expanded.top()
                    && p.y < expanded.bottom()
            })
            .collect();
        assert!(!expected.is_empty());
        assert_eq!(clipped.step, full.step);
        assert_eq!(dots(&clipped), expected);
        let none = clip.translate(egui::vec2(1000.0, 0.0));
        assert!(GridPlan::new(rect, none, pan, 0.75, 1.0, BG, DOT).is_none());
    }

    #[test]
    fn background_grid_dpi_contrast_and_work_budget() {
        let view = Rect::from_min_size(Pos2::ZERO, egui::vec2(3840.0, 2160.0));
        for mode in theme::Mode::ALL {
            theme::set_mode(mode);
            let bg = theme::canvas_bg();
            let dot = theme::grid_dot();
            for dpi in [0.5, 1.0, 1.25, 1.5, 2.0, 3.0, 4.0] {
                for zoom in [0.01, 0.15, 0.25, 0.3334, 0.5, 0.75, 1.0, 2.0, 4.0] {
                    let plan =
                        GridPlan::new(view, view, [-1.0e7, 1.0e7], zoom, dpi, bg, dot).unwrap();
                    assert!(plan.radius * dpi >= 1.0 - f32::EPSILON);
                    assert!(plan.step >= MIN_SPACING);
                    assert!(plan.step * f64::from(dpi) >= MIN_PHYSICAL_SPACING);
                    let base_step = f64::from(GRID) * f64::from(zoom);
                    let multiple = plan.step / base_step;
                    assert_eq!(multiple.log2().fract(), 0.0);
                    assert!(plan.x.count * plan.y.count <= MAX_AXIS_DOTS * MAX_AXIS_DOTS);
                    let mut previous = None;
                    plan.for_each(|p, color| {
                        assert!(view.contains(p));
                        assert_ne!(color, bg);
                        for (v, lo, hi) in [
                            (color.r(), bg.r(), dot.r()),
                            (color.g(), bg.g(), dot.g()),
                            (color.b(), bg.b(), dot.b()),
                        ] {
                            assert!((lo.min(hi)..=lo.max(hi)).contains(&v));
                        }
                        assert_ne!(previous, Some(p));
                        previous = Some(p);
                    });
                }
            }
        }
        theme::set_mode(theme::Mode::Melt);
    }

    #[test]
    fn background_grid_rejects_invalid_and_empty_view() {
        let rect = rect();
        for bad in [0.0, -1.0, f32::NAN, f32::INFINITY] {
            assert!(GridPlan::new(rect, rect, [0.0; 2], bad, 1.0, BG, DOT).is_none());
            assert!(GridPlan::new(rect, rect, [0.0; 2], 1.0, bad, BG, DOT).is_none());
        }
        assert!(GridPlan::new(rect, rect, [f32::NAN, 0.0], 1.0, 1.0, BG, DOT).is_none());
        assert!(GridPlan::new(Rect::NOTHING, rect, [0.0; 2], 1.0, 1.0, BG, DOT).is_none());
    }
}
