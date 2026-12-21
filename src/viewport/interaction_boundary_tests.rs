//! Independent screen-space and raw-input regressions for #673 / #675.
use super::*;

fn rectangle(min: [f32; 2], max: [f32; 2]) -> Rect {
    Rect::from_min_max(Pos2::new(min[0], min[1]), Pos2::new(max[0], max[1]))
}

fn triangle(v: [[f32; 2]; 3]) -> ScreenGeometry {
    let [a, b, c] = v.map(|p| Pos2::new(p[0], p[1]));
    ScreenGeometry {
        node_id: 1,
        points: vec![a, b, c],
        edges: vec![[a, b], [b, c], [c, a]],
        triangles: vec![[a, b, c]],
    }
}

#[test]
fn crossing_rejects_a_gap_smaller_than_the_old_triangle_pick_tolerance() {
    let area = rectangle([0.5001, 0.5001], [0.6, 0.6]);
    for v in [
        [[0., 0.], [1., 0.], [0., 1.]],
        [[0., 1.], [1., 0.], [0., 0.]],
    ] {
        assert!(!screen_geometry_selected(
            &triangle(v),
            area,
            BoxSelectSense::Intersects
        ));
    }
}

#[test]
fn crossing_accepts_a_tiny_triangle_covering_a_marquee_corner() {
    // Projected area is less than the click-picker's 0.01 cutoff.
    let area = rectangle([0.02, 0.02], [0.03, 0.03]);
    for v in [
        [[0., 0.], [0.08, 0.], [0., 0.08]],
        [[0., 0.08], [0.08, 0.], [0., 0.]],
    ] {
        let shape = triangle(v);
        assert!(screen_geometry_selected(
            &shape,
            area,
            BoxSelectSense::Intersects
        ));
        assert!(!screen_geometry_selected(
            &shape,
            area,
            BoxSelectSense::Contains
        ));
    }
}

#[test]
fn degenerate_triangle_has_edges_but_no_filled_area() {
    let shape = triangle([[0., 0.], [1., 1.], [2., 2.]]);
    assert!(!screen_geometry_selected(
        &shape,
        rectangle([0.5, 1.4], [0.6, 1.5]),
        BoxSelectSense::Intersects
    ));
    assert!(screen_geometry_selected(
        &shape,
        rectangle([0.5, 0.5], [0.6, 0.6]),
        BoxSelectSense::Intersects
    ));
}

#[test]
fn segment_boundary_and_degenerate_rectangle_cases() {
    let area = rectangle([10., 10.], [20., 20.]);
    let line = rectangle([15., 10.], [15., 20.]);
    let p = Pos2::new;
    let cases = [
        (p(0., 15.), p(30., 15.), area, true),
        (p(0., 10.), p(30., 10.), area, true),
        (p(0., 0.), p(10., 10.), area, true),
        (p(0., 9.9999), p(30., 9.9999), area, false),
        (p(15., 15.), p(15., 15.), area, true),
        (p(9., 15.), p(9., 15.), area, false),
        (p(0., 15.), p(30., 15.), line, true),
        (p(14., 10.), p(14., 20.), line, false),
    ];
    for (a, b, rect, expected) in cases {
        assert_eq!(segment_intersects_rect(a, b, rect), expected);
        assert_eq!(segment_intersects_rect(b, a, rect), expected);
    }
}

fn button(pos: Pos2, pressed: bool, modifiers: egui::Modifiers) -> egui::Event {
    egui::Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers,
    }
}

#[test]
fn box_release_uses_event_modifiers_and_ignores_later_cursor_motion() {
    let at = Pos2::new(40., 60.);
    let modifiers = egui::Modifiers {
        alt: true,
        shift: true,
        ..Default::default()
    };
    assert_eq!(
        unique_box_release(&[
            button(at, false, modifiers),
            egui::Event::PointerMoved(Pos2::new(200., 200.)),
        ]),
        Some((at, modifiers))
    );
}

#[test]
fn ambiguous_or_nonfinite_release_is_rejected() {
    let a = Pos2::new(40., 60.);
    let b = Pos2::new(60., 80.);
    let modifiers = egui::Modifiers::ALT;
    assert!(
        unique_box_release(&[button(a, false, modifiers), button(b, false, modifiers)]).is_none()
    );
    assert!(
        unique_box_release(&[button(a, false, modifiers), button(b, true, modifiers)]).is_none()
    );
    assert!(
        unique_box_release(&[button(a, true, modifiers), button(b, false, modifiers)]).is_none()
    );
    assert!(unique_box_release(&[button(Pos2::new(f32::NAN, 0.), false, modifiers)]).is_none());
    assert!(unique_box_release(&[]).is_none());
}

struct InputFixture {
    ctx: egui::Context,
    view: Viewport,
    items: Vec<PreviewItem>,
}

impl InputFixture {
    fn new() -> Self {
        let mut fixture = Self {
            ctx: egui::Context::default(),
            view: Viewport {
                first_fit: false,
                span: 220.,
                ..Viewport::default()
            },
            items: vec![PreviewItem {
                node_id: 1,
                tree: Tree::single(Value::Point([0., 0., 0.])),
                selected: false,
            }],
        };
        fixture.frame(0., vec![]);
        fixture
    }

    fn frame(&mut self, time: f64, events: Vec<egui::Event>) {
        let _ = self.ctx.run(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(800., 600.))),
                time: Some(time),
                events,
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    self.view.show_snapshot(ui, Some(&self.items), false, true);
                });
            },
        );
    }
}

#[test]
fn hover_dwell_is_invalidated_by_coalesced_window_focus_loss() {
    let mut fixture = InputFixture::new();
    let point = fixture.view.test_project([0., 0., 0.]).unwrap();
    fixture.frame(0.10, vec![egui::Event::PointerMoved(point)]);
    fixture.frame(0.18, vec![]);
    let since = fixture.view.hover.0.as_ref().unwrap().since;
    fixture.frame(since + 0.37, vec![]);
    assert_eq!(
        fixture.view.hover.0.as_ref().unwrap().resolved,
        Some(Some(ElementKind::Point))
    );

    fixture.frame(
        since + 0.40,
        vec![
            egui::Event::WindowFocused(false),
            egui::Event::WindowFocused(true),
        ],
    );
    assert!(fixture.view.hover.0.is_none());
    fixture.frame(since + 0.41, vec![egui::Event::PointerMoved(point)]);
    fixture.frame(since + 0.43, vec![]);
    assert!(
        fixture
            .view
            .hover
            .0
            .as_ref()
            .is_none_or(|label| label.resolved.is_none())
    );
}

#[test]
fn marquee_uses_logical_coordinates_across_translations_and_scales() {
    for scale in [0.25_f32, 1., 1.5, 2., 8.] {
        for origin in [Pos2::ZERO, Pos2::new(240., -130.)] {
            let map = |x: f32, y: f32| origin + Vec2::new(x * scale, y * scale);
            let area = Rect::from_two_pos(map(10., 10.), map(20., 20.));
            let v = [map(0., 15.), map(30., 15.), map(30., 16.)];
            let crossing = ScreenGeometry {
                node_id: 1,
                points: v.to_vec(),
                edges: vec![[v[0], v[1]], [v[1], v[2]], [v[2], v[0]]],
                triangles: vec![v],
            };
            let inside = ScreenGeometry {
                node_id: 2,
                points: vec![map(15., 15.)],
                ..Default::default()
            };
            let shapes = [crossing, inside];
            assert_eq!(
                box_selects_nodes(&shapes, area, BoxSelectSense::Intersects),
                BTreeSet::from([1, 2])
            );
            assert_eq!(
                box_selects_nodes(&shapes, area, BoxSelectSense::Contains),
                BTreeSet::from([2])
            );
        }
    }
}
