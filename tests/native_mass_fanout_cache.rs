//! Diagnostic baseline for sharing a successful full mass measurement between actual node operators.
use nodes::kernel_bridge::{cylinder, torus, translate};
use nodes::kernel_ops::{self, MassProperties};
use nodes::model::{NodeKind, Value};
use std::hint::black_box;
use std::sync::Arc;
use std::time::Instant;

fn props_bits(m: MassProperties) -> [u64; 5] {
    [
        m.area.to_bits(),
        m.volume.to_bits(),
        m.centroid[0].to_bits(),
        m.centroid[1].to_bits(),
        m.centroid[2].to_bits(),
    ]
}

#[test]
#[ignore = "explicit baseline measurement; times are not pass/fail limits"]
fn warm_mesh_area_and_centroid_fanout_reports_native_measurement_baseline() {
    let stop = &|| false;
    let center = [3., -7., 11.];
    let native = translate(&torus(20., 3., stop).unwrap(), center, stop).unwrap();
    assert!(native.is_closed() && native.native_is_closed() && !native.body().is_mesh());
    assert!(
        native.body().certified_area(stop).is_none(),
        "fixture must exercise native full-mass fallback"
    );
    let input = Value::Brep(Arc::new(native));
    let Value::Brep(body) = &input else {
        unreachable!()
    };
    let expected_area = 240. * std::f64::consts::PI.powi(2);
    let expected_volume = 360. * std::f64::consts::PI.powi(2);
    let warm = kernel_ops::mass_properties(body, stop).unwrap();
    assert!((warm.area / expected_area - 1.).abs() < 0.005);
    assert!((warm.volume / expected_volume - 1.).abs() < 0.005);
    assert!(
        warm.centroid
            .iter()
            .zip(center)
            .all(|(&a, b)| (a - b).abs() < 0.03)
    );
    let warm_bits = props_bits(warm);
    let mut full = Vec::new();
    let mut area = Vec::new();
    let mut centroid = Vec::new();
    for sample in 0..12 {
        // Direct node dispatch bypasses evaluator-output cache, not the body's warmed tessellation.
        let run_area = || {
            let at = Instant::now();
            let values =
                nodes::nurbs_nodes::run(NodeKind::ExactArea, &[black_box(&input)], stop).unwrap();
            let ns = at.elapsed().as_nanos();
            let [Value::Number(value)] = values.as_slice() else {
                panic!("area shape changed")
            };
            assert_eq!(value.to_bits(), warm.area.to_bits());
            ns
        };
        let run_centroid = || {
            let at = Instant::now();
            let values =
                nodes::nurbs_nodes::run(NodeKind::ExactCentroid, &[black_box(&input)], stop)
                    .unwrap();
            let ns = at.elapsed().as_nanos();
            let [Value::Point(value)] = values.as_slice() else {
                panic!("centroid shape changed")
            };
            assert_eq!(value.map(f64::to_bits), warm.centroid.map(f64::to_bits));
            ns
        };
        if sample % 2 == 0 {
            area.push(run_area());
            centroid.push(run_centroid());
        } else {
            centroid.push(run_centroid());
            area.push(run_area());
        }
        let at = Instant::now();
        let value = kernel_ops::mass_properties(black_box(body), stop).unwrap();
        full.push(at.elapsed().as_nanos());
        assert_eq!(props_bits(value), warm_bits);
    }
    let summary = |mut ns: Vec<u128>| {
        ns.sort_unstable();
        [ns[0], ns[ns.len() / 2], ns[ns.len() - 1]]
    };
    let control = cylinder([0.; 3], [0., 0., 1.], 3., 8., stop).unwrap();
    let analytic = control
        .body()
        .certified_area(stop)
        .expect("cylinder uses existing certified path");
    assert!((kernel_ops::exact_area(&control, stop).unwrap() - analytic).abs() <= 1e-12);
    println!(
        "warm-native-torus: area={:.9} volume={:.9} center={:?}; ns min/median/max: full {:?}, area {:?}, centroid {:?}",
        warm.area,
        warm.volume,
        warm.centroid,
        summary(full),
        summary(area),
        summary(centroid)
    );
}
