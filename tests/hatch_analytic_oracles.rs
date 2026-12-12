//! Independent hatch geometry expectations. No scanline parity implementation.
use solidcraft_geom::paper::{Group, Item, ObjectKind, Scene};
use solidcraft_geom::{Loop2, Region2, Seg2, Vec2};
use std::f64::consts::{FRAC_1_SQRT_2, FRAC_PI_2, FRAC_PI_4, SQRT_2};

pub(crate) type Segment = (Vec2, Vec2);

pub(crate) struct Case {
    pub(crate) name: &'static str,
    pub(crate) region: Region2,
    pub(crate) origin: Vec2,
    pub(crate) angle: f64,
    pub(crate) spacing: f64,
    pub(crate) expected: Vec<Segment>,
    pub(crate) area: f64,
    pub(crate) length: f64,
}

fn p(x: f64, y: f64) -> Vec2 {
    Vec2::new(x, y)
}

fn polygon(points: &[Vec2]) -> Loop2 {
    Loop2::polygon(points)
}

fn u_case(rotated: bool, phase: f64) -> Case {
    let transform = |x: f64, y: f64| {
        if rotated {
            p(17.0 - y, x - 5.0)
        } else {
            p(x, y)
        }
    };
    let ring = |points: &[(f64, f64)]| {
        polygon(
            &points
                .iter()
                .map(|&(x, y)| transform(x, y))
                .collect::<Vec<_>>(),
        )
    };
    let region = Region2 {
        outer: ring(&[
            (0.0, 0.0),
            (12.0, 0.0),
            (12.0, 10.0),
            (8.0, 10.0),
            (8.0, 4.0),
            (4.0, 4.0),
            (4.0, 10.0),
            (0.0, 10.0),
        ]),
        holes: vec![
            ring(&[(1.0, 5.0), (3.0, 5.0), (3.0, 9.0), (1.0, 9.0)]),
            ring(&[(9.0, 1.0), (11.0, 1.0), (11.0, 3.0), (9.0, 3.0)]),
        ],
    };
    // Direct interval subtraction from the two arms and the two rectangular
    // holes, not a second implementation of edge crossing / parity.
    let mut expected = Vec::new();
    for (y, intervals) in [
        (0.0, &[(0.0, 12.0)][..]),
        (2.0, &[(0.0, 9.0), (11.0, 12.0)][..]),
        (4.0, &[(0.0, 4.0), (8.0, 12.0)][..]),
        (6.0, &[(0.0, 1.0), (3.0, 4.0), (8.0, 12.0)][..]),
        (8.0, &[(0.0, 1.0), (3.0, 4.0), (8.0, 12.0)][..]),
    ] {
        expected.extend(
            intervals
                .iter()
                .map(|&(a, b)| (transform(a, y + phase), transform(b, y + phase))),
        );
    }
    Case {
        name: if rotated {
            "rotated U with two holes"
        } else if phase == 0.0 {
            "U with two holes and boundary rows"
        } else {
            "U with two holes and shifted lattice"
        },
        region,
        origin: transform(0.0, phase),
        angle: if rotated { FRAC_PI_2 } else { 0.0 },
        spacing: 2.0,
        expected,
        area: 84.0,
        length: 42.0,
    }
}

pub(crate) fn cases() -> Vec<Case> {
    let square = Case {
        name: "diagonal square and corner tangencies",
        region: Region2 {
            outer: polygon(&[p(0.0, 0.0), p(6.0, 0.0), p(6.0, 6.0), p(0.0, 6.0)]),
            holes: vec![],
        },
        origin: Vec2::ZERO,
        angle: FRAC_PI_4,
        spacing: SQRT_2,
        // y - x = -4, -2, 0, 2, 4. The +/-6 rows touch only a vertex.
        expected: vec![
            (p(4.0, 0.0), p(6.0, 2.0)),
            (p(2.0, 0.0), p(6.0, 4.0)),
            (p(0.0, 0.0), p(6.0, 6.0)),
            (p(0.0, 2.0), p(4.0, 6.0)),
            (p(0.0, 4.0), p(2.0, 6.0)),
        ],
        area: 36.0,
        length: 18.0 * SQRT_2,
    };
    let triangle = Case {
        name: "triangle horizontal edge and tangent vertex",
        region: Region2 {
            outer: polygon(&[p(0.0, 0.0), p(8.0, 0.0), p(4.0, 4.0)]),
            holes: vec![],
        },
        origin: Vec2::ZERO,
        angle: 0.0,
        spacing: 2.0,
        expected: vec![(p(0.0, 0.0), p(8.0, 0.0)), (p(2.0, 2.0), p(6.0, 2.0))],
        area: 16.0,
        length: 12.0,
    };
    vec![
        u_case(false, 0.0),
        u_case(false, 0.5),
        u_case(true, 0.0),
        square,
        triangle,
    ]
}

pub(crate) fn assert_segments(name: &str, actual: &[Segment], expected: &[Segment]) {
    assert_eq!(actual.len(), expected.len(), "{name}: segment count");
    let mut matched = vec![false; expected.len()];
    for &(a, b) in actual {
        let i = expected
            .iter()
            .enumerate()
            .position(|(i, &(c, d))| !matched[i] && a.dist(c) < 1e-7 && b.dist(d) < 1e-7)
            .unwrap_or_else(|| panic!("{name}: unexpected segment {a:?} -> {b:?}"));
        matched[i] = true;
    }
}

#[test]
fn fixture_area_lattice_and_paper_contract() {
    for c in cases() {
        assert!((c.region.area() - c.area).abs() < 1e-7, "{}", c.name);
        let (sin, cos) = if c.angle == FRAC_PI_4 {
            (FRAC_1_SQRT_2, FRAC_1_SQRT_2)
        } else {
            c.angle.sin_cos()
        };
        let u = p(cos, sin);
        let n = p(-sin, cos);
        let mut length = 0.0;
        for &(a, b) in &c.expected {
            let row = (a - c.origin).dot(n) / c.spacing;
            assert!((row - row.round()).abs() < 1e-7, "{}", c.name);
            assert!((b - a).dot(n).abs() < 1e-7, "{}", c.name);
            assert!((b - a).dot(u) > 0.0, "{}", c.name);
            length += a.dist(b);
        }
        assert!((length - c.length).abs() < 1e-7, "{}", c.name);
        let items = c
            .expected
            .iter()
            .map(|&(a, b)| Item::Stroke {
                path: vec![Seg2::Line { a, b }],
                closed: false,
                width_mm: 0.25,
            })
            .collect();
        Scene {
            size_mm: p(210.0, 297.0),
            groups: vec![Group {
                object: 1,
                kind: ObjectKind::DrawingBorder,
                items,
            }],
        }
        .validate()
        .unwrap();
        let mut reordered = c.expected.clone();
        reordered.reverse();
        assert_segments(c.name, &reordered, &c.expected);
    }
}
