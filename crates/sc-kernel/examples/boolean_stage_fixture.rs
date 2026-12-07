//! Independent native B-rep Boolean benchmark. No changes to kernel algorithms.
use serde_json::{Value, json};
use solidcraft_geom::Vec3;
use solidcraft_kernel::{
    Body, BoolOp, Result, boolean, box_solid, capture_boolean_diagnostics, cylinder, guard,
    join_apart, measure_volume, profile, sphere,
};
use std::{hint::black_box, time::Instant};

struct Fixture {
    a: Body,
    b: Body,
    va: f64,
    vb: f64,
    vi: f64,
    tolerance: f64,
}

fn cube(origin: Vec3) -> Result<Body> {
    box_solid(origin, origin + Vec3::new(10., 10., 10.))
}

fn compound(count: usize, offset: f64) -> Result<Body> {
    let pieces = (0..count)
        .map(|i| cube(Vec3::new(i as f64 * 30. + offset, 0., 0.)))
        .collect::<Result<Vec<_>>>()?;
    Ok(join_apart(&pieces)?.expect("fixture pieces are separated"))
}

fn fixture(name: &str) -> Result<Fixture> {
    let (a, b, va, vb, vi, tolerance) = match name {
        "overlap" | "apart" | "touch" | "thin" | "translated" => {
            let origin = if name == "translated" {
                Vec3::new(100_000., -100_000., 80_000.)
            } else {
                Vec3::ZERO
            };
            let offset = match name {
                "apart" => 12.,
                "touch" => 10.,
                "thin" => 9.999,
                _ => 5.,
            };
            (
                cube(origin)?,
                cube(origin + Vec3::X * offset)?,
                1000.,
                1000.,
                (10.0_f64 - offset).max(0.) * 100.,
                1e-5,
            )
        }
        "contained" => (
            cube(Vec3::ZERO)?,
            box_solid(Vec3::new(2., 2., 2.), Vec3::new(8., 8., 8.))?,
            1000.,
            216.,
            216.,
            1e-5,
        ),
        "sphere_lens" => {
            let v = 4. * std::f64::consts::PI * 5_f64.powi(3) / 3.;
            // Equal radius r=5, centre distance d=5; V=pi(4r+d)(2r-d)^2/12.
            let vi = std::f64::consts::PI * 25. * 25. / 12.;
            (
                sphere(Vec3::ZERO, 5.)?,
                sphere(Vec3::X * 5., 5.)?,
                v,
                v,
                vi,
                0.005 * v,
            )
        }
        "crossed_cylinders" => {
            let v = std::f64::consts::PI * 3_f64.powi(2) * 12.;
            // Perpendicular equal cylinders, long enough to contain the Steinmetz solid.
            (
                cylinder(Vec3::X * -6., Vec3::X, 3., 12.)?,
                cylinder(Vec3::Y * -6., Vec3::Y, 3., 12.)?,
                v,
                v,
                16. * 3_f64.powi(3) / 3.,
                0.005 * v,
            )
        }
        "compound8" | "compound32" => {
            let n = if name == "compound8" { 8 } else { 32 };
            let count = n as f64;
            (
                compound(n, 0.)?,
                compound(n, 5.)?,
                1000. * count,
                1000. * count,
                500. * count,
                1e-5 * count,
            )
        }
        _ => panic!("unknown case: {name}"),
    };
    Ok(Fixture { a, b, va, vb, vi, tolerance })
}

// Stable stack marker for optional perf/DHAT attribution. Keep setup/validation outside.
#[inline(never)]
fn run_boolean(a: &Body, b: &Body, op: BoolOp) -> (Result<Option<Body>>, solidcraft_kernel::BooleanDiagnostics, f64, f64) {
    let start = Instant::now();
    let ((result, diagnostics), times) =
        profile::capture(|| capture_boolean_diagnostics(|| black_box(boolean(black_box(a), black_box(b), op))));
    (result, diagnostics, start.elapsed().as_secs_f64() * 1000., times.boolean_ms)
}

fn one(name: &str, op_name: &str, op: BoolOp, f: &Fixture, iteration: usize) -> Value {
    let expected = match op {
        BoolOp::Union => f.va + f.vb - f.vi,
        BoolOp::Cut => f.va - f.vi,
        BoolOp::Intersect => f.vi,
    };
    let (result, diagnostics, wall_ms, kernel_ms) = run_boolean(&f.a, &f.b, op);
    let unverified = diagnostics.truncated || diagnostics.unverified().is_some();
    let approximate = diagnostics.events.iter().any(|e| e.strategy.alters_result());
    let mut volume = None;
    let mut closed = None;
    let mut faces = None;
    let mut detail = None;
    let status = match result {
        Err(e) => {
            detail = Some(e.to_string());
            "kernel_error"
        }
        Ok(None) if expected == 0. && !unverified && !approximate => "expected_empty",
        Ok(None) => "unexpected_or_unverified_empty",
        Ok(Some(body)) => {
            faces = Some(body.face_count());
            closed = guard("benchmark topology", || {
                Ok(solidcraft_kernel::boolean_checked::has_closed_native_shells(&body))
            }).ok();
            match guard("benchmark volume", || measure_volume(&body)) {
                Ok(v) if v.is_finite() => volume = Some(v),
                Ok(_) => detail = Some("nonfinite volume".into()),
                Err(e) => detail = Some(e.to_string()),
            }
            if unverified {
                "unverified"
            } else if approximate {
                "approximate"
            } else if expected > 0. && closed == Some(true)
                && volume.is_some_and(|v| (v - expected).abs() <= f.tolerance)
            {
                "validated_nonempty"
            } else {
                "oracle_failed"
            }
        }
    };
    json!({
        "case": name, "operation": op_name, "iteration": iteration,
        "wall_ms": wall_ms, "kernel_ms": kernel_ms, "status": status,
        "input_faces": [f.a.face_count(), f.b.face_count()],
        "input_shells": [f.a.shell_count(), f.b.shell_count()],
        "output_faces": faces, "closed": closed, "volume": volume,
        "expected_volume": expected, "absolute_volume_tolerance": f.tolerance,
        "detail": detail, "diagnostics": diagnostics,
    })
}

fn main() -> std::result::Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().collect();
    if args.len() != 5 {
        return Err("usage: boolean_stage_fixture CASE union|difference|intersection REPEAT fresh|reuse".into());
    }
    let op = match args[2].as_str() {
        "union" => BoolOp::Union,
        "difference" => BoolOp::Cut,
        "intersection" => BoolOp::Intersect,
        _ => return Err("unknown operation".into()),
    };
    let repeat: usize = args[3].parse()?;
    if !(1..=10000).contains(&repeat) || !matches!(args[4].as_str(), "fresh" | "reuse") {
        return Err("invalid repetition count or operand mode".into());
    }
    let shared = if args[4] == "reuse" { Some(fixture(&args[1])?) } else { None };
    for i in 0..repeat {
        let row = match &shared {
            Some(f) => one(&args[1], &args[2], op, f, i),
            None => one(&args[1], &args[2], op, &fixture(&args[1])?, i),
        };
        println!("{row}");
    }
    Ok(())
}
