//! Ω06: an independent analytic box oracle and strict acceptance contract.
use solidcraft_geom::Vec3;
use solidcraft_kernel::boolean_checked::{BooleanStatus, boolean_strict};
use solidcraft_kernel::{Body, BoolOp, box_solid, measure_mass};

fn cube(x: f64) -> Body {
    box_solid(Vec3::new(x, 0., 0.), Vec3::new(x + 10., 10., 10.)).unwrap()
}

fn expected(x: f64, op: BoolOp) -> f64 {
    let overlap = (10.0 - x.abs()).max(0.0) * 100.0;
    match op {
        BoolOp::Union => 2000.0 - overlap,
        BoolOp::Intersect => overlap,
        BoolOp::Cut => 1000.0 - overlap,
    }
}

#[test]
fn strict_overlapping_boxes() {
    let (a, b) = (cube(0.), cube(5.));
    for op in [BoolOp::Union, BoolOp::Intersect, BoolOp::Cut] {
        let r = boolean_strict(&a, &b, op, &|| false);
        assert_eq!(r.status, BooleanStatus::Success, "{op:?}: {}", r.detail);
        let body = r.body.unwrap();
        assert!(!body.is_mesh());
        assert!(body.validity().is_empty(), "{:?}", body.validity());
        let v = measure_mass(&body).unwrap().volume;
        assert!((v - expected(5., op)).abs() < 1e-5, "{op:?}: {v}");
    }
}

#[test]
fn strict_empty_and_cancelled_never_carry_approximate_bodies() {
    let a = cube(0.);
    let r = boolean_strict(&a, &a, BoolOp::Cut, &|| false);
    assert_ne!(r.status, BooleanStatus::Success, "{}", r.detail);
    assert!(r.body.is_none());
    let r = boolean_strict(&a, &a, BoolOp::Union, &|| true);
    assert_eq!(r.status, BooleanStatus::Cancelled);
    assert!(r.body.is_none());
}

#[test]
#[ignore = "bounded adversarial campaign; run explicitly in release and record statuses"]
fn strict_contact_campaign() {
    let a = cube(0.);
    let mut offsets = vec![0.0, 5.0, 10.0, 15.0];
    for k in 1..=9 {
        let d = 10_f64.powi(-k);
        offsets.extend([d, 10.0 - d, 10.0 + d, -10.0 - d, -10.0 + d]);
    }
    let mut state = 0x06_2026_u64;
    for _ in 0..32 {
        state = state.wrapping_mul(6364136223846793005).wrapping_add(1);
        offsets.push(((state >> 32) % 2001) as f64 / 100.0 - 10.0);
    }
    let mut counts = std::collections::BTreeMap::<String, usize>::new();
    let mut wrong = Vec::new();
    let start = std::time::Instant::now();
    for x in offsets {
        let b = cube(x);
        for op in [BoolOp::Union, BoolOp::Intersect, BoolOp::Cut] {
            let r = boolean_strict(&a, &b, op, &|| false);
            *counts.entry(format!("{:?}", r.status)).or_default() += 1;
            if r.status == BooleanStatus::Success {
                let body = r.body.expect("success without body");
                let want = expected(x, op);
                let got = measure_mass(&body).unwrap().volume;
                if body.is_mesh()
                    || !body.validity().is_empty()
                    || want <= 0.0
                    || !got.is_finite()
                    || (got - want).abs() > (want.abs() * 1e-7).max(1e-9)
                {
                    wrong.push(format!(
                        "offset={x:.17e}, {op:?}: got={got:.17e}, expected={want:.17e}"
                    ));
                }
            } else {
                assert!(
                    r.body.is_none(),
                    "non-success body at {x:.17e}: {:?}",
                    r.status
                );
                eprintln!("offset={x:.17e}, {op:?}: {:?}: {}", r.status, r.detail);
            }
        }
    }
    eprintln!(
        "status counts={counts:?}, elapsed={:?}, wrong={wrong:?}",
        start.elapsed()
    );
    assert!(wrong.is_empty(), "incorrect accepted candidates: {wrong:?}");
}
