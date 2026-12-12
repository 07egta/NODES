//! Independent material and orientation oracle for the planar Boolean fallback.
use solidcraft_geom::Vec3;
use solidcraft_kernel::{Body, BoolOp, Result, boolean, box_solid, measure_mass, planar_boolean};

#[derive(Clone, Copy)]
struct BoxOracle {
    min: Vec3,
    max: Vec3,
}

impl BoxOracle {
    fn new(min: Vec3, max: Vec3) -> Self {
        Self { min, max }
    }

    fn body(self) -> Result<Body> {
        box_solid(self.min, self.max)
    }

    fn contains(self, p: Vec3) -> bool {
        p.x >= self.min.x
            && p.x <= self.max.x
            && p.y >= self.min.y
            && p.y <= self.max.y
            && p.z >= self.min.z
            && p.z <= self.max.z
    }

    fn volume(self) -> f64 {
        let d = self.max - self.min;
        d.x.max(0.) * d.y.max(0.) * d.z.max(0.)
    }
}

fn material(a: BoxOracle, b: BoxOracle, op: BoolOp, p: Vec3) -> bool {
    match op {
        BoolOp::Union => a.contains(p) || b.contains(p),
        BoolOp::Cut => a.contains(p) && !b.contains(p),
        BoolOp::Intersect => a.contains(p) && b.contains(p),
    }
}

fn expected(a: BoxOracle, b: BoxOracle, op: BoolOp) -> f64 {
    let shared = BoxOracle::new(a.min.max(b.min), a.max.min(b.max)).volume();
    match op {
        BoolOp::Union => a.volume() + b.volume() - shared,
        BoolOp::Cut => a.volume() - shared,
        BoolOp::Intersect => shared,
    }
}

fn check_candidate(
    result: Option<Body>,
    a: BoxOracle,
    b: BoxOracle,
    op: BoolOp,
    label: &str,
) -> Result<()> {
    let want = expected(a, b, op);
    if want == 0. {
        assert!(result.is_none(), "{label}, {op:?}: expected no solid");
        return Ok(());
    }
    let body = result.expect("positive analytic volume must not disappear");
    assert!(!body.is_mesh(), "{label}, {op:?}: expected native B-rep");
    assert!(
        body.validity().is_empty(),
        "{label}, {op:?}: {:?}",
        body.validity()
    );
    let volume = measure_mass(&body)?.volume;
    assert!(
        (volume - want).abs() < 1e-6,
        "{label}, {op:?}: {volume} vs {want}"
    );

    // Independent signed tetrahedron sum about a local origin, plus inward/outward
    // material probes at every nondegenerate triangle. The latter catches reversed
    // cavity faces or a retained internal contact face even with a positive total.
    let mesh = body.tessellate(0.01)?;
    let origin = a.min;
    let mut signed = 0.0;
    let mut checked = 0;
    for t in &mesh.triangles {
        let [p, q, r] = mesh.tri(t).expect("triangle references");
        let Some(n) = (q - p).cross(r - p).normalized() else {
            continue;
        };
        signed += (p - origin).dot((q - origin).cross(r - origin)) / 6.;
        // Probe slightly away from triangle centroids and the shared contact planes.
        let c = p + ((q - p) + (r - p)) / 3.;
        assert!(
            material(a, b, op, c - n * 1e-4),
            "{label}, {op:?}: inward probe {c:?}"
        );
        assert!(
            !material(a, b, op, c + n * 1e-4),
            "{label}, {op:?}: outward probe {c:?}"
        );
        checked += 1;
    }
    assert!(checked > 0, "{label}, {op:?}: no usable boundary");
    assert!(
        (signed - want).abs() < 1e-6,
        "{label}, {op:?}: signed {signed} vs {want}"
    );
    Ok(())
}

#[test]
fn native_and_planar_boolean_box_oracles() -> Result<()> {
    let a = BoxOracle::new(Vec3::ZERO, Vec3::new(10., 10., 10.));
    let cases = [
        (
            "overlap",
            BoxOracle::new(Vec3::new(5., 0., 0.), Vec3::new(15., 10., 10.)),
        ),
        (
            "face contact",
            BoxOracle::new(Vec3::new(10., 0., 0.), Vec3::new(20., 10., 10.)),
        ),
        (
            "gap",
            BoxOracle::new(Vec3::new(12., 0., 0.), Vec3::new(22., 10., 10.)),
        ),
        (
            "contained cavity",
            BoxOracle::new(Vec3::new(2., 3., 4.), Vec3::new(6., 7., 8.)),
        ),
        ("identical", a),
        (
            "through hole",
            BoxOracle::new(Vec3::new(2., 3., -1.), Vec3::new(6., 7., 11.)),
        ),
    ];
    for (label, b) in cases {
        for (target, tool) in [(a, b), (b, a)] {
            let (target_body, tool_body) = (target.body()?, tool.body()?);
            for op in [BoolOp::Union, BoolOp::Cut, BoolOp::Intersect] {
                check_candidate(
                    planar_boolean(&target_body, &tool_body, op)?,
                    target,
                    tool,
                    op,
                    label,
                )?;
                check_candidate(
                    boolean(&target_body, &tool_body, op)?,
                    target,
                    tool,
                    op,
                    label,
                )?;
            }
        }
    }
    Ok(())
}
