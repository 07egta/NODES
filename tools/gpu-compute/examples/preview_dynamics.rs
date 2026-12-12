//! Standalone verification experiment for #167 and #168.
//! Uses the existing bounded GPU batch API; never modifies authoritative CAD.
use nodes_gpu_compute::{Backend, GpuEngine, MAX_COUNT, Operation, Packed, Tolerance, execute};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

#[allow(dead_code)]
#[path = "../../../src/xpbd.rs"]
mod xpbd;

type P = [f64; 3];
type Result<T> = std::result::Result<T, String>;
const MAX_POINTS: usize = 1_000_000;
const POSITION_TOL: f64 = 0.001;
const BATCH_TOL: Tolerance = Tolerance {
    absolute: 0.0001,
    relative: 0.000001,
};

#[derive(Default, Debug)]
struct Receipt {
    verified_batches: usize,
    fallback_batches: usize,
    // Successful readback only. Failed attempts may transfer additional bytes.
    completed_upload_bytes: u64,
    completed_download_bytes: u64,
    gpu_wall: Duration,
    cpu_oracle_wall: Duration,
    max_candidate_error: f64,
    frame_fallbacks: usize,
    hybrid_frames: usize,
    patch_sample_fallbacks: usize,
    restored_sample_fallbacks: usize,
    max_frame_position_error: f64,
    max_frame_velocity_error: f64,
}

fn cancelled(cancel: &AtomicBool) -> Result<()> {
    if cancel.load(Ordering::Relaxed) {
        Err("cancelled".into())
    } else {
        Ok(())
    }
}

fn finite(p: P) -> bool {
    p.iter().all(|x| x.is_finite())
}

fn sub(a: P, b: P) -> P {
    std::array::from_fn(|k| a[k] - b[k])
}

fn add(a: P, b: P) -> P {
    std::array::from_fn(|k| a[k] + b[k])
}

fn norm(p: P) -> f64 {
    p[0].hypot(p[1]).hypot(p[2])
}

fn pack(points: &[P]) -> Option<Vec<Packed>> {
    points
        .iter()
        .map(|p| {
            let q = [p[0] as f32, p[1] as f32, p[2] as f32, 0.0];
            q.iter().all(|x| x.is_finite()).then_some(q)
        })
        .collect()
}

struct Runner<'a> {
    gpu: Option<&'a mut GpuEngine>,
    cancel: &'a AtomicBool,
    receipt: Receipt,
    // Exercise candidate formulas in CPU-only unit tests; not GPU evidence.
    emulate_hybrid: bool,
}

impl Runner<'_> {
    // CPU reference is in original f64 coordinates (or explicitly local f64).
    // The common API additionally verifies against the packed f32 input.
    fn batch(
        &mut self,
        op: Operation,
        a: &[P],
        b: &[P],
        reference: Vec<P>,
        tolerance: f64,
    ) -> Result<Vec<P>> {
        cancelled(self.cancel)?;
        if reference.iter().any(|p| !finite(*p)) {
            return Err("non-finite reference".into());
        }
        if self.gpu.is_none() || a.is_empty() {
            return Ok(reference);
        }
        let (Some(a), Some(b)) = (pack(a), pack(b)) else {
            self.receipt.fallback_batches += 1;
            return Ok(reference);
        };
        let count = a.len() as u64;
        let report = execute(
            op,
            &a,
            &b,
            BATCH_TOL,
            self.gpu.as_deref_mut(),
            self.cancel,
        );
        cancelled(self.cancel)?;
        let Ok(report) = report else {
            self.receipt.fallback_batches += 1;
            return Ok(reference);
        };
        self.receipt.gpu_wall += report.gpu_wall.unwrap_or_default();
        if report.backend != Backend::GpuVerified || report.values.len() != reference.len() {
            self.receipt.fallback_batches += 1;
            return Ok(reference);
        }
        self.receipt.completed_upload_bytes += 32 * count + 64;
        self.receipt.completed_download_bytes += 16 * count;
        let candidate: Vec<P> = report
            .values
            .iter()
            .map(|p| [p[0], p[1], p[2]])
            .collect();
        let error = candidate
            .iter()
            .zip(&reference)
            .map(|(&a, &b)| norm(sub(a, b)))
            .fold(0.0_f64, f64::max);
        self.receipt.max_candidate_error = self.receipt.max_candidate_error.max(error);
        if error > tolerance || candidate.iter().any(|p| !finite(*p)) {
            self.receipt.fallback_batches += 1;
            return Ok(reference);
        }
        self.receipt.verified_batches += 1;
        Ok(candidate)
    }
}

fn affine(p: P, rows: [[f64; 4]; 3]) -> P {
    rows.map(|r| r[0] * p[0] + r[1] * p[1] + r[2] * p[2] + r[3])
}

// Chunk-local origin preserves translated point clouds. Output order is unchanged.
// CPU fallback uses the same local f64 oracle; no authoritative model is touched.
fn transform(points: &[P], rows: [[f64; 4]; 3], run: &mut Runner<'_>) -> Result<Vec<P>> {
    if points.len() > MAX_POINTS || rows.iter().flatten().any(|x| !x.is_finite()) {
        return Err("invalid transform or point limit".into());
    }
    let mut out = Vec::with_capacity(points.len());
    for chunk in points.chunks(MAX_COUNT) {
        cancelled(run.cancel)?;
        if chunk.iter().any(|p| !finite(*p)) {
            return Err("non-finite point".into());
        }
        let start = Instant::now();
        let origin = chunk[0];
        let target_origin = affine(origin, rows);
        let linear = rows.map(|r| [r[0], r[1], r[2], 0.0]);
        let local: Vec<P> = chunk.iter().map(|&p| sub(p, origin)).collect();
        let reference: Vec<P> = local.iter().map(|&p| affine(p, linear)).collect();
        run.receipt.cpu_oracle_wall += start.elapsed();
        let zeros = vec![[0.0; 3]; local.len()];
        let exact = reference.clone();
        let values = run.batch(
            Operation::Affine(linear.map(|r| r.map(|x| x as f32))),
            &local,
            &zeros,
            reference,
            POSITION_TOL,
        )?;
        for (p, reference) in values.into_iter().zip(exact) {
            let p = add(p, target_origin);
            let reference = add(reference, target_origin);
            if !finite(reference) {
                return Err("non-finite transformed point".into());
            }
            if finite(p) && norm(sub(p, reference)) <= POSITION_TOL {
                out.push(p);
            } else {
                run.receipt.restored_sample_fallbacks += 1;
                out.push(reference);
            }
        }
    }
    cancelled(run.cancel)?;
    Ok(out)
}

fn normals(triangles: &[[P; 3]], run: &mut Runner<'_>) -> Result<Vec<P>> {
    if triangles.len() > MAX_POINTS {
        return Err("triangle limit".into());
    }
    let mut out = Vec::with_capacity(triangles.len());
    for chunk in triangles.chunks(MAX_COUNT) {
        cancelled(run.cancel)?;
        let start = Instant::now();
        let mut a = Vec::with_capacity(chunk.len());
        let mut b = Vec::with_capacity(chunk.len());
        let mut reference = Vec::with_capacity(chunk.len());
        for t in chunk {
            if t.iter().any(|&p| !finite(p)) {
                return Err("non-finite vertex".into());
            }
            let u = sub(t[1], t[0]);
            let v = sub(t[2], t[0]);
            // Normalize edges in f64 before packing to avoid overflow/underflow.
            let lu = norm(u);
            let lv = norm(v);
            if !lu.is_finite() || !lv.is_finite() {
                return Err("edge overflow".into());
            }
            let u = if lu > 0.0 { u.map(|x| x / lu) } else { [0.0; 3] };
            let v = if lv > 0.0 { v.map(|x| x / lv) } else { [0.0; 3] };
            let cross = [
                u[1] * v[2] - u[2] * v[1],
                u[2] * v[0] - u[0] * v[2],
                u[0] * v[1] - u[1] * v[0],
            ];
            let l = norm(cross);
            reference.push(if l > 0.0 { cross.map(|x| x / l) } else { [0.0; 3] });
            a.push(u);
            b.push(v);
        }
        run.receipt.cpu_oracle_wall += start.elapsed();
        out.extend(run.batch(Operation::NormalFromEdges, &a, &b, reference, 0.0001)?);
    }
    cancelled(run.cancel)?;
    Ok(out)
}

// A bounded distance batch for already-enumerated neighbor candidates and
// disjoint XPBD edges. Pair discovery and membership decisions remain CPU.
fn distances(delta: &[P], run: &mut Runner<'_>) -> Result<Vec<f64>> {
    if delta.len() > MAX_POINTS {
        return Err("pair limit".into());
    }
    let mut out = Vec::with_capacity(delta.len());
    for chunk in delta.chunks(MAX_COUNT) {
        cancelled(run.cancel)?;
        let start = Instant::now();
        let reference = chunk.iter().map(|&p| [norm(p), 0.0, 0.0]).collect();
        run.receipt.cpu_oracle_wall += start.elapsed();
        let zero = vec![[0.0; 3]; chunk.len()];
        out.extend(
            run.batch(Operation::Distance, chunk, &zero, reference, 0.00001)?
                .into_iter()
                .map(|p| p[0]),
        );
    }
    cancelled(run.cancel)?;
    Ok(out)
}

// Degree (1,1) rational tensor-product patch, clamped knots [0,0,1,1].
// Four positive weights, no trim. Expand homogeneous bilinear coefficients
// so the existing affine kernel evaluates numerator and denominator separately.
fn patch(
    controls: [P; 4],
    weights: [f64; 4],
    uv: &[[f64; 2]],
    run: &mut Runner<'_>,
) -> Result<Vec<P>> {
    if uv.len() > MAX_POINTS
        || controls.iter().any(|&p| !finite(p))
        || weights.iter().any(|w| !w.is_finite() || *w <= 0.0)
    {
        return Err("invalid patch".into());
    }
    let origin = controls[0];
    let scale = weights.into_iter().fold(0.0_f64, f64::max);
    let w = weights.map(|x| x / scale);
    // Extremely ill-conditioned weights are not admitted to this preview lab.
    if w.iter().any(|x| *x < 0.0001) {
        return Err("weight ratio outside preview contract".into());
    }
    let h = std::array::from_fn::<_, 4, _>(|i| {
        let q = sub(controls[i], origin).map(|x| x * w[i]);
        [q[0], q[1], q[2], w[i]]
    });
    let coefficients = |axis: usize| {
        [
            h[1][axis] - h[0][axis],
            h[2][axis] - h[0][axis],
            h[3][axis] - h[2][axis] - h[1][axis] + h[0][axis],
            h[0][axis],
        ]
    };
    let numerator = [coefficients(0), coefficients(1), coefficients(2)];
    let denominator = [coefficients(3), [0.0; 4], [0.0; 4]];
    let mut out = Vec::with_capacity(uv.len());
    for chunk in uv.chunks(MAX_COUNT) {
        cancelled(run.cancel)?;
        let start = Instant::now();
        let mut inputs = Vec::with_capacity(chunk.len());
        let mut nr = Vec::with_capacity(chunk.len());
        let mut dr = Vec::with_capacity(chunk.len());
        let mut exact = Vec::with_capacity(chunk.len());
        for &[u, v] in chunk {
            if !(0.0..=1.0).contains(&u) || !(0.0..=1.0).contains(&v) {
                return Err("invalid patch parameter".into());
            }
            let basis = [(1.0-u)*(1.0-v), u*(1.0-v), (1.0-u)*v, u*v];
            let q: [f64; 4] = std::array::from_fn(|k| {
                (0..4).map(|i| basis[i] * h[i][k]).sum()
            });
            let local = [q[0]/q[3], q[1]/q[3], q[2]/q[3]];
            if !finite(local) {
                return Err("non-finite patch".into());
            }
            inputs.push([u, v, u*v]);
            nr.push([q[0], q[1], q[2]]);
            dr.push([q[3], 0.0, 0.0]);
            exact.push(local);
        }
        run.receipt.cpu_oracle_wall += start.elapsed();
        let zeros = vec![[0.0; 3]; chunk.len()];
        let n = run.batch(Operation::Affine(numerator.map(|r| r.map(|x| x as f32))), &inputs, &zeros, nr, 0.00001)?;
        let d = run.batch(Operation::Affine(denominator.map(|r| r.map(|x| x as f32))), &inputs, &zeros, dr, 0.0000001)?;
        for ((n, d), reference) in n.into_iter().zip(d).zip(exact) {
            let p = n.map(|x| x/d[0]);
            let world = add(p, origin);
            let exact_world = add(reference, origin);
            if !finite(exact_world) {
                return Err("patch origin overflow".into());
            }
            if d[0] > 0.0 && finite(world) && norm(sub(p, reference)) <= POSITION_TOL
                && norm(sub(world, exact_world)) <= POSITION_TOL
            {
                out.push(world);
            } else {
                run.receipt.patch_sample_fallbacks += 1;
                out.push(exact_world);
            }
        }
    }
    cancelled(run.cancel)?;
    Ok(out)
}

fn step(
    state: &mut xpbd::State,
    weights: &[f64],
    edges: &[xpbd::Distance],
    cfg: xpbd::Settings,
    run: &mut Runner<'_>,
) -> Result<()> {
    cancelled(run.cancel)?;
    // Existing authoritative f64 solver is always the reference and fallback.
    let start = Instant::now();
    let mut reference = state.clone();
    xpbd::step(&mut reference, weights, edges, cfg, &|| run.cancel.load(Ordering::Relaxed))?;
    run.receipt.cpu_oracle_wall += start.elapsed();

    // One iteration, disjoint distance constraints, no contact: no conflicting
    // writes. General cloth, self-collision, floor/friction stay on the CPU.
    let mut used = vec![false; weights.len()];
    let disjoint = edges.iter().all(|edge| {
        if used[edge.a] || used[edge.b] {
            false
        } else {
            used[edge.a] = true;
            used[edge.b] = true;
            true
        }
    });
    let try_hybrid = run.gpu.is_some() || run.emulate_hybrid;
    if !try_hybrid || cfg.floor.is_some() || cfg.iterations != 1 || !disjoint {
        if try_hybrid {
            run.receipt.frame_fallbacks += 1;
        }
        cancelled(run.cancel)?;
        *state = reference;
        return Ok(());
    }
    let velocity_rows = std::array::from_fn(|axis| {
        std::array::from_fn(|col| {
            if col == 3 {
                cfg.dt * cfg.gravity[axis]
            } else if col == axis {
                1.0 - cfg.damping
            } else {
                0.0
            }
        })
    });
    let mut predicted = state.clone();
    predicted.velocities = transform(&state.velocities, velocity_rows, run)?;
    for (i, &w) in weights.iter().enumerate() {
        if w == 0.0 {
            predicted.velocities[i] = [0.0; 3];
        } else {
            predicted.positions[i] = add(state.positions[i], predicted.velocities[i].map(|v| cfg.dt*v));
        }
    }
    let delta: Vec<P> = edges.iter().map(|e| sub(predicted.positions[e.a], predicted.positions[e.b])).collect();
    let lengths = distances(&delta, run)?;
    let mut valid = true;
    for ((edge, d), length) in edges.iter().zip(delta).zip(lengths) {
        let wa = weights[edge.a];
        let wb = weights[edge.b];
        if wa + wb == 0.0 {
            continue;
        }
        if length <= 1e-12 {
            valid = false;
            break;
        }
        let alpha = edge.compliance / (cfg.dt * cfg.dt);
        let lambda = -(length - edge.rest) / (wa + wb + alpha);
        predicted.positions[edge.a] = add(predicted.positions[edge.a], d.map(|v| v/length*wa*lambda));
        predicted.positions[edge.b] = sub(predicted.positions[edge.b], d.map(|v| v/length*wb*lambda));
    }
    for (i, &w) in weights.iter().enumerate() {
        if w > 0.0 {
            predicted.velocities[i] = sub(predicted.positions[i], state.positions[i]).map(|v| v/cfg.dt);
        }
    }
    predicted.frame = reference.frame;
    let pe = predicted.positions.iter().zip(&reference.positions)
        .map(|(&a,&b)| norm(sub(a,b))).fold(0.0_f64,f64::max);
    let ve = predicted.velocities.iter().zip(&reference.velocities)
        .map(|(&a,&b)| norm(sub(a,b))).fold(0.0_f64,f64::max);
    run.receipt.max_frame_position_error = run.receipt.max_frame_position_error.max(pe);
    run.receipt.max_frame_velocity_error = run.receipt.max_frame_velocity_error.max(ve);
    valid &= predicted.positions.iter().chain(&predicted.velocities).all(|&p| finite(p))
        && pe <= 0.00001 && ve <= 0.0001;
    cancelled(run.cancel)?;
    if valid {
        run.receipt.hybrid_frames += 1;
        *state = predicted;
    } else {
        run.receipt.frame_fallbacks += 1;
        *state = reference;
    }
    Ok(())
}

// Deterministic, open-boundary flock candidate enumeration. Radius controls cell
// width. A two-cell halo conservatively covers f64 cell rounding near
// boundaries (scaled coordinates are bounded). Axis filtering precedes GPU
// distance evaluation. Cap broad-phase visits and admitted pairs separately.
fn neighbor_pairs(points: &[P], radius: f64, cancel: &AtomicBool) -> Result<Vec<(usize, usize)>> {
    cancelled(cancel)?;
    if points.len() > 60_000 || !(0.000001..=1e6).contains(&radius)
        || points.iter().any(|&p| !finite(p))
    {
        return Err("invalid flock input".into());
    }
    let Some(&origin) = points.first() else {
        return Ok(Vec::new());
    };
    let mut cells = BTreeMap::<[i64; 3], Vec<usize>>::new();
    let mut keys = Vec::with_capacity(points.len());
    for (i, &p) in points.iter().enumerate() {
        if i % 256 == 0 {
            cancelled(cancel)?;
        }
        let scaled = sub(p, origin).map(|x| (x / radius).floor());
        if scaled.iter().any(|x| !x.is_finite() || x.abs() > 1e9) {
            return Err("flock spatial coordinate limit".into());
        }
        let key = scaled.map(|x| x as i64);
        cells.entry(key).or_default().push(i);
        keys.push(key);
    }
    let mut pairs = Vec::new();
    let mut visits = 0_usize;
    for (i, key) in keys.iter().enumerate() {
        if i % 256 == 0 {
            cancelled(cancel)?;
        }
        for x in -2..=2 {
            for y in -2..=2 {
                for z in -2..=2 {
                    if let Some(ids) = cells.get(&[key[0]+x,key[1]+y,key[2]+z]) {
                        for &j in ids {
                            if j <= i {
                                continue;
                            }
                            visits += 1;
                            if visits > 10_000_000 {
                                return Err("flock broad-phase visit budget exceeded".into());
                            }
                            if visits % 256 == 0 {
                                cancelled(cancel)?;
                            }
                            if sub(points[i],points[j]).iter().any(|v| v.abs() > radius) {
                                continue;
                            }
                            if pairs.len() == MAX_POINTS {
                                return Err("flock candidate budget exceeded".into());
                            }
                            pairs.push((i,j));
                        }
                    }
                }
            }
        }
    }
    cancelled(cancel)?;
    Ok(pairs)
}

// Cohesion, alignment and regularized separation. Exact f64 membership is
// independent of GPU rounding at the neighborhood boundary. The GPU distances
// participate in the candidate separation force, not in authoritative topology.
fn flock_acceleration(
    state: &xpbd::State,
    pairs: &[(usize, usize)],
    exact: &[f64],
    approximate: &[f64],
    radius: f64,
    cancel: &AtomicBool,
) -> Result<Vec<P>> {
    let mut acc = vec![[0.;3];state.positions.len()];
    let mut counts = vec![0_u32;state.positions.len()];
    for (k, (&(i,j), (&exact, &distance))) in pairs.iter().zip(exact.iter().zip(approximate)).enumerate() {
        if k % 256 == 0 {
            cancelled(cancel)?;
        }
        if exact > radius {
            continue;
        }
        let d = sub(state.positions[j],state.positions[i]);
        let dv = sub(state.velocities[j],state.velocities[i]);
        let ratio = (distance / radius).max(0.001);
        let force = std::array::from_fn(|axis| {
            0.2*d[axis] + 0.3*dv[axis] - 0.1*d[axis]/(ratio*ratio)
        });
        acc[i] = add(acc[i],force);
        acc[j] = sub(acc[j],force);
        counts[i] += 1;
        counts[j] += 1;
    }
    for (a, count) in acc.iter_mut().zip(counts) {
        if count != 0 {
            *a = a.map(|v| v/f64::from(count));
        }
        if !finite(*a) {
            return Err("flock force overflow".into());
        }
    }
    Ok(acc)
}

fn flock_step(state: &mut xpbd::State, radius: f64, dt: f64, run: &mut Runner<'_>) -> Result<()> {
    cancelled(run.cancel)?;
    if state.velocities.len() != state.positions.len()
        || state.velocities.iter().any(|&v| !finite(v))
        || !(0.00001..=0.1).contains(&dt)
    {
        return Err("invalid flock state or timestep".into());
    }
    let frame = state.frame.checked_add(1).ok_or("flock frame overflow")?;
    let start = Instant::now();
    let pairs = neighbor_pairs(&state.positions,radius,run.cancel)?;
    let delta: Vec<P> = pairs.iter().map(|&(i,j)| sub(state.positions[j],state.positions[i])).collect();
    let exact: Vec<f64> = delta.iter().map(|&d| norm(d)).collect();
    let acc = flock_acceleration(state,&pairs,&exact,&exact,radius,run.cancel)?;
    let velocity = |a: &[P]| -> Vec<P> {
        state.velocities.iter().zip(a).map(|(&v,&a)| add(v,a.map(|x| x*dt))).collect()
    };
    let position = |v: &[P]| -> Vec<P> {
        state.positions.iter().zip(v).map(|(&p,&v)| add(p,v.map(|x| x*dt))).collect()
    };
    let reference_vel = velocity(&acc);
    let reference_pos = position(&reference_vel);
    run.receipt.cpu_oracle_wall += start.elapsed();
    if reference_vel.iter().chain(&reference_pos).any(|&p| !finite(p)) {
        return Err("flock reference overflow".into());
    }
    if run.gpu.is_none() && !run.emulate_hybrid {
        cancelled(run.cancel)?;
        *state = xpbd::State { positions:reference_pos, velocities:reference_vel, frame };
        return Ok(());
    }
    let approximate = distances(&delta,run)?;
    let acc = flock_acceleration(state,&pairs,&exact,&approximate,radius,run.cancel)?;
    let dv: Vec<P> = acc.iter().map(|a| a.map(|x| x*dt)).collect();
    let reference = velocity(&acc);
    // 60k particles are below the common MAX_COUNT. No shared GPU writes.
    let candidate_vel = run.batch(Operation::Add,&state.velocities,&dv,reference,0.00001)?;
    let candidate_pos = position(&candidate_vel);
    let pe = candidate_pos.iter().zip(&reference_pos).map(|(&a,&b)|norm(sub(a,b))).fold(0.0_f64,f64::max);
    let ve = candidate_vel.iter().zip(&reference_vel).map(|(&a,&b)|norm(sub(a,b))).fold(0.0_f64,f64::max);
    run.receipt.max_frame_position_error = run.receipt.max_frame_position_error.max(pe);
    run.receipt.max_frame_velocity_error = run.receipt.max_frame_velocity_error.max(ve);
    let accepted = candidate_pos.iter().chain(&candidate_vel).all(|&p|finite(p))
        && pe <= 0.00001 && ve <= 0.0001;
    cancelled(run.cancel)?;
    if accepted {
        run.receipt.hybrid_frames += 1;
        *state = xpbd::State { positions:candidate_pos, velocities:candidate_vel, frame };
    } else {
        run.receipt.frame_fallbacks += 1;
        *state = xpbd::State { positions:reference_pos, velocities:reference_vel, frame };
    }
    Ok(())
}

fn config() -> xpbd::Settings {
    xpbd::Settings { dt: 0.01, iterations: 1, gravity: [0.0, 0.0, -9.81], damping: 0.0, floor: None, friction: 0.0 }
}

fn bench(gpu: Option<&mut GpuEngine>) -> Result<()> {
    let cancel = AtomicBool::new(false);
    let require_gpu = gpu.is_some();
    let mut run = Runner { gpu, cancel: &cancel, receipt: Receipt::default(), emulate_hybrid: false };
    let mut invalid_receipts = 0;
    fn failed(r: &Receipt, require_gpu: bool) -> usize {
        if require_gpu && (r.verified_batches == 0 || r.fallback_batches != 0
            || r.frame_fallbacks != 0 || r.patch_sample_fallbacks != 0
            || r.restored_sample_fallbacks != 0) { 1 } else { 0 }
    }
    for count in [100_000, MAX_POINTS] {
        let points: Vec<P> = (0..count).map(|i| [1e8 + (i%1000) as f64*0.125, -1e8 + (i/1000) as f64*0.125, 2e8]).collect();
        let triangles: Vec<[P;3]> = points.iter().map(|&p| [p, add(p,[1.0,0.0,0.0]), add(p,[0.0,1.0,0.0])]).collect();
        let uv: Vec<[f64;2]> = (0..count).map(|i| [(i%1000) as f64/999.0, (i/1000) as f64/999.0]).collect();
        for repeat in 0..6 {
            run.receipt = Receipt::default();
            let start = Instant::now();
            let result = transform(&points, [[0.,-1.,0.,3.],[1.,0.,0.,-2.],[0.,0.,1.,4.]], &mut run)?;
            assert_eq!(result.len(), count);
            assert!(norm(sub(result[0], [1e8+3.0,1e8-2.0,2e8+4.0])) <= POSITION_TOL);
            println!("transform n={count} repeat={repeat} wall_ms={:.3} {:?}", start.elapsed().as_secs_f64()*1000., run.receipt);
            invalid_receipts += failed(&run.receipt, require_gpu);
            run.receipt = Receipt::default();
            let start = Instant::now();
            let result = normals(&triangles, &mut run)?;
            assert!(result.iter().all(|&p| norm(sub(p,[0.,0.,1.])) <= 0.0001));
            println!("normals n={count} repeat={repeat} wall_ms={:.3} {:?}", start.elapsed().as_secs_f64()*1000., run.receipt);
            invalid_receipts += failed(&run.receipt, require_gpu);
            run.receipt = Receipt::default();
            let start = Instant::now();
            let result = patch([[1e8,0.,0.],[1e8+1.,0.,0.],[1e8,1.,0.],[1e8+1.,1.,1.]], [1.,2.,1.,2.], &uv, &mut run)?;
            assert_eq!(result.len(), count);
            println!("patch n={count} repeat={repeat} wall_ms={:.3} {:?}", start.elapsed().as_secs_f64()*1000., run.receipt);
            invalid_receipts += failed(&run.receipt, require_gpu);
        }
    }
    for count in [1000, 10_000, 60_000] {
        let positions = (0..count).map(|i| [i as f64*2.,0.,0.]).collect();
        let state = xpbd::State { positions, velocities: vec![[0.;3];count], frame: 0 };
        let weights = vec![1.;count];
        let edges: Vec<_> = (0..count).step_by(2).map(|i| xpbd::Distance { a:i,b:i+1,rest:1.,compliance:0. }).collect();
        for repeat in 0..6 {
            let mut state = state.clone();
            run.receipt = Receipt::default();
            let start = Instant::now();
            step(&mut state, &weights, &edges, config(), &mut run)?;
            let residual = edges.iter().map(|e| (norm(sub(state.positions[e.a],state.positions[e.b]))-e.rest).abs()).fold(0.0_f64,f64::max);
            assert!(residual <= 0.0001);
            println!("xpbd n={count} repeat={repeat} residual={residual} wall_ms={:.3} {:?}", start.elapsed().as_secs_f64()*1000., run.receipt);
            invalid_receipts += failed(&run.receipt, require_gpu);
        }
    }
    for count in [1000, 10_000, 30_000] {
        let positions = (0..count).map(|i| [
            (i%32) as f64*2., ((i/32)%32) as f64*2., (i/1024) as f64*2.
        ]).collect();
        let velocities = (0..count).map(|i| [(i%13) as f64*0.01,0.,0.]).collect();
        let initial = xpbd::State { positions, velocities, frame: 0 };
        for repeat in 0..6 {
            let mut state = initial.clone();
            run.receipt = Receipt::default();
            let start = Instant::now();
            flock_step(&mut state,2.1,0.01,&mut run)?;
            assert_eq!(state.frame,1);
            let energy: f64 = state.velocities.iter().map(|&p|0.5*norm(p).powi(2)).sum();
            assert!(energy.is_finite());
            println!("flock n={count} repeat={repeat} kinetic_energy_unit_mass={energy} wall_ms={:.3} {:?}", start.elapsed().as_secs_f64()*1000., run.receipt);
            invalid_receipts += failed(&run.receipt, require_gpu);
        }
    }
    if invalid_receipts != 0 {
        return Err(format!("{invalid_receipts} workloads were not fully GPU-verified; not hardware acceptance evidence"));
    }
    Ok(())
}

fn main() -> Result<()> {
    let mode = std::env::args().nth(1);
    let backends = match mode.as_deref() {
        Some("--cpu") => None,
        Some("--dx12") => Some(wgpu::Backends::DX12),
        Some("--vulkan") => Some(wgpu::Backends::VULKAN),
        _ => return Err("usage: preview_dynamics --cpu|--dx12|--vulkan".into()),
    };
    let mut gpu = match backends {
        Some(backends) => {
            let start = Instant::now();
            let gpu = GpuEngine::new(backends, MAX_COUNT, 32 * 1024 * 1024)
                .map_err(|e| format!("GPU unavailable (not evidence): {e:?}"))?;
            println!("adapter={:?} init_ms={:.3} logical_buffers_bytes={}", gpu.adapter_info(), start.elapsed().as_secs_f64()*1000., gpu.logical_buffer_bytes());
            Some(gpu)
        }
        None => {
            println!("CPU-only; no GPU timings or transfer evidence");
            None
        }
    };
    bench(gpu.as_mut())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cpu_geometry_and_rational_patch() {
        let cancel = AtomicBool::new(false);
        let mut run = Runner { gpu: None, cancel: &cancel, receipt: Receipt::default(), emulate_hybrid: false };
        let p = [1e8, -1e8, 2e8];
        assert_eq!(transform(&[p, add(p,[1.,2.,3.])], [[0.,-1.,0.,3.],[1.,0.,0.,-2.],[0.,0.,1.,4.]], &mut run).unwrap(), vec![[1e8+3.,1e8-2.,2e8+4.],[1e8+1.,1e8-1.,2e8+7.]]);
        assert_eq!(normals(&[[p,add(p,[1.,0.,0.]),add(p,[0.,1.,0.])],[p,p,p]], &mut run).unwrap(), vec![[0.,0.,1.],[0.;3]]);
        let controls = [[0.,0.,0.],[1.,0.,0.],[0.,1.,0.],[1.,1.,1.]];
        let values = patch(controls,[1.,2.,1.,2.],&[[0.,0.],[1.,1.],[0.5,0.5]], &mut run).unwrap();
        assert_eq!(values[0],controls[0]);
        assert_eq!(values[1],controls[3]);
        assert!(norm(sub(values[2],[2./3.,0.5,1./3.])) < 1e-12);
        assert_eq!(distances(&[[3.,4.,0.]],&mut run).unwrap(),vec![5.]);
        assert_eq!(run.receipt.completed_upload_bytes,0);
        assert_eq!(run.receipt.verified_batches,0);
    }

    #[test]
    fn chunk_boundary_and_atomic_cancel() {
        let cancel = AtomicBool::new(false);
        let mut run = Runner { gpu: None, cancel: &cancel, receipt: Receipt::default(), emulate_hybrid: false };
        let points = vec![[1e8,2.,3.];MAX_COUNT+1];
        let rows = [[1.,0.,0.,1.],[0.,1.,0.,0.],[0.,0.,1.,0.]];
        assert_eq!(transform(&points,rows,&mut run).unwrap(),vec![[1e8+1.,2.,3.];points.len()]);
        assert!(transform(&[[f64::NAN,0.,0.]],rows,&mut run).is_err());
        assert!(patch([[0.;3];4],[1.;4],&[[1.1,0.]],&mut run).is_err());
        let mut state = xpbd::State { positions:vec![[0.;3]], velocities:vec![[0.;3]],frame:0 };
        let before = state.clone();
        cancel.store(true,Ordering::Relaxed);
        assert!(step(&mut state,&[1.],&[],config(),&mut run).is_err());
        assert_eq!(state,before);
    }

    #[test]
    fn flock_broad_phase_matches_all_pairs_and_replays() {
        let cancel = AtomicBool::new(false);
        let points = [[1e8,0.,0.],[1e8+1.,0.,0.],[1e8+2.,0.,0.],[1e8+4.,0.,0.]];
        let mut found: Vec<_> = neighbor_pairs(&points,1.,&cancel).unwrap().into_iter()
            .filter(|&(i,j)|norm(sub(points[i],points[j])) <= 1.).collect();
        found.sort_unstable();
        assert_eq!(found,vec![(0,1),(1,2)]);
        let initial = xpbd::State { positions:points.to_vec(), velocities:vec![[0.;3];4], frame:0 };
        let mut a = initial.clone();
        let mut b = initial.clone();
        let mut run = Runner { gpu:None,cancel:&cancel,receipt:Receipt::default(),emulate_hybrid:true };
        for _ in 0..10 {
            flock_step(&mut a,1.,0.01,&mut run).unwrap();
            flock_step(&mut b,1.,0.01,&mut run).unwrap();
        }
        assert_eq!(a,b);
        assert_eq!(a.positions[3],initial.positions[3]);
        assert_eq!(run.receipt.hybrid_frames,20);
        assert_eq!(run.receipt.verified_batches,0);
        assert!(neighbor_pairs(&vec![[0.;3];1500],1.,&cancel).is_err());
        cancel.store(true,Ordering::Relaxed);
        let before = a.clone();
        assert!(flock_step(&mut a,1.,0.01,&mut run).is_err());
        assert_eq!(a,before);
    }

    #[test]
    fn independent_distance_candidate_matches_authoritative_solver() {
        let cancel = AtomicBool::new(false);
        let mut run = Runner {
            gpu: None,
            cancel: &cancel,
            receipt: Receipt::default(),
            emulate_hybrid: true,
        };
        let initial = xpbd::State {
            positions: vec![[0., 0., 0.], [2., 0., 0.], [4., 1., 0.], [6., 0., 0.]],
            velocities: vec![[0.; 3], [0.2, 0.0, 0.0], [0.0, 0.3, 0.0], [0.0; 3]],
            frame: 0,
        };
        let weights = [0., 1., 2., 1.];
        let disjoint = [
            xpbd::Distance { a: 0, b: 1, rest: 1., compliance: 0. },
            xpbd::Distance { a: 2, b: 3, rest: 1.5, compliance: 0.0001 },
        ];
        let mut cfg = config();
        cfg.damping = 0.05;
        let mut expected = initial.clone();
        let mut actual = initial.clone();
        xpbd::step(&mut expected, &weights, &disjoint, cfg, &|| false).unwrap();
        step(&mut actual, &weights, &disjoint, cfg, &mut run).unwrap();
        assert_eq!(actual.frame, expected.frame);
        assert_eq!(actual.positions[0], initial.positions[0]);
        assert_eq!(run.receipt.hybrid_frames, 1);
        assert_eq!(run.receipt.frame_fallbacks, 0);
        assert_eq!(run.receipt.verified_batches, 0);
        for (a, b) in actual.positions.iter().zip(&expected.positions) {
            assert!(norm(sub(*a, *b)) < 1e-9);
        }
        let shared = [disjoint[0], xpbd::Distance { a: 1, b: 2, rest: 1., compliance: 0. }];
        let mut expected = initial.clone();
        let mut actual = initial;
        xpbd::step(&mut expected, &weights, &shared, cfg, &|| false).unwrap();
        step(&mut actual, &weights, &shared, cfg, &mut run).unwrap();
        assert_eq!(actual, expected);
        assert_eq!(run.receipt.frame_fallbacks, 1);
    }

    #[test]
    fn free_fall_and_pinned_spring_cpu_reference() {
        let cancel = AtomicBool::new(false);
        let mut run = Runner { gpu: None, cancel: &cancel, receipt: Receipt::default(), emulate_hybrid: false };
        let mut state = xpbd::State { positions:vec![[0.;3]],velocities:vec![[0.;3]],frame:0 };
        for _ in 0..1000 {
            step(&mut state,&[1.],&[],config(),&mut run).unwrap();
        }
        // Semi-implicit Euler, not continuous exact integration.
        assert!((state.positions[0][2] - (-9.81*0.01*0.01*1000.*1001./2.)).abs() < 1e-8);
        let mut state = xpbd::State { positions:vec![[0.;3],[2.,0.,0.]],velocities:vec![[0.;3];2],frame:0 };
        let mut cfg=config();
        cfg.gravity=[0.;3];
        step(&mut state,&[0.,1.],&[xpbd::Distance{a:0,b:1,rest:1.,compliance:0.}],cfg,&mut run).unwrap();
        assert_eq!(state.positions,vec![[0.;3],[1.,0.,0.]]);
    }
}
