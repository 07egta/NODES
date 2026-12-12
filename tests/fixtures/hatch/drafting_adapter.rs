//! Integration fixture for PR #1080. Copy to tests/hatch_drafting_contract.rs
//! once drafting_style is present. Intentionally not a main Cargo test target.
#[path = "hatch_analytic_oracles.rs"]
mod oracles;

use oracles::{Case, Segment, assert_segments, cases};
use solidcraft_geom::drafting_style::{HatchFamily, HatchStyle, PatternSpace, StrokeStyle, emit_hatch};
use solidcraft_geom::drawing_view::{NamedView, Scale, ViewFrame};
use solidcraft_geom::paper::Item;
use solidcraft_geom::{Seg2, Vec2};

fn frame(model: f64) -> ViewFrame {
    ViewFrame::new(
        NamedView::Top.basis(),
        Scale::new(1.0, model).unwrap(),
        Vec2::ZERO,
        Vec2::ZERO,
    )
    .unwrap()
}

fn style(c: &Case, spacing: f64, angle: f64, space: PatternSpace) -> HatchStyle {
    HatchStyle::Lines {
        origin_model: c.origin,
        scale: 1.0,
        families: vec![HatchFamily {
            angle,
            spacing,
            space,
            stroke: StrokeStyle::default(),
        }],
    }
}

fn actual(c: &Case, model: f64) -> Vec<Segment> {
    let mut actual = Vec::new();
    let h = style(c, c.spacing, c.angle, PatternSpace::Model);
    let stats = emit_hatch(
        &c.region,
        &frame(model),
        &h,
        0.01,
        &|| false,
        &mut |item| {
            let Item::Stroke {
                path,
                closed,
                width_mm,
            } = item
            else {
                panic!("expected hatch stroke");
            };
            assert!(!closed);
            assert!((width_mm - 0.25).abs() < 1e-12);
            let [Seg2::Line { a, b }] = path.as_slice() else {
                panic!("expected exactly one straight segment");
            };
            actual.push((*a, *b));
            Ok(())
        },
    )
    .unwrap();
    assert_eq!(stats.items, actual.len());
    assert_eq!(stats.pieces, actual.len());
    assert!(!stats.sampled_curves);
    actual
}

#[test]
fn independent_hatch_geometry_and_winding() {
    for mut c in cases() {
        assert_segments(c.name, &actual(&c, 1.0), &c.expected);
        c.region.outer = c.region.outer.reversed();
        for hole in &mut c.region.holes {
            *hole = hole.reversed();
        }
        c.region.holes.reverse();
        assert_segments(c.name, &actual(&c, 1.0), &c.expected);
        let scaled: Vec<_> = c.expected.iter().map(|&(a, b)| (a * 0.5, b * 0.5)).collect();
        assert_segments(c.name, &actual(&c, 2.0), &scaled);
    }
}

#[test]
fn invalid_hatch_parameters_do_not_emit_strokes() {
    let c = cases().remove(0);
    for (spacing, angle) in [
        (0.0, 0.0),
        (-1.0, 0.0),
        (f64::NAN, 0.0),
        (f64::INFINITY, 0.0),
        (2.0, f64::NAN),
        (2.0, f64::INFINITY),
    ] {
        let h = style(&c, spacing, angle, PatternSpace::Paper);
        assert!(
            emit_hatch(&c.region, &frame(1.0), &h, 0.01, &|| false, &mut |_| {
                panic!("invalid pattern emitted a stroke")
            })
            .is_err()
        );
    }
}
