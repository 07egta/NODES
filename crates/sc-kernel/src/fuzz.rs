//! Robustness checks on random inputs (`solidcraft-cli fuzz`, docs/robustness.md): a small
//! seeded random generator, and the boolean volume identity on random pairs of primitives
//! placed on a coarse grid, so coincident faces and tangencies come up often.

use serde::Serialize;
use solidcraft_geom::Vec3;

use crate::{Body, BoolOp, boolean, box_solid, cylinder, measure, sphere, torus};

/// xorshift64*: small, fast, and the same everywhere (wasm included).
#[derive(Clone, Debug)]
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Rng {
        // Spread nearby seeds apart (splitmix64), never zero.
        let mut z = seed.wrapping_add(0x9E37_79B9_7F4A_7C15);
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        Rng((z ^ (z >> 31)) | 1)
    }
    pub fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    /// 0…n−1 (0 when n is 0).
    pub fn below(&mut self, n: usize) -> usize {
        if n == 0 { 0 } else { (self.next_u64() % n as u64) as usize }
    }
    /// In [0, 1).
    pub fn unit(&mut self) -> f64 {
        (self.next_u64() >> 11) as f64 / (1u64 << 53) as f64
    }
    pub fn chance(&mut self, p: f64) -> bool {
        self.unit() < p
    }
    pub fn pick<T: Copy>(&mut self, xs: &[T]) -> Option<T> {
        xs.get(self.below(xs.len())).copied()
    }
    /// A multiple of `step` in [lo, hi].
    pub fn grid(&mut self, lo: f64, hi: f64, step: f64) -> f64 {
        let n = ((hi - lo) / step).floor().max(0.0) as usize;
        lo + step * self.below(n + 1) as f64
    }
}

/// A primitive used by the boolean checks, as plain data (so a failure can be written down).
#[derive(Clone, Debug, Serialize)]
pub enum Shape {
    Box { a: [f64; 3], b: [f64; 3] },
    Cylinder { base: [f64; 3], axis: [f64; 3], radius: f64, height: f64 },
    Sphere { center: [f64; 3], radius: f64 },
    Torus { center: [f64; 3], major: f64, minor: f64 },
}

impl Shape {
    pub fn body(&self) -> crate::Result<Body> {
        let v = |p: &[f64; 3]| Vec3::new(p[0], p[1], p[2]);
        match self {
            Shape::Box { a, b } => box_solid(v(a), v(b)),
            Shape::Cylinder { base, axis, radius, height } => cylinder(v(base), v(axis), *radius, *height),
            Shape::Sphere { center, radius } => sphere(v(center), *radius),
            Shape::Torus { center, major, minor } => torus(v(center), *major, *minor),
        }
    }

    fn random(r: &mut Rng) -> Shape {
        let g = 2.5;
        let mut p = || [r.grid(0.0, 30.0, g), r.grid(0.0, 30.0, g), r.grid(0.0, 30.0, g)];
        let at = p();
        match r.below(10) {
            0..=4 => {
                let size = [r.grid(5.0, 30.0, g), r.grid(5.0, 30.0, g), r.grid(5.0, 30.0, g)];
                Shape::Box { a: at, b: [at[0] + size[0], at[1] + size[1], at[2] + size[2]] }
            }
            5..=7 => {
                let axis = r.pick(&[[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]]).unwrap_or([0.0, 0.0, 1.0]);
                Shape::Cylinder { base: at, axis, radius: r.grid(2.5, 10.0, g), height: r.grid(5.0, 30.0, g) }
            }
            8 => Shape::Sphere { center: at, radius: r.grid(2.5, 12.5, g) },
            _ => {
                let minor = r.grid(2.5, 5.0, g);
                Shape::Torus { center: at, major: minor + r.grid(2.5, 10.0, g), minor }
            }
        }
    }
}

/// One boolean check: the shapes, what went wrong (none when the identity holds).
#[derive(Clone, Debug, Serialize)]
pub struct BoolCase {
    pub seed: u64,
    pub a: Shape,
    pub b: Shape,
    /// "ok", or the kind of failure: "error", "invalid", "identity".
    pub outcome: String,
    pub detail: String,
    pub boolean_fallbacks: std::collections::BTreeMap<crate::BooleanStrategy, usize>,
    pub boolean_reports_truncated: bool,
    /// Relative volume identity residuals, not a geometric distance certificate.
    pub normalized_volume_residuals: Option<[f64; 2]>,
}

fn vol(b: &Option<Body>) -> crate::Result<f64> {
    let Some(b) = b else { return Ok(0.0) };
    let volume = measure(b)?.volume;
    if !volume.is_finite() || volume <= 0.0 {
        return Err(crate::KernelError::Failed(format!("invalid solid volume: {volume}")));
    }
    Ok(volume)
}

/// Check the Boolean volume identities at a relative tolerance of 0.2%.
/// Normalize before arithmetic so an overflowing sum cannot pass as infinity <= infinity.
/// Arguments: A, B, union, intersection, cut. Empty Boolean results have zero volume.
pub fn check_volume_identity(volumes: [f64; 5]) -> std::result::Result<(), String> {
    if volumes.iter().any(|v| !v.is_finite() || *v < 0.0) {
        return Err(format!("non-finite or negative volume: {volumes:?}"));
    }
    let [va, vb, _, _, _] = volumes;
    let scale = va.max(vb);
    if scale == 0.0 {
        return Err("both input volumes are zero".into());
    }
    let [a, b, u, i, c] = volumes.map(|v| v / scale);
    let tol = 2e-3 * (a + b);
    let e1 = (u + i - a - b).abs();
    let e2 = (c - (a - i)).abs();
    if !(e1.is_finite() && e2.is_finite() && e1 <= tol && e2 <= tol) {
        return Err(format!("volumes {volumes:?}: normalized residuals {e1}, {e2}, tolerance {tol}"));
    }
    Ok(())
}

/// The two primitives [`boolean_case`] uses for a seed.
pub fn boolean_shapes(seed: u64) -> (Shape, Shape) {
    let mut r = Rng::new(seed);
    (Shape::random(&mut r), Shape::random(&mut r))
}

/// Union, intersection and cut of two random primitives: each result is a sound solid, and
/// V(A∪B) + V(A∩B) = V(A) + V(B) and V(A−B) = V(A) − V(A∩B), within 0.2 %.
pub fn boolean_case(seed: u64) -> BoolCase {
    let (a, b) = boolean_shapes(seed);
    let mut case = BoolCase {
        seed,
        a: a.clone(),
        b: b.clone(),
        outcome: "ok".into(),
        detail: String::new(),
        boolean_fallbacks: Default::default(),
        boolean_reports_truncated: false,
        normalized_volume_residuals: None,
    };
    let fail = |c: &mut BoolCase, kind: &str, d: String| {
        c.outcome = kind.into();
        c.detail = d;
    };
    let (Ok(ba), Ok(bb)) = (a.body(), b.body()) else {
        fail(&mut case, "error", "a primitive could not be built".into());
        return case;
    };
    let mut res = Vec::new();
    for op in [BoolOp::Union, BoolOp::Intersect, BoolOp::Cut] {
        let (result, diagnostics) = crate::capture_boolean_diagnostics(|| boolean(&ba, &bb, op));
        case.boolean_reports_truncated |= diagnostics.truncated;
        for event in diagnostics.events {
            *case.boolean_fallbacks.entry(event.strategy).or_default() += 1;
        }
        match result {
            Ok(x) => {
                if let Some(body) = &x {
                    let bad = body.validity();
                    if !bad.is_empty() {
                        fail(&mut case, "invalid", format!("{op:?}: {}", bad.join("; ")));
                        return case;
                    }
                }
                res.push(x);
            }
            Err(e) => {
                fail(&mut case, "error", format!("{op:?}: {e}"));
                return case;
            }
        }
    }
    let [u, i, c] = &res[..] else {
        fail(&mut case, "error", "missing Boolean result".into());
        return case;
    };
    let measured = (|| -> crate::Result<[f64; 5]> { Ok([vol(&Some(ba))?, vol(&Some(bb))?, vol(u)?, vol(i)?, vol(c)?]) })();
    match measured {
        Ok(volumes) => {
            let scale = volumes[0].max(volumes[1]);
            if scale.is_finite() && scale > 0.0 {
                let [a, b, u, i, c] = volumes.map(|v| v / scale);
                let residuals = [(u + i - a - b).abs(), (c - (a - i)).abs()];
                if residuals.iter().all(|v| v.is_finite()) {
                    case.normalized_volume_residuals = Some(residuals);
                }
            }
            if let Err(detail) = check_volume_identity(volumes) {
                fail(&mut case, "identity", detail);
            }
        }
        Err(e) => fail(&mut case, "error", format!("volume measurement: {e}")),
    }
    case
}
