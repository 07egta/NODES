//! Offline robotics additions that reuse the existing planar mechanism nodes.
//! Angles are degrees, time seconds, distances mm (caller converts model units).
//! No actuator control, dynamic model, arbitrary mesh or self-collision guarantee.
use crate::curve_geometry::{dot, norm, sub};
use crate::kernel_bridge::Stop;
use crate::mechanism_nodes;
use crate::model::{NodeKind as K, Value};

type R<T> = Result<T, String>;
const MAX_ANGLE: f64 = 3600.;
const MAX_COORD: f64 = 1e6;

#[derive(Clone, Copy, Debug)]
pub struct JointRange {
    pub min_deg: f64,
    pub max_deg: f64,
}

impl JointRange {
    fn valid(self) -> bool {
        (-MAX_ANGLE..=MAX_ANGLE).contains(&self.min_deg)
            && (-MAX_ANGLE..=MAX_ANGLE).contains(&self.max_deg)
            && self.min_deg <= self.max_deg
    }

    fn contains(self, angle: f64) -> bool {
        (self.min_deg..=self.max_deg).contains(&angle)
    }

    // Enumerate equivalent angle turns inside the explicit limit. Tie goes
    // to the smaller angle. Never wrap an authored trajectory implicitly.
    fn nearest_equivalent(self, angle: f64, seed: f64) -> Option<f64> {
        (-20..=20)
            .map(|k| angle + 360. * f64::from(k))
            .filter(|&v| self.contains(v))
            .min_by(|a, b| {
                (a - seed)
                    .abs()
                    .total_cmp(&(b - seed).abs())
                    .then_with(|| a.total_cmp(b))
            })
    }
}

#[derive(Clone, Copy, Debug)]
pub struct PlanarSolution {
    pub angles_deg: [f64; 2],
    pub residual_mm: f64,
}

#[derive(Clone, Copy, Debug)]
pub struct Arm {
    pub links_mm: [f64; 2],
    pub link_radii_mm: [f64; 2],
    /// Base yaw, shoulder pitch, elbow relative pitch.
    pub limits: [JointRange; 3],
}

#[derive(Clone, Copy, Debug)]
pub struct Waypoint {
    pub time_s: f64,
    pub angles_deg: [f64; 3],
}

#[derive(Clone, Copy, Debug)]
pub struct Sphere {
    pub center_mm: [f64; 3],
    pub radius_mm: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    Clear,
    Contact,
    Indeterminate,
}

#[derive(Clone, Copy, Debug)]
pub struct Witness {
    pub time_s: f64,
    pub link: usize,
    pub obstacle: usize,
    pub signed_distance_mm: f64,
}

#[derive(Clone, Copy, Debug)]
pub struct Clearance {
    pub verdict: Verdict,
    /// Conservative motion bound with a numerical margin, not an interval proof.
    pub lower_bound_mm: f64,
    /// Actual tested configuration with smallest capsule/sphere separation.
    pub minimum_sample: Witness,
}

fn check_stop(stop: Stop<'_>) -> R<()> {
    if stop() {
        Err("計算を停止しました。".into())
    } else {
        Ok(())
    }
}

fn valid_links(links: [f64; 2]) -> bool {
    links.into_iter().all(|l| (0.01..=1e5).contains(&l))
}

fn valid_coordinates(p: [f64; 3]) -> bool {
    p.into_iter().all(|x| x.abs() <= MAX_COORD)
}

fn planar(kind: K, numbers: &[f64], stop: Stop<'_>) -> R<Vec<Value>> {
    let args: Vec<_> = numbers.iter().copied().map(Value::Number).collect();
    let refs: Vec<_> = args.iter().collect();
    mechanism_nodes::run(kind, &refs, stop)
}

fn planar_fk(links: [f64; 2], angles: [f64; 2], stop: Stop<'_>) -> R<[[f64; 3]; 3]> {
    let values = planar(
        K::MechArm2r,
        &[links[0], links[1], angles[0], angles[1]],
        stop,
    )?;
    let [Value::Curve(curve)] = values.as_slice() else {
        return Err("既存2R順運動学の出力が不正です。".into());
    };
    curve
        .points
        .as_slice()
        .try_into()
        .map_err(|_| "既存2Rの点数が不正です。".into())
}

/// Select a nonsingular planar IK branch within explicit limits, nearest the
/// seed in unwrapped degree space. Reuse the registered analytic IK and FK.
/// No yaw solver or new NodeKind is introduced (PR #1173 owns those nodes).
pub fn limited_planar_ik(
    links: [f64; 2],
    target_mm: [f64; 2],
    limits: [JointRange; 2],
    seed_deg: [f64; 2],
    stop: Stop<'_>,
) -> R<PlanarSolution> {
    check_stop(stop)?;
    if !valid_links(links)
        || !limits.into_iter().all(JointRange::valid)
        || !target_mm.into_iter().all(|v| v.abs() <= 2e5)
        || !seed_deg.into_iter().all(|v| v.abs() <= MAX_ANGLE)
    {
        return Err("リンク・目標座標・関節制限・初期角が不正です。".into());
    }
    let mut best: Option<(f64, PlanarSolution)> = None;
    let mut singular = false;
    let mut reachable = false;
    for branch in [0., 1.] {
        check_stop(stop)?;
        let values = planar(
            K::MechArm2rInverse,
            &[links[0], links[1], target_mm[0], target_mm[1], branch],
            stop,
        );
        let Ok(values) = values else {
            check_stop(stop)?;
            continue;
        };
        let [Value::Number(a), Value::Number(b)] = values.as_slice() else {
            return Err("既存2R逆運動学の出力が不正です。".into());
        };
        reachable = true;
        if b.to_radians().sin().abs() <= 1e-8 {
            singular = true;
            continue;
        }
        let Some(a) = limits[0].nearest_equivalent(*a, seed_deg[0]) else {
            continue;
        };
        let Some(b) = limits[1].nearest_equivalent(*b, seed_deg[1]) else {
            continue;
        };
        let angles_deg = [a, b];
        let end = planar_fk(links, angles_deg, stop)?[2];
        let residual_mm = (end[0] - target_mm[0]).hypot(end[1] - target_mm[1]);
        if !residual_mm.is_finite() || residual_mm > 1e-9 * (links[0] + links[1]) {
            return Err("逆運動学の先端残差が許容範囲外です。".into());
        }
        let score = (a - seed_deg[0]).hypot(b - seed_deg[1]);
        if best.as_ref().is_none_or(|(old, _)| score < *old) {
            best = Some((
                score,
                PlanarSolution {
                    angles_deg,
                    residual_mm,
                },
            ));
        }
    }
    if let Some((_, solution)) = best {
        Ok(solution)
    } else if singular {
        Err("特異姿勢です。".into())
    } else if reachable {
        Err("関節制限内に逆運動学の解がありません。".into())
    } else {
        Err("到達不能、または姿勢を一意に定められません。".into())
    }
}

fn capsule_distance(center: [f64; 3], a: [f64; 3], b: [f64; 3]) -> R<f64> {
    let ab = sub(b, a);
    let ap = sub(center, a);
    let length_squared = dot(ab, ab);
    if length_squared <= 0. || !length_squared.is_finite() {
        return Err("リンクが退化しています。".into());
    }
    let t = (dot(ap, ab) / length_squared).clamp(0., 1.);
    Ok(norm(std::array::from_fn(|i| ap[i] - t * ab[i])))
}

impl Arm {
    fn valid(self) -> bool {
        valid_links(self.links_mm)
            && self
                .link_radii_mm
                .into_iter()
                .all(|r| (0. ..=1e5).contains(&r))
            && self.limits.into_iter().all(JointRange::valid)
    }

    fn accepts(self, q: [f64; 3]) -> bool {
        self.limits.into_iter().zip(q).all(|(r, a)| r.contains(a))
    }

    // Place the existing planar linkage in the yaw plane. No independent
    // 2R forward solver. This is only the collision skeleton, not an assembly.
    fn skeleton(self, q: [f64; 3], stop: Stop<'_>) -> R<[[f64; 3]; 3]> {
        let points = planar_fk(self.links_mm, [q[1], q[2]], stop)?;
        let (s, c) = q[0].to_radians().sin_cos();
        Ok(points.map(|p| [c * p[0], s * p[0], p[1]]))
    }
}

/// Sweep a piecewise-linear joint trajectory against static spheres.
/// Each link is a capsule, including both ends. Joint limits hold continuously
/// because each interval is convex and the interpolation is linear.
/// Clear only if every interval has positive lower separation. Indeterminate
/// is never promoted to Clear. No claim about other objects or dynamic motion.
pub fn check_trajectory(
    arm: Arm,
    waypoints: &[Waypoint],
    obstacles: &[Sphere],
    samples_per_segment: usize,
    stop: Stop<'_>,
) -> R<Clearance> {
    check_stop(stop)?;
    if !arm.valid()
        || !(2..=65).contains(&waypoints.len())
        || !(1..=64).contains(&obstacles.len())
        || !(2..=512).contains(&samples_per_segment)
        || (waypoints.len() - 1) * samples_per_segment > 4096
        || waypoints
            .iter()
            .any(|w| !(0. ..=1e6).contains(&w.time_s) || !arm.accepts(w.angles_deg))
        || waypoints.windows(2).any(|p| p[0].time_s >= p[1].time_s)
        || obstacles
            .iter()
            .any(|s| !valid_coordinates(s.center_mm) || !(0. ..=1e5).contains(&s.radius_mm))
    {
        return Err("軌道・時刻・関節制限・障害物または計算量が対応範囲外です。".into());
    }
    let mut minimum: Option<Witness> = None;
    let mut lower = f64::INFINITY;
    for pair in waypoints.windows(2) {
        let start = pair[0];
        let end = pair[1];
        let delta: [f64; 3] =
            std::array::from_fn(|i| (end.angles_deg[i] - start.angles_deg[i]).to_radians().abs());
        // For any point on either link, displacement along normalized
        // interpolation parameter is bounded by this sum of arc lengths.
        let [a, b] = arm.links_mm;
        let travel = (a + b) * (delta[0] + delta[1]) + b * delta[2];
        let mut local = f64::INFINITY;
        for k in 0..samples_per_segment {
            check_stop(stop)?;
            let t = k as f64 / (samples_per_segment - 1) as f64;
            let q = std::array::from_fn(|i| {
                let a = start.angles_deg[i];
                let b = end.angles_deg[i];
                if k + 1 == samples_per_segment {
                    b
                } else {
                    (a + t * (b - a)).clamp(a.min(b), a.max(b))
                }
            });
            let points = arm.skeleton(q, stop)?;
            for (index, obstacle) in obstacles.iter().enumerate() {
                for (link, endpoints) in points.windows(2).enumerate() {
                    let signed_distance_mm =
                        capsule_distance(obstacle.center_mm, endpoints[0], endpoints[1])?
                            - obstacle.radius_mm
                            - arm.link_radii_mm[link];
                    local = local.min(signed_distance_mm);
                    if minimum
                        .as_ref()
                        .is_none_or(|w| signed_distance_mm < w.signed_distance_mm)
                    {
                        minimum = Some(Witness {
                            time_s: (1. - t) * start.time_s + t * end.time_s,
                            link,
                            obstacle: index,
                            signed_distance_mm,
                        });
                    }
                }
            }
        }
        // Nearest sample is at most half a sample interval away.
        // A scale-aware margin also prevents an apparent zero from being clear.
        let margin = 1e-9 * (1. + MAX_COORD + a + b + travel);
        lower = lower.min(local - travel / (2. * (samples_per_segment - 1) as f64) - margin);
    }
    let minimum_sample = minimum.ok_or("衝突診断の標本がありません。")?;
    let verdict = if minimum_sample.signed_distance_mm <= 0. {
        Verdict::Contact
    } else if lower > 0. {
        Verdict::Clear
    } else {
        Verdict::Indeterminate
    };
    Ok(Clearance {
        verdict,
        lower_bound_mm: lower,
        minimum_sample,
    })
}
