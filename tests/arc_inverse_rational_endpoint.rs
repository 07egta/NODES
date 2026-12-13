//! Independent regression for the degree-one rational arc-length inverse.
//! The expected parameters use the exact weighted-distance ratio evaluated
//! from the binary64 input values at 180 decimal digits, not curve sampling.
use nodes::curve_geometry::{CurveGeometry, NurbsCurve};

fn line(length: f64, weights: [f64; 2]) -> CurveGeometry {
    CurveGeometry::nurbs(
        NurbsCurve::new(
            1,
            vec![[0.; 3], [length, 0., 0.]],
            weights.to_vec(),
            vec![0., 0., 1., 1.],
        )
        .unwrap(),
    )
}

#[test]
fn weighted_line_preserves_the_last_representable_distance() {
    let curve = line(3., [1e-12, 1.]);
    let table = curve.length_table(&|| false).unwrap();
    assert_eq!(table.total(), 3.);
    let s = table.total().next_down();
    let t = table.parameter(&curve, s, &|| false).unwrap();
    // Baseline: 0.9998889900221208, an error of about 3.7e-5.
    assert!((t - 0.999851992172943).abs() <= 2. * f64::EPSILON);
    assert_eq!(table.parameter(&curve, 0., &|| false).unwrap(), 0.);
    assert_eq!(
        table.parameter(&curve, table.total(), &|| false).unwrap(),
        1.
    );
}

#[test]
fn reversed_weighted_line_preserves_a_subnormal_parameter() {
    let curve = line(1e10, [1e-12, 1.]).reversed();
    let table = curve.length_table(&|| false).unwrap();
    assert_eq!(table.total(), 1e10);
    let s = f64::from_bits(1);
    let t = table.parameter(&curve, s, &|| false).unwrap();
    // Baseline normalizes s/len to zero before compensating the weight ratio.
    assert_eq!(t.to_bits(), 100);
}

#[test]
fn tiny_weighted_line_keeps_a_resolved_inverse() {
    let curve = line(1e-310, [1e-12, 1.]);
    let table = curve.length_table(&|| false).unwrap();
    assert_eq!(table.total(), 1e-310);
    let s = table.total().next_down();
    let t = table.parameter(&curve, s, &|| false).unwrap();
    assert!((t - 0.9529195201826217).abs() <= 4. * f64::EPSILON);
}

#[test]
fn closed_weighted_triangle_has_ordered_join_and_exact_seam() {
    let curve = CurveGeometry::nurbs(
        NurbsCurve::new(
            1,
            vec![[0., 0., 0.], [3., 0., 0.], [3., 4., 0.], [0., 0., 0.]],
            vec![1e-12, 1., 1., 1e-12],
            vec![0., 0., 0.25, 0.75, 1., 1.],
        )
        .unwrap(),
    );
    assert!(curve.closed().unwrap());
    let table = curve.length_table(&|| false).unwrap();
    assert_eq!(table.total(), 12.);
    let before = table
        .parameter(&curve, 3_f64.next_down(), &|| false)
        .unwrap();
    let join = table.parameter(&curve, 3., &|| false).unwrap();
    let after = table.parameter(&curve, 3_f64.next_up(), &|| false).unwrap();
    assert!((before - 0.25 * 0.999851992172943).abs() <= f64::EPSILON);
    assert_eq!(join, 0.25);
    assert!(before < join && join < after);
    assert_eq!(table.parameter(&curve, 0., &|| false).unwrap(), 0.);
    assert_eq!(
        table.parameter(&curve, table.total(), &|| false).unwrap(),
        1.
    );
}

#[test]
fn zero_length_keeps_start_parameter_and_rejects_other_distances() {
    let curve = line(0., [1e-12, 1.]);
    let table = curve.length_table(&|| false).unwrap();
    assert_eq!(table.total(), 0.);
    assert_eq!(table.parameter(&curve, 0., &|| false).unwrap(), 0.);
    assert!(table.parameter(&curve, 1., &|| false).is_err());
    assert!(table.parameter(&curve, f64::NAN, &|| false).is_err());
}
