//! A small screen-space orientation widget, independent of the model distance.
use super::{Camera, V3, dot};
use eframe::egui::{Align2, Color32, FontId, Painter, Pos2, Rect, Shape, Stroke, Vec2, Visuals};

const SIDE: f32 = 62.;
const HALF_CUBE: f32 = 14.;

pub(super) fn region(viewport: Rect) -> Option<Rect> {
    if viewport.width() < 124. || viewport.height() < 100. {
        return None;
    }
    Some(Rect::from_min_size(
        Pos2::new(viewport.max.x - SIDE - 8., viewport.min.y + 8.),
        Vec2::splat(SIDE),
    ))
}

#[derive(Clone, Copy)]
struct Side {
    look: V3,
    corners: [usize; 4],
    visible: f64,
    label: &'static str,
}

struct Cube {
    screen: [Pos2; 8],
    sides: Vec<Side>,
}

fn corner(index: usize) -> V3 {
    std::array::from_fn(|axis| if index & (1 << axis) == 0 { -1. } else { 1. })
}

impl Cube {
    fn new(rect: Rect, right: V3, up: V3, eye: V3) -> Self {
        let screen = std::array::from_fn(|i| {
            let p = corner(i);
            rect.center() + Vec2::new(dot(p, right) as f32, -dot(p, up) as f32) * HALF_CUBE
        });
        let mut sides = Vec::with_capacity(3);
        let labels = [["左", "右"], ["前", "後"], ["下", "上"]];
        for (axis, names) in labels.into_iter().enumerate() {
            let free = [(axis + 1) % 3, (axis + 2) % 3].map(|a| 1 << a);
            for (side, label) in names.into_iter().enumerate() {
                let mut look = [0.; 3];
                look[axis] = if side == 0 { -1. } else { 1. };
                let visible = dot(look, eye);
                if visible <= 0.025 {
                    continue;
                }
                let base = side << axis;
                sides.push(Side {
                    look,
                    corners: [
                        base,
                        base | free[0],
                        base | free[0] | free[1],
                        base | free[1],
                    ],
                    visible,
                    label,
                });
            }
        }
        Self { screen, sides }
    }

    fn hit(&self, p: Pos2) -> Option<V3> {
        // Reuse only corners of a visible face, not vertices behind the cube.
        if let Some(i) = self
            .sides
            .iter()
            .flat_map(|side| side.corners)
            .filter(|&i| self.screen[i].distance_sq(p) <= 20.25)
            .min_by(|&a, &b| {
                self.screen[a]
                    .distance_sq(p)
                    .total_cmp(&self.screen[b].distance_sq(p))
            })
        {
            return Some(corner(i));
        }
        self.sides
            .iter()
            .filter(|side| inside_quad(side.corners.map(|i| self.screen[i]), p))
            .max_by(|a, b| a.visible.total_cmp(&b.visible))
            .map(|side| side.look)
    }
}

fn inside_quad(vertices: [Pos2; 4], p: Pos2) -> bool {
    let mut positive = false;
    let mut negative = false;
    for i in 0..4 {
        let a = vertices[i];
        let d = vertices[(i + 1) % 4] - a;
        let r = p - a;
        let area = d.x * r.y - d.y * r.x;
        positive |= area > 0.;
        negative |= area < 0.;
    }
    !(positive && negative)
}

pub(super) fn hit(rect: Rect, camera: Camera, p: Pos2) -> Option<V3> {
    rect.contains(p)
        .then(|| Cube::new(rect, camera.right, camera.up, camera.eye).hit(p))
        .flatten()
}

pub(super) fn angles(look: V3) -> (f64, f64) {
    let planar = look[0].hypot(look[1]);
    let yaw = if planar == 0. {
        -std::f64::consts::FRAC_PI_2
    } else {
        look[1].atan2(look[0])
    };
    let pitch = look[2].atan2(planar);
    (yaw, pitch)
}

pub(super) fn paint(
    painter: &Painter,
    rect: Rect,
    camera: Camera,
    visuals: &Visuals,
    pointer: Option<Pos2>,
) {
    let cube = Cube::new(rect, camera.right, camera.up, camera.eye);
    let hover = pointer.and_then(|p| cube.hit(p));
    let ink = visuals.text_color();
    let panel = visuals.window_fill();
    painter.rect_filled(rect, 7.0, panel);
    let stroke = Stroke::new(1.0_f32, visuals.widgets.noninteractive.fg_stroke.color);
    for side in &cube.sides {
        let points = side.corners.map(|i| cube.screen[i]);
        let center = Pos2::ZERO
            + points
                .into_iter()
                .map(|p| p.to_vec2() * 0.25)
                .fold(Vec2::ZERO, |a, b| a + b);
        let t = (side.visible as f32 * 0.25 + 0.13).clamp(0., 1.);
        let face = if hover == Some(side.look) {
            visuals.selection.bg_fill
        } else {
            blend(panel, ink, t)
        };
        painter.add(Shape::convex_polygon(points.to_vec(), face, stroke));
        if side.visible > 0.43 {
            painter.text(
                center,
                Align2::CENTER_CENTER,
                side.label,
                FontId::proportional(10.0),
                ink,
            );
        }
    }
    if let Some(look) = hover.filter(|v| v.iter().all(|x| x.abs() == 1.)) {
        let i = (0..3).fold(0, |i, axis| i | (usize::from(look[axis] > 0.) << axis));
        painter.circle_filled(cube.screen[i], 3.5, visuals.selection.stroke.color);
    }
}

fn blend(panel: Color32, ink: Color32, t: f32) -> Color32 {
    let mix = |a: u8, b: u8| ((1. - t) * f32::from(a) + t * f32::from(b)).round() as u8;
    Color32::from_rgb(
        mix(panel.r(), ink.r()),
        mix(panel.g(), ink.g()),
        mix(panel.b(), ink.b()),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn front_face_and_visible_corner_select_world_directions() {
        let frame = Rect::from_min_size(Pos2::ZERO, Vec2::new(400., 300.));
        let rect = region(frame).unwrap();
        let cube = Cube::new(rect, [1., 0., 0.], [0., 0., 1.], [0., -1., 0.]);
        let front = cube.hit(rect.center()).unwrap();
        assert_eq!(front, [0., -1., 0.]);
        assert_eq!(angles(front), (-std::f64::consts::FRAC_PI_2, 0.));
        let corner = cube.hit(cube.screen[5]).unwrap();
        assert_eq!(corner, [1., -1., 1.]);
        let (yaw, pitch) = angles(corner);
        assert!((yaw + std::f64::consts::FRAC_PI_4).abs() < 1e-12);
        assert!((pitch - (1_f64 / 2_f64.sqrt()).atan()).abs() < 1e-12);
        assert!(cube.hit(rect.min).is_none());
    }

    #[test]
    fn widget_location_is_independent_of_rotation_and_small_view_is_unobstructed() {
        let frame = Rect::from_min_size(Pos2::ZERO, Vec2::new(400., 300.));
        let widget = region(frame).unwrap();
        let top = Cube::new(widget, [1., 0., 0.], [0., 1., 0.], [0., 0., 1.]);
        let right = Cube::new(widget, [0., 1., 0.], [0., 0., 1.], [1., 0., 0.]);
        assert_eq!(top.hit(widget.center()), Some([0., 0., 1.]));
        assert_eq!(right.hit(widget.center()), Some([1., 0., 0.]));
        assert_eq!(region(frame), Some(widget));
        assert!(region(Rect::from_min_size(Pos2::ZERO, Vec2::splat(80.))).is_none());
    }
}
