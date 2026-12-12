use solidcraft_geom::drafting_style::{
    HatchFamily, HatchStyle, LinePattern, MAX_OUTPUT_ITEMS, PatternSpace, StrokeStyle, emit_hatch,
    emit_stroke,
};
use solidcraft_geom::drawing_view::{NamedView, Scale, ViewFrame};
use solidcraft_geom::paper::{Group, Item, ObjectKind, Scene};
use solidcraft_geom::{Loop2, Region2, Seg2, Vec2};
use std::cell::Cell;
use std::f64::consts::FRAC_PI_2;

fn p(x: f64, y: f64) -> Vec2 {
    Vec2::new(x, y)
}

fn rect(x: f64, y: f64, w: f64, h: f64) -> Loop2 {
    Loop2::polygon(&[p(x, y), p(x + w, y), p(x + w, y + h), p(x, y + h)])
}

fn frame(model: f64) -> ViewFrame {
    ViewFrame::new(
        NamedView::Top.basis(),
        Scale::new(1.0, model).unwrap(),
        Vec2::ZERO,
        Vec2::ZERO,
    )
    .unwrap()
}

fn family(angle: f64, spacing: f64, space: PatternSpace) -> HatchFamily {
    HatchFamily {
        angle,
        spacing,
        space,
        stroke: StrokeStyle::default(),
    }
}

fn hatch(families: Vec<HatchFamily>) -> HatchStyle {
    HatchStyle::Lines {
        origin_model: Vec2::ZERO,
        scale: 1.0,
        families,
    }
}

fn region(w: f64, h: f64) -> Region2 {
    Region2 {
        outer: rect(0.0, 0.0, w, h),
        holes: vec![],
    }
}

fn draw(r: &Region2, f: &ViewFrame, h: &HatchStyle) -> Vec<Item> {
    let mut items = Vec::new();
    let stats = emit_hatch(r, f, h, 0.01, &|| false, &mut |item| {
        items.push(item);
        Ok(())
    })
    .unwrap();
    assert_eq!(stats.items, items.len());
    validate(&items);
    items
}

fn validate(items: &[Item]) {
    Scene {
        size_mm: p(210.0, 297.0),
        groups: vec![Group {
            object: 1,
            kind: ObjectKind::DrawingBorder,
            items: items.to_vec(),
        }],
    }
    .validate()
    .unwrap();
}

fn segments(items: &[Item]) -> Vec<(Vec2, Vec2)> {
    items
        .iter()
        .flat_map(|item| {
            let Item::Stroke { path, width_mm, .. } = item else {
                panic!("expected stroke");
            };
            assert!(*width_mm > 0.0);
            path.iter().map(|s| (s.start(), s.end()))
        })
        .collect()
}

fn near(a: f64, b: f64) {
    assert!((a - b).abs() < 1e-7, "{a} != {b}");
}

#[test]
fn hole_splits_rows_and_winding_is_irrelevant() {
    let mut r = region(10.0, 10.0);
    r.holes.push(rect(3.0, 3.0, 4.0, 4.0));
    let h = hatch(vec![family(0.0, 2.0, PatternSpace::Paper)]);
    let a = draw(&r, &frame(1.0), &h);
    let ss = segments(&a);
    assert_eq!(ss.len(), 7);
    near(ss.iter().map(|(p, q)| p.dist(*q)).sum(), 42.0);
    for (a, b) in ss {
        assert!(a.y >= 0.0 && a.y < 10.0);
        near(a.y, b.y);
        if (3.0..7.0).contains(&a.y) {
            assert!(b.x <= 3.0 || a.x >= 7.0);
        }
    }
    r.outer = r.outer.reversed();
    r.holes[0] = r.holes[0].reversed();
    assert_eq!(a, draw(&r, &frame(1.0), &h));
}

#[test]
fn concave_outline_is_not_filled_across_the_notch() {
    let r = Region2 {
        outer: Loop2::polygon(&[
            p(0.0, 0.0),
            p(10.0, 0.0),
            p(10.0, 3.0),
            p(3.0, 3.0),
            p(3.0, 10.0),
            p(0.0, 10.0),
        ]),
        holes: vec![],
    };
    let ss = segments(&draw(
        &r,
        &frame(1.0),
        &hatch(vec![family(0.0, 2.0, PatternSpace::Paper)]),
    ));
    near(ss.iter().map(|(a, b)| a.dist(*b)).sum(), 29.0);
    assert!(ss.iter().all(|(a, b)| a.y < 3.0 || b.x <= 3.0));
}

#[test]
fn diagonal_and_cross_hatches_follow_a_shared_origin() {
    let r = region(10.0, 10.0);
    let h = HatchStyle::Lines {
        origin_model: p(0.5, 0.5),
        scale: 2.0,
        families: vec![
            family(0.3, 1.0, PatternSpace::Paper),
            family(0.3 + FRAC_PI_2, 1.0, PatternSpace::Paper),
        ],
    };
    let ss = segments(&draw(&r, &frame(1.0), &h));
    let u = Vec2::from_angle(0.3);
    let mut counts = [0, 0];
    for (a, b) in ss {
        assert!(
            [a, b].iter().all(|v| {
                v.x >= -1e-7 && v.x <= 10.0 + 1e-7 && v.y >= -1e-7 && v.y <= 10.0 + 1e-7
            })
        );
        let direction = (b - a).normalized().unwrap();
        let index = usize::from(direction.dot(u).abs() < 0.5);
        counts[index] += 1;
        let n = if index == 0 { u.perp() } else { u };
        let row = (a - p(0.5, 0.5)).dot(n) / 2.0;
        near(row, row.round());
        near((b - a).dot(n), 0.0);
    }
    assert!(counts.iter().all(|n| *n > 0));
}

#[test]
fn model_and_paper_spacing_and_line_width_are_distinct() {
    let r = region(100.0, 100.0);
    let paper = hatch(vec![family(0.0, 2.0, PatternSpace::Paper)]);
    let model = hatch(vec![family(0.0, 20.0, PatternSpace::Model)]);
    let a = draw(&r, &frame(10.0), &paper);
    assert_eq!(a, draw(&r, &frame(10.0), &model));
    assert_eq!(a, draw(&region(200.0, 200.0), &frame(20.0), &paper));
    assert_eq!(a.len(), 5);
    assert!(
        a.iter()
            .all(|i| matches!(i, Item::Stroke { width_mm, .. } if *width_mm == 0.25))
    );
}

#[test]
fn hatch_dash_phase_survives_holes_and_negative_coordinates() {
    let r = Region2 {
        outer: rect(-5.0, 0.0, 20.0, 4.0),
        holes: vec![rect(1.0, 1.0, 2.0, 2.0)],
    };
    let mut f = family(0.0, 2.0, PatternSpace::Paper);
    f.stroke.pattern = LinePattern::Dashed;
    let ss = segments(&draw(&r, &frame(1.0), &hatch(vec![f])));
    let middle: Vec<_> = ss
        .into_iter()
        .filter(|(a, _)| a.y == 2.0)
        .map(|(a, b)| (a.x, b.x))
        .collect();
    assert_eq!(
        middle,
        vec![
            (-5.0, -2.0),
            (0.0, 1.0),
            (3.0, 4.0),
            (6.0, 10.0),
            (12.0, 15.0)
        ]
    );
}

fn line(a: Vec2, b: Vec2) -> Seg2 {
    Seg2::Line { a, b }
}

fn stroke(path: &[Seg2], style: &StrokeStyle, f: &ViewFrame) -> Vec<Item> {
    let mut items = Vec::new();
    emit_stroke(path, false, f, style, 0.01, &|| false, &mut |item| {
        items.push(item);
        Ok(())
    })
    .unwrap();
    validate(&items);
    items
}

#[test]
fn dash_run_continues_around_a_polyline_corner() {
    let path = [
        line(p(0.0, 0.0), p(3.0, 0.0)),
        line(p(3.0, 0.0), p(3.0, 9.0)),
    ];
    let style = StrokeStyle {
        pattern: LinePattern::Dashed,
        ..StrokeStyle::default()
    };
    let items = stroke(&path, &style, &frame(1.0));
    assert_eq!(items.len(), 2);
    let ss = segments(&items);
    let expected = [
        (p(0.0, 0.0), p(3.0, 0.0)),
        (p(3.0, 0.0), p(3.0, 1.0)),
        (p(3.0, 3.0), p(3.0, 7.0)),
    ];
    assert_eq!(ss.len(), expected.len());
    for ((a, b), (x, y)) in ss.iter().zip(expected) {
        near(a.dist(x), 0.0);
        near(b.dist(y), 0.0);
    }
}

#[test]
fn chain_and_custom_pattern_lengths_are_physical_on_paper() {
    let path = [line(Vec2::ZERO, p(120.0, 0.0))];
    let style = StrokeStyle {
        width_mm: 0.35,
        pattern: LinePattern::DashDot,
        ..StrokeStyle::default()
    };
    let ss = segments(&stroke(&path, &style, &frame(10.0)));
    let expected = [
        (Vec2::ZERO, p(6.0, 0.0)),
        (p(8.0, 0.0), p(8.5, 0.0)),
        (p(10.5, 0.0), p(12.0, 0.0)),
    ];
    assert_eq!(ss.len(), expected.len());
    for ((a, b), (x, y)) in ss.iter().zip(expected) {
        near(a.dist(x), 0.0);
        near(b.dist(y), 0.0);
    }
    let custom = StrokeStyle {
        pattern: LinePattern::Custom(vec![20.0, 10.0]),
        space: PatternSpace::Model,
        scale: 0.5,
        ..style
    };
    let items = stroke(&path, &custom, &frame(10.0));
    assert_eq!(items.len(), 8);
    assert!(
        items
            .iter()
            .all(|i| matches!(i, Item::Stroke { width_mm, .. } if *width_mm == 0.35))
    );
}

#[test]
fn solid_fill_and_continuous_stroke_preserve_analytic_arcs() {
    let mut r = region(100.0, 100.0);
    r.holes.push(Loop2::circle(p(50.0, 50.0), 20.0));
    let items = draw(&r, &frame(10.0), &HatchStyle::Solid);
    let [Item::Fill { region }] = items.as_slice() else {
        panic!("expected one fill");
    };
    near(region.area(), 100.0 - std::f64::consts::PI * 4.0);
    assert!(
        region.holes[0]
            .segs
            .iter()
            .all(|s| matches!(s, Seg2::Arc { .. }))
    );
    let path = [Seg2::Arc {
        center: p(50.0, 50.0),
        radius: 20.0,
        start: 0.0,
        sweep: FRAC_PI_2,
    }];
    let items = stroke(&path, &StrokeStyle::default(), &frame(10.0));
    assert!(
        matches!(&items[0], Item::Stroke { path, .. } if matches!(path[0], Seg2::Arc { radius, .. } if radius == 2.0))
    );
}

#[test]
fn curved_boundary_reports_sampling() {
    let r = Region2 {
        outer: Loop2::circle(p(5.0, 5.0), 5.0),
        holes: vec![],
    };
    let mut items = Vec::new();
    let stats = emit_hatch(
        &r,
        &frame(1.0),
        &hatch(vec![family(0.0, 1.3, PatternSpace::Paper)]),
        0.01,
        &|| false,
        &mut |i| {
            items.push(i);
            Ok(())
        },
    )
    .unwrap();
    assert!(stats.sampled_curves);
    assert!(!items.is_empty());
    for (a, b) in segments(&items) {
        assert!(a.dist(p(5.0, 5.0)) <= 5.0 + 1e-7);
        assert!(b.dist(p(5.0, 5.0)) <= 5.0 + 1e-7);
    }
}

#[test]
fn invalid_regions_and_patterns_fail_without_output() {
    let f = frame(1.0);
    let h = hatch(vec![family(0.0, 1.0, PatternSpace::Paper)]);
    for hole in [rect(9.0, 2.0, 2.0, 2.0), rect(0.0, 2.0, 2.0, 2.0)] {
        let r = Region2 {
            outer: rect(0.0, 0.0, 10.0, 10.0),
            holes: vec![hole],
        };
        assert!(
            emit_hatch(&r, &f, &h, 0.01, &|| false, &mut |_| {
                panic!("invalid region emitted output")
            })
            .is_err()
        );
    }
    let bow_tie = Region2 {
        outer: Loop2::polygon(&[p(0.0, 0.0), p(10.0, 10.0), p(0.0, 10.0), p(10.0, 0.0)]),
        holes: vec![],
    };
    assert!(emit_hatch(&bow_tie, &f, &h, 0.01, &|| false, &mut |_| Ok(())).is_err());
    for style in [
        StrokeStyle {
            width_mm: f64::NAN,
            ..StrokeStyle::default()
        },
        StrokeStyle {
            pattern: LinePattern::Custom(vec![1.0, 2.0, 3.0]),
            ..StrokeStyle::default()
        },
        StrokeStyle {
            pattern: LinePattern::Custom(vec![1.0, 0.0]),
            ..StrokeStyle::default()
        },
    ] {
        assert!(
            emit_stroke(
                &[line(Vec2::ZERO, p(10.0, 0.0))],
                false,
                &f,
                &style,
                0.01,
                &|| false,
                &mut |_| Ok(())
            )
            .is_err()
        );
    }
}

#[test]
fn density_output_and_cancellation_have_explicit_limits() {
    let f = frame(1.0);
    let r = region(10.0, 30.0);
    let n = Cell::new(0);
    let mut sink = |_| {
        n.set(n.get() + 1);
        Ok(())
    };
    let too_dense = hatch(vec![family(0.0, 1e-6, PatternSpace::Paper)]);
    assert!(emit_hatch(&r, &f, &too_dense, 0.01, &|| false, &mut sink).is_err());
    assert_eq!(n.get(), 0);
    let capped = hatch(vec![family(0.0, 0.001, PatternSpace::Paper)]);
    assert!(emit_hatch(&r, &f, &capped, 0.01, &|| false, &mut sink).is_err());
    assert_eq!(n.get(), MAX_OUTPUT_ITEMS);
    n.set(0);
    assert!(emit_hatch(&r, &f, &capped, 0.01, &|| n.get() >= 10, &mut sink).is_err());
    assert!((10..MAX_OUTPUT_ITEMS).contains(&n.get()));
}

#[test]
fn styles_roundtrip_without_modifying_existing_document_schema() {
    let h = hatch(vec![HatchFamily {
        angle: 0.2,
        spacing: 3.0,
        space: PatternSpace::Model,
        stroke: StrokeStyle {
            width_mm: 0.7,
            pattern: LinePattern::Custom(vec![3.0, 1.0, 0.3, 1.0]),
            ..StrokeStyle::default()
        },
    }]);
    let s = serde_json::to_string(&h).unwrap();
    let decoded: HatchStyle = serde_json::from_str(&s).unwrap();
    assert_eq!(h, decoded);
}
