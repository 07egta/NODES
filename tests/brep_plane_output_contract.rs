//! B-rep/plane output contract fixtures for a future native node adapter.
//! The input payloads are analytic, synthetic SectionGeometry values, NOT
//! recorded intersection-kernel or Grasshopper executions.
use serde::Deserialize;
use solidcraft_geom::{Plane, Seg2, Vec3, section::SectionGeometry};

#[derive(Deserialize)]
struct Corpus {
    provenance: String,
    tolerance_mm: f64,
    cases: Vec<Case>,
}

#[derive(Deserialize)]
struct Case {
    name: String,
    boxes: Vec<[[f64; 3]; 2]>,
    section: SectionGeometry,
    expected_curves: Vec<ExpectedCurve>,
    expected_points: Vec<Vec3>,
}

#[derive(Deserialize)]
struct ExpectedCurve {
    closed: bool,
    points: Vec<Vec3>,
}

fn corpus() -> Corpus {
    serde_json::from_str(include_str!("fixtures/brep_plane_output_contract.json")).unwrap()
}

fn near(a: Vec3, b: Vec3, tol: f64) -> bool {
    (a - b).len() <= tol
}

fn insert_unique(points: &mut Vec<Vec3>, p: Vec3, tol: f64) {
    if !points.iter().any(|&q| near(p, q, tol)) {
        points.push(p);
    }
}

// Independent analytic witness for axis-aligned boxes. Enumerate their edges,
// not the fixture's section curves. Face-coincident cases are deliberately
// excluded: the public GH docs do not specify a normalization for those.
fn box_witnesses(bounds: [[f64; 3]; 2], plane: Plane, tol: f64) -> Vec<Vec3> {
    let corners: [Vec3; 8] = std::array::from_fn(|i| {
        Vec3::new(
            bounds[i & 1][0],
            bounds[(i >> 1) & 1][1],
            bounds[(i >> 2) & 1][2],
        )
    });
    let mut hits = Vec::new();
    for (i, &a) in corners.iter().enumerate() {
        let ha = plane.height(a);
        if ha.abs() <= tol {
            insert_unique(&mut hits, a, tol);
        }
        for axis in 0..3 {
            let j = i ^ (1 << axis);
            if j <= i {
                continue;
            }
            let b = corners[j];
            let hb = plane.height(b);
            if (ha > tol && hb < -tol) || (ha < -tol && hb > tol) {
                let t = ha / (ha - hb);
                insert_unique(&mut hits, a + (b - a) * t, tol);
            }
        }
    }
    hits
}

// Test-only projection of the result contract, not a production node adapter.
// Closed paths use the real public to_loop API. Open wires must stay open.
fn world_wire(section: &SectionGeometry, index: usize, tol: f64) -> Vec<Vec3> {
    let wire = &section.wires[index];
    let id = u32::try_from(index).unwrap();
    let segments: Vec<Seg2> = if wire.closed {
        section.to_loop(id, tol).unwrap().segs
    } else {
        assert!(section.to_loop(id, tol).is_err());
        wire.curves
            .iter()
            .map(|u| {
                let segment = section.curves[u.curve as usize].geometry;
                if u.forward {
                    segment
                } else {
                    segment.reversed()
                }
            })
            .collect()
    };
    // These analytic fixtures contain only line segments. Do not generalize
    // this projection into a lossy conversion for arcs or NURBS curves.
    assert!(segments.iter().all(|s| matches!(s, Seg2::Line { .. })));
    let mut points: Vec<_> = segments
        .iter()
        .map(|s| section.plane.to_world(s.start()))
        .collect();
    if !wire.closed {
        points.push(section.plane.to_world(segments.last().unwrap().end()));
    }
    points
}

#[test]
fn fixture_c_and_p_are_independent_world_space_outputs() {
    let corpus = corpus();
    assert!(corpus.provenance.contains("not runtime"));
    let tol = corpus.tolerance_mm;
    assert_eq!(corpus.cases.len(), 6);
    for case in &corpus.cases {
        let section = &case.section;
        section.validate_structure(tol).unwrap();
        let before = section.clone();
        assert_eq!(
            section.wires.len(),
            case.expected_curves.len(),
            "{}: C count",
            case.name
        );
        assert_eq!(
            section.contacts.len(),
            case.expected_points.len(),
            "{}: P count",
            case.name
        );
        for (i, expected) in case.expected_curves.iter().enumerate() {
            assert_eq!(section.wires[i].closed, expected.closed, "{}", case.name);
            let actual = world_wire(section, i, tol);
            assert_eq!(actual.len(), expected.points.len(), "{}", case.name);
            for (&a, &b) in actual.iter().zip(&expected.points) {
                assert!(near(a, b, tol), "{}: C {a:?} != {b:?}", case.name);
            }
        }
        for (&local, &expected) in section.contacts.iter().zip(&case.expected_points) {
            let actual = section.plane.to_world(local);
            assert!(
                near(actual, expected, tol),
                "{}: P {actual:?} != {expected:?}",
                case.name
            );
        }
        assert_eq!(*section, before);
    }
}

#[test]
fn literal_oracles_match_independent_box_edge_witnesses() {
    let corpus = corpus();
    let tol = corpus.tolerance_mm;
    for case in &corpus.cases {
        let plane = case.section.plane;
        let mut witnesses = Vec::new();
        for &bounds in &case.boxes {
            for hit in box_witnesses(bounds, plane, tol) {
                insert_unique(&mut witnesses, hit, tol);
            }
        }
        let expected: Vec<_> = case
            .expected_curves
            .iter()
            .flat_map(|curve| curve.points.iter().copied())
            .chain(case.expected_points.iter().copied())
            .collect();
        assert_eq!(witnesses.len(), expected.len(), "{}", case.name);
        for &point in &expected {
            assert!(
                plane.height(point).abs() <= tol,
                "{}: point off plane",
                case.name
            );
            assert!(
                witnesses.iter().any(|&w| near(w, point, tol)),
                "{}: missing witness {point:?}",
                case.name
            );
        }
        for witness in witnesses {
            assert!(
                expected.iter().any(|&p| near(p, witness, tol)),
                "{}: unexpected witness {witness:?}",
                case.name
            );
        }
    }
}

#[test]
fn malformed_result_is_not_a_successful_empty_section() {
    let mut corpus = corpus();
    let mut section = corpus.cases.remove(0).section;
    section.wires[0].curves[0].curve = u32::MAX;
    assert!(section.validate_structure(corpus.tolerance_mm).is_err());
    assert!(section.to_loop(0, corpus.tolerance_mm).is_err());
}
