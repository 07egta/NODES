//! Dev-only numeric probe for scripts/compare_smlib_area.py.
use solidcraft_geom::Vec3;
use solidcraft_geom::bspline::NurbsSurface;
use solidcraft_geom::mass_quadrature::surface_area;
use std::time::Instant;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let knots = vec![0.0, 0.0, 1.0, 1.0];
    let o = Vec3::new(1000.0, -200.0, 30.0);
    let plane = NurbsSurface::new(
        [1, 1],
        [knots.clone(), knots.clone()],
        &[o, o + Vec3::X * 3.0, o + Vec3::Y * 4.0, o + Vec3::X * 3.0 + Vec3::Y * 4.0],
        &[1.0; 4],
    )?;
    let (r, h) = (3.0, 5.0);
    let w = std::f64::consts::FRAC_1_SQRT_2;
    let cylinder = NurbsSurface::new(
        [2, 1],
        [vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0], knots],
        &[
            Vec3::new(r, 0.0, 0.0),
            Vec3::new(r, r, 0.0),
            Vec3::new(0.0, r, 0.0),
            Vec3::new(r, 0.0, h),
            Vec3::new(r, r, h),
            Vec3::new(0.0, r, h),
        ],
        &[1.0, w, 1.0, 1.0, w, 1.0],
    )?;
    let mut results = Vec::new();
    for (name, surface) in [("plane", plane), ("quarter_cylinder", cylinder)] {
        let mut times = Vec::new();
        let result = surface_area(&surface, 1e-9, 1e-10)?;
        for _ in 0..31 {
            let start = Instant::now();
            std::hint::black_box(surface_area(std::hint::black_box(&surface), 1e-9, 1e-10)?);
            times.push(start.elapsed().as_secs_f64() * 1e6);
        }
        times.sort_by(f64::total_cmp);
        results.push(serde_json::json!({
            "case": name,
            "area": result.area,
            "estimate": result.estimated_error,
            "evaluations": result.evaluations,
            "median_us": times.get(15)
        }));
    }
    println!("{}", serde_json::to_string(&results)?);
    Ok(())
}
