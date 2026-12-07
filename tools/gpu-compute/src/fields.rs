//! Opt-in scalar-field grid evaluation on the existing batch engine.
//! All coordinates are local model units, X fastest, negative inside.
//! TPMS levels and bands are dimensionless, not metric signed distances.

use super::{Failure, GpuEngine, MAX_COUNT, Packed, Tolerance, check_cancel};
use std::{
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

pub const MAX_GRID_SAMPLES: usize = 64 * 1024 * 1024;
const MAX_AXIS: usize = 1024;
const PREVIEW_STRIDE: usize = 256;
// f64 output + packed GPU readback, excluding driver and caller storage.
const HOST_BYTES_PER_SAMPLE: usize = 24;
const HOST_FIXED_BYTES: usize = 96;
// Keep WGSL length(), products and quotients in a conservative normal range.
// Other valid f64 inputs use the CPU path; do not silently clamp them.
const GPU_MAX_MAGNITUDE: f64 = 1e15;
const GPU_MIN_NONZERO: f64 = 1e-15;

#[derive(Clone, Copy, Debug)]
#[repr(u32)]
pub enum Primitive {
    Sphere,
    Box,
    Torus,
    Cylinder,
}
#[derive(Clone, Copy, Debug)]
#[repr(u32)]
pub enum Blend {
    Union,
    Intersection,
    Difference,
    SmoothUnion,
    SmoothIntersection,
    SmoothDifference,
}
#[derive(Clone, Copy, Debug)]
#[repr(u32)]
pub enum Tpms {
    Gyroid,
    SchwarzP,
    Diamond,
    Neovius,
    Iwp,
}
#[derive(Clone, Copy, Debug)]
#[repr(u32)]
pub enum Lattice {
    SimpleCubic,
    BodyCenteredCubic,
}

#[derive(Clone, Copy, Debug)]
pub enum Field {
    Primitive {
        kind: Primitive,
        center: [f64; 3],
        size: f64,
    },
    Plane {
        normal: [f64; 3],
        offset: f64,
    },
    // A is at the origin; B is translated by offset, as in implicit_fields.rs.
    Blend {
        a: Primitive,
        b: Primitive,
        sizes: [f64; 2],
        offset: [f64; 3],
        kind: Blend,
        smoothing: f64,
    },
    TpmsLevel {
        kind: Tpms,
        cell: f64,
    },
    // Same normalized formulas, Z grading and box/cylinder clipping as implicit_fields.rs.
    GradedTpms {
        kind: Tpms,
        cell: f64,
        band: [f64; 2],
        size: [f64; 3],
        cylinder: bool,
    },
    // Unclipped periodic struts; Z controls the radius in model units.
    GradedLattice {
        kind: Lattice,
        cell: f64,
        radii: [f64; 2],
        z_range: [f64; 2],
    },
    Metaballs {
        radius: f64,
        separation: f64,
        threshold: f64,
    },
}

fn norm(v: [f64; 3]) -> f64 {
    v[0].hypot(v[1]).hypot(v[2])
}
fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    std::array::from_fn(|i| a[i] - b[i])
}
fn positive(v: f64) -> bool {
    v.is_finite() && v > 0.
}
fn finite(v: &[f64]) -> bool {
    v.iter().all(|x| x.is_finite())
}
fn gpu_scalar(v: f64) -> bool {
    v.is_finite() && v.abs() <= GPU_MAX_MAGNITUDE && (v == 0. || v.abs() >= GPU_MIN_NONZERO)
}

fn primitive(kind: Primitive, p: [f64; 3], s: f64) -> f64 {
    match kind {
        Primitive::Sphere => norm(p) - s,
        Primitive::Box => {
            let q = p.map(|v| v.abs() - s);
            norm(q.map(|v| v.max(0.))) + q[0].max(q[1]).max(q[2]).min(0.)
        }
        Primitive::Torus => (p[0].hypot(p[1]) - s).hypot(p[2]) - s * 0.3,
        Primitive::Cylinder => {
            let r = p[0].hypot(p[1]) - s;
            let z = p[2].abs() - s;
            r.max(z).min(0.) + r.max(0.).hypot(z.max(0.))
        }
    }
}

fn smooth_min(a: f64, b: f64, k: f64) -> f64 {
    if k == 0. {
        return a.min(b);
    }
    let h = (k - (a - b).abs()).max(0.) / k;
    a.min(b) - (h * h) * (k / 4.)
}

fn combine(kind: Blend, a: f64, b: f64, k: f64) -> f64 {
    match kind {
        Blend::Union => a.min(b),
        Blend::Intersection => a.max(b),
        Blend::Difference => a.max(-b),
        Blend::SmoothUnion => smooth_min(a, b, k),
        Blend::SmoothIntersection => -smooth_min(-a, -b, k),
        Blend::SmoothDifference => -smooth_min(-a, b, k),
    }
}

fn tpms(kind: Tpms, p: [f64; 3], cell: f64) -> f64 {
    // Reduce periodic coordinates before scaling: TAU / cell can overflow
    // even when the phase of a finite input is well defined.
    let [x, y, z] = p.map(|v| std::f64::consts::TAU * ((v % cell) / cell));
    let ((sx, cx), (sy, cy), (sz, cz)) = (x.sin_cos(), y.sin_cos(), z.sin_cos());
    match kind {
        Tpms::Gyroid => (sx * cy + sy * cz + sz * cx) / 1.5,
        Tpms::SchwarzP => (cx + cy + cz) / 3.,
        Tpms::Diamond => (sx * sy * sz + sx * cy * cz + cx * sy * cz + cx * cy * sz) / 1.5,
        Tpms::Neovius => (3. * (cx + cy + cz) + 4. * cx * cy * cz) / 13.,
        Tpms::Iwp => {
            (2. * (cx * cy + cy * cz + cz * cx)
                - ((2. * x).cos() + (2. * y).cos() + (2. * z).cos()))
                / 3.
        }
    }
}

fn strut_distance(kind: Lattice, p: [f64; 3], cell: f64) -> f64 {
    // Absolute coordinate in the centred periodic cell; nearest BCC segment
    // is the diagonal in this octant. Its projection stays on the segment.
    let q = p.map(|v| {
        let t = v.rem_euclid(cell);
        t.min(cell - t)
    });
    match kind {
        Lattice::SimpleCubic => q[0].hypot(q[1]).min(q[1].hypot(q[2])).min(q[2].hypot(q[0])),
        Lattice::BodyCenteredCubic => {
            let mean = q[0] / 3. + q[1] / 3. + q[2] / 3.;
            norm(q.map(|x| x - mean))
        }
    }
}

impl Field {
    fn validate(self) -> Result<(), Failure> {
        let valid = match self {
            Self::Primitive { center, size, .. } => finite(&center) && positive(size),
            Self::Plane { normal, offset } => {
                finite(&normal) && positive(norm(normal)) && offset.is_finite()
            }
            Self::Blend {
                sizes,
                offset,
                smoothing,
                ..
            } => {
                sizes.into_iter().all(positive)
                    && finite(&offset)
                    && smoothing.is_finite()
                    && smoothing >= 0.
            }
            Self::TpmsLevel { cell, .. } => positive(cell),
            Self::GradedTpms {
                cell, band, size, ..
            } => {
                positive(cell)
                    && size.into_iter().all(positive)
                    && finite(&band)
                    && band.iter().all(|&x| x >= 0.)
            }
            Self::GradedLattice {
                cell,
                radii,
                z_range,
                ..
            } => {
                positive(cell)
                    && radii.into_iter().all(|r| positive(r) && r < cell * 0.5)
                    && finite(&z_range)
                    && positive(z_range[1] - z_range[0])
            }
            Self::Metaballs {
                radius,
                separation,
                threshold,
            } => {
                positive(radius)
                    && separation.is_finite()
                    && separation >= 0.
                    && positive(threshold)
            }
        };
        if valid {
            Ok(())
        } else {
            Err(Failure::InvalidInput)
        }
    }

    fn cell(self) -> Option<f64> {
        match self {
            Self::TpmsLevel { cell, .. }
            | Self::GradedTpms { cell, .. }
            | Self::GradedLattice { cell, .. } => Some(cell),
            _ => None,
        }
    }

    // Called only after validation. f64 reference uses the original coordinates
    // and parameters, not the values rounded for GPU upload.
    fn value(self, p: [f64; 3]) -> Result<f64, Failure> {
        let v = match self {
            Self::Primitive { kind, center, size } => primitive(kind, sub(p, center), size),
            Self::Plane { normal, offset } => {
                let n = norm(normal);
                (0..3).map(|i| p[i] * (normal[i] / n)).sum::<f64>() - offset
            }
            Self::Blend {
                a,
                b,
                sizes,
                offset,
                kind,
                smoothing,
            } => {
                let da = primitive(a, p, sizes[0]);
                let db = primitive(b, sub(p, offset), sizes[1]);
                if !da.is_finite() || !db.is_finite() {
                    return Err(Failure::InvalidOutput);
                }
                combine(kind, da, db, smoothing)
            }
            Self::TpmsLevel { kind, cell } => tpms(kind, p, cell),
            Self::GradedTpms {
                kind,
                cell,
                band,
                size,
                cylinder,
            } => {
                let half = size.map(|v| v * 0.5);
                let t = band[0] + (band[1] - band[0]) * (p[2] / size[2]).clamp(0., 1.);
                let outside_xy = if cylinder {
                    p[0].hypot(p[1]) - half[0].min(half[1])
                } else {
                    (p[0].abs() - half[0]).max(p[1].abs() - half[1])
                };
                let outside = outside_xy.max((p[2] - half[2]).abs() - half[2]);
                let level = tpms(kind, p, cell);
                if !level.is_finite() {
                    return Err(Failure::InvalidOutput);
                }
                (level.abs() - t).max(outside)
            }
            Self::GradedLattice {
                kind,
                cell,
                radii,
                z_range,
            } => {
                let t = ((p[2] - z_range[0]) / (z_range[1] - z_range[0])).clamp(0., 1.);
                strut_distance(kind, p, cell) - (radii[0] + (radii[1] - radii[0]) * t)
            }
            Self::Metaballs {
                radius,
                separation,
                threshold,
            } => {
                let density = |x: f64| {
                    let d = norm(sub(p, [x, 0., 0.])) / radius;
                    1. / (1. + d * d)
                };
                threshold - density(-separation * 0.5) - density(separation * 0.5)
            }
        };
        if v.is_finite() {
            Ok(v)
        } else {
            Err(Failure::InvalidOutput)
        }
    }

    /// Independently evaluate a single point in model coordinates.
    pub fn evaluate(self, p: [f64; 3]) -> Result<f64, Failure> {
        self.validate()?;
        if !finite(&p) {
            return Err(Failure::InvalidInput);
        }
        self.value(p)
    }

    // Same 64-byte uniform layout as Operation::words. operation=5, field
    // discriminant in padding.x, global grid offset in padding.y.
    fn words(self, count: usize, offset: usize) -> Option<[u32; 16]> {
        let (kind, rows) = match self {
            Self::Primitive {
                kind,
                center: [x, y, z],
                size,
            } => (
                0,
                [[x, y, z, size], [kind as u32 as f64, 0., 0., 0.], [0.; 4]],
            ),
            Self::Plane { normal, offset } => {
                let n = norm(normal);
                (
                    1,
                    [
                        [normal[0] / n, normal[1] / n, normal[2] / n, offset],
                        [0.; 4],
                        [0.; 4],
                    ],
                )
            }
            Self::Blend {
                a,
                b,
                sizes,
                offset: [x, y, z],
                kind,
                smoothing,
            } => (
                2,
                [
                    [sizes[0], sizes[1], smoothing, 0.],
                    [x, y, z, 0.],
                    [a as u32 as f64, b as u32 as f64, kind as u32 as f64, 0.],
                ],
            ),
            Self::TpmsLevel { kind, cell } => {
                (3, [[cell, kind as u32 as f64, 0., 0.], [0.; 4], [0.; 4]])
            }
            Self::GradedTpms {
                kind,
                cell,
                band,
                size: [x, y, z],
                cylinder,
            } => (
                4,
                [
                    [cell, kind as u32 as f64, band[0], band[1]],
                    [x, y, z, if cylinder { 1. } else { 0. }],
                    [0.; 4],
                ],
            ),
            Self::GradedLattice {
                kind,
                cell,
                radii,
                z_range,
            } => (
                5,
                [
                    [cell, kind as u32 as f64, radii[0], radii[1]],
                    [z_range[0], z_range[1], 0., 0.],
                    [0.; 4],
                ],
            ),
            Self::Metaballs {
                radius,
                separation,
                threshold,
            } => (6, [[radius, separation, threshold, 0.], [0.; 4], [0.; 4]]),
        };
        let mut words = [0; 16];
        words[..4].copy_from_slice(&[count as u32, 5, kind, offset as u32]);
        for (i, v) in rows.into_iter().flatten().enumerate() {
            let f = v as f32;
            if !gpu_scalar(v) {
                return None;
            }
            words[i + 4] = f.to_bits();
        }
        if let Self::GradedLattice { z_range, .. } = self
            && z_range[1] as f32 <= z_range[0] as f32
        {
            return None;
        }
        Some(words)
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Grid {
    pub origin: [f64; 3],
    pub step: [f64; 3],
    /// Number of samples, not cells. X varies fastest.
    pub dims: [usize; 3],
}
impl Grid {
    /// Choose independent axis counts from a maximum model-unit pitch.
    /// Includes both bounds (up to f64 coordinate rounding). Never silently
    /// coarsens a request to fit the sample/axis limits.
    pub fn from_bounds(lo: [f64; 3], hi: [f64; 3], max_pitch: f64) -> Result<Self, Failure> {
        if !finite(&lo) || !finite(&hi) || !positive(max_pitch) {
            return Err(Failure::InvalidInput);
        }
        let mut dims = [0; 3];
        let mut step = [0.; 3];
        for i in 0..3 {
            let span = hi[i] - lo[i];
            if !positive(span) {
                return Err(Failure::InvalidInput);
            }
            let intervals = (span / max_pitch).ceil().max(1.);
            if intervals >= MAX_AXIS as f64 {
                return Err(Failure::ResourceLimit);
            }
            dims[i] = intervals as usize + 1;
            step[i] = span / intervals;
            if step[i] > max_pitch {
                return Err(Failure::ResourceLimit);
            }
        }
        let grid = Self {
            origin: lo,
            step,
            dims,
        };
        grid.sample_count()?;
        Ok(grid)
    }

    fn boundary(self, index: usize) -> bool {
        let [nx, ny, nz] = self.dims;
        let x = index % nx;
        let y = (index / nx) % ny;
        let z = index / (nx * ny);
        x == 0 || x + 1 == nx || y == 0 || y + 1 == ny || z == 0 || z + 1 == nz
    }

    pub fn sample_count(self) -> Result<usize, Failure> {
        if !finite(&self.origin)
            || !self.step.into_iter().all(positive)
            || self.dims.contains(&0)
        {
            return Err(Failure::InvalidInput);
        }
        if self.dims.iter().any(|&n| n > MAX_AXIS) {
            return Err(Failure::ResourceLimit);
        }
        let mut total = 1usize;
        for i in 0..3 {
            total = total
                .checked_mul(self.dims[i])
                .ok_or(Failure::ResourceLimit)?;
            let last = self.origin[i] + self.step[i] * (self.dims[i] - 1) as f64;
            if !last.is_finite()
                || (self.dims[i] > 1
                    && (self.origin[i] + self.step[i] <= self.origin[i]
                        || self.step[i] <= self.origin[i].abs().max(last.abs()) * f64::EPSILON))
            {
                return Err(Failure::InvalidInput);
            }
        }
        if total > MAX_GRID_SAMPLES {
            return Err(Failure::ResourceLimit);
        }
        Ok(total)
    }

    fn point(self, i: usize) -> [f64; 3] {
        let n = self.dims;
        let xyz = [i % n[0], (i / n[0]) % n[1], i / (n[0] * n[1])];
        std::array::from_fn(|k| self.origin[k] + self.step[k] * xyz[k] as f64)
    }

    // Conservative preview domain: no collapsed f32 grid axes, and no
    // high-frequency argument reduction at hundreds of cells from local zero.
    fn metadata(self, field: Field) -> Option<(Packed, Packed)> {
        let mut o = [0.; 4];
        let mut s = [0.; 4];
        for i in 0..3 {
            let end64 = self.origin[i] + self.step[i] * (self.dims[i] - 1) as f64;
            if !gpu_scalar(self.origin[i]) || !gpu_scalar(self.step[i]) || !gpu_scalar(end64) {
                return None;
            }
            o[i] = self.origin[i] as f32;
            s[i] = self.step[i] as f32;
            let end = o[i] + s[i] * (self.dims[i] - 1) as f32;
            if !o[i].is_finite()
                || !end.is_finite()
                || !s[i].is_finite()
                || s[i] <= 0.
                || (self.dims[i] > 1 && s[i] <= o[i].abs().max(end.abs()) * f32::EPSILON)
            {
                return None;
            }
            if let Some(cell) = field.cell()
                && self.origin[i].abs().max(end64.abs()) / cell > 256.
            {
                return None;
            }
        }
        o[3] = self.dims[0] as f32;
        s[3] = self.dims[1] as f32;
        Some((o, s))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Validation {
    /// Compare every candidate to the f64 reference, including inside/outside.
    Full,
    /// Preview only: check endpoints, every 256th sample and near-zero candidates.
    /// Unsampled error is unknown. Never use as an authoritative manufacturing field.
    Preview,
}
#[derive(Clone, Copy, Debug)]
pub struct GridOptions {
    pub tile_samples: usize,
    pub tolerance: Tolerance,
    pub validation: Validation,
}
impl Default for GridOptions {
    fn default() -> Self {
        Self {
            tile_samples: MAX_COUNT,
            tolerance: Tolerance {
                absolute: 2e-4,
                relative: 1e-5,
            },
            validation: Validation::Full,
        }
    }
}
#[derive(Debug, Default)]
pub struct GridReport {
    pub samples: usize,
    pub cpu_tiles: usize,
    pub verified_tiles: usize,
    pub preview_tiles: usize,
    pub fallback_tiles: usize,
    pub first_fallback: Option<Failure>,
    pub cpu_wall: Duration,
    /// Dispatch/readback wall time, including host-to-device transfer.
    pub gpu_wall: Duration,
    pub validation_wall: Duration,
    pub checked_samples: usize,
    pub max_checked_abs_error: Option<f64>,
    pub completed_upload_bytes: u64,
    pub completed_download_bytes: u64,
    pub logical_gpu_bytes: u64,
    /// Logical host tile payload, excluding caller output and driver staging.
    pub logical_host_tile_bound: usize,
}

impl GpuEngine {
    fn dispatch_field_grid(
        &mut self,
        field: Field,
        origin: Packed,
        step: Packed,
        offset: usize,
        count: usize,
        cancel: &AtomicBool,
    ) -> Result<Vec<Packed>, Failure> {
        check_cancel(cancel)?;
        if count == 0 || count > self.capacity {
            return Err(Failure::ResourceLimit);
        }
        if self.retired.load(Ordering::Acquire) {
            return Err(Failure::DeviceError);
        }
        let words = field.words(count, offset).ok_or(Failure::InvalidInput)?;
        // Only 2 vec4 metadata records + the existing uniform, not N points.
        self.queue
            .write_buffer(&self.lhs, 0, bytemuck::cast_slice(&[origin]));
        self.queue
            .write_buffer(&self.rhs, 0, bytemuck::cast_slice(&[step]));
        self.submit_batch(count, &words, cancel)
    }
}

fn verify_tile(
    grid: Grid,
    field: Field,
    start: usize,
    candidate: &[Packed],
    options: GridOptions,
    report: &mut GridReport,
    cancel: &AtomicBool,
) -> Result<bool, Failure> {
    let mut accepted = true;
    for (i, v) in candidate.iter().enumerate() {
        if i % 256 == 0 {
            check_cancel(cancel)?;
        }
        let actual = f64::from(v[0]);
        if !actual.is_finite() {
            return Err(Failure::InvalidOutput);
        }
        let near = options.tolerance.absolute + options.tolerance.relative * actual.abs();
        if options.validation == Validation::Preview
            && i != 0
            && i + 1 != candidate.len()
            && !(start + i).is_multiple_of(PREVIEW_STRIDE)
            && near.is_finite()
            && actual.abs() > near
        {
            continue;
        }
        let expected = field.value(grid.point(start + i))?;
        let error = (actual - expected).abs();
        report.checked_samples += 1;
        report.max_checked_abs_error = Some(
            report
                .max_checked_abs_error
                .map_or(error, |old| old.max(error)),
        );
        let bound = options.tolerance.absolute + options.tolerance.relative * expected.abs();
        if !bound.is_finite()
            || error > bound
            || (actual < 0.) != (expected < 0.)
            || (actual == 0.) != (expected == 0.)
        {
            accepted = false;
        }
    }
    check_cancel(cancel)?;
    Ok(accepted)
}

/// Stream non-overlapping tiles in global X-fastest order. A successful call
/// emits every sample once; callback errors/cancellation return Err, and the
/// caller must discard any partial output. No mesh extraction is performed.
/// With no engine the original f64 CPU path is used. A failed GPU tile is
/// recomputed completely on CPU, and remaining tiles stay on CPU.
pub fn sample_grid(
    grid: Grid,
    field: Field,
    options: GridOptions,
    mut gpu: Option<&mut GpuEngine>,
    cancel: &AtomicBool,
    mut emit: impl FnMut(usize, &[f64]) -> Result<(), Failure>,
) -> Result<GridReport, Failure> {
    check_cancel(cancel)?;
    field.validate()?;
    let total = grid.sample_count()?;
    if options.tile_samples == 0
        || options.tile_samples > MAX_COUNT
        || !options.tolerance.absolute.is_finite()
        || options.tolerance.absolute < 0.
        || !options.tolerance.relative.is_finite()
        || options.tolerance.relative < 0.
    {
        return Err(Failure::InvalidInput);
    }
    let tile = options
        .tile_samples
        .min(gpu.as_ref().map_or(MAX_COUNT, |g| g.capacity));
    let mut report = GridReport {
        samples: total,
        logical_host_tile_bound: HOST_FIXED_BYTES + tile.min(total) * HOST_BYTES_PER_SAMPLE,
        logical_gpu_bytes: gpu.as_ref().map_or(0, |g| g.logical_buffer_bytes()),
        ..GridReport::default()
    };
    let metadata = grid.metadata(field);
    let requested_gpu = gpu.is_some();
    if requested_gpu && (metadata.is_none() || field.words(1, 0).is_none()) {
        report.first_fallback = Some(Failure::InvalidInput);
        gpu = None;
    }
    let mut values = Vec::new();
    values
        .try_reserve_exact(tile.min(total))
        .map_err(|_| Failure::ResourceLimit)?;
    for start in (0..total).step_by(tile) {
        check_cancel(cancel)?;
        let count = tile.min(total - start);
        values.clear();
        let mut accepted = false;
        let mut failed = None;
        if let (Some(engine), Some((origin, step))) = (gpu.as_deref_mut(), metadata) {
            let begin = Instant::now();
            let candidate = engine.dispatch_field_grid(field, origin, step, start, count, cancel);
            report.gpu_wall += begin.elapsed();
            check_cancel(cancel)?;
            match candidate {
                Ok(candidate) => {
                    report.completed_upload_bytes += 96;
                    report.completed_download_bytes += 16 * count as u64;
                    if candidate.len() != count {
                        failed = Some(Failure::InvalidOutput);
                    } else {
                        let begin = Instant::now();
                        let verification = verify_tile(
                            grid,
                            field,
                            start,
                            &candidate,
                            options,
                            &mut report,
                            cancel,
                        );
                        report.validation_wall += begin.elapsed();
                        match verification {
                            Ok(true) => {
                                values.extend(candidate.iter().map(|v| f64::from(v[0])));
                                accepted = true;
                                match options.validation {
                                    Validation::Full => report.verified_tiles += 1,
                                    Validation::Preview => report.preview_tiles += 1,
                                }
                            }
                            Ok(false) => failed = Some(Failure::InvalidOutput),
                            Err(Failure::Cancelled) => return Err(Failure::Cancelled),
                            Err(e) => failed = Some(e),
                        }
                    }
                }
                Err(Failure::Cancelled) => return Err(Failure::Cancelled),
                Err(e) => failed = Some(e),
            }
        }
        if let Some(e) = failed {
            report.first_fallback.get_or_insert(e);
            gpu = None;
        }
        if !accepted {
            let begin = Instant::now();
            for i in 0..count {
                if i % 256 == 0 {
                    check_cancel(cancel)?;
                }
                values.push(field.value(grid.point(start + i))?);
            }
            report.cpu_wall += begin.elapsed();
            report.cpu_tiles += 1;
            if requested_gpu {
                report.fallback_tiles += 1;
            }
        }
        check_cancel(cancel)?;
        emit(start, &values)?;
    }
    check_cancel(cancel)?;
    Ok(report)
}

/// Stream with a caller-supplied logical scratch budget. This cap covers the
/// f64 tile and packed GPU result, not caller-owned output or driver staging.
/// Lower the tile size rather than changing the requested grid resolution.
pub fn sample_grid_bounded(
    grid: Grid,
    field: Field,
    mut options: GridOptions,
    host_scratch_bytes: usize,
    gpu: Option<&mut GpuEngine>,
    cancel: &AtomicBool,
    emit: impl FnMut(usize, &[f64]) -> Result<(), Failure>,
) -> Result<GridReport, Failure> {
    check_cancel(cancel)?;
    if options.tile_samples == 0 || options.tile_samples > MAX_COUNT {
        return Err(Failure::InvalidInput);
    }
    let slots = host_scratch_bytes.saturating_sub(HOST_FIXED_BYTES) / HOST_BYTES_PER_SAMPLE;
    if slots == 0 {
        return Err(Failure::ResourceLimit);
    }
    options.tile_samples = options.tile_samples.min(slots);
    sample_grid(grid, field, options, gpu, cancel, emit)
}

/// Preflight a grid intended for closed zero-isosurface extraction. Every
/// boundary sample must be strictly positive and at least one interior sample
/// must be negative. This is necessary, not sufficient, for a closed manifold
/// mesh. It does not certify missed features between samples or mesh quality.
/// Preview-only GPU values are rejected. As with sample_grid, discard all
/// emitted data on any error (including a late boundary/empty-field failure).
pub fn sample_closed_grid(
    grid: Grid,
    field: Field,
    options: GridOptions,
    host_scratch_bytes: usize,
    gpu: Option<&mut GpuEngine>,
    cancel: &AtomicBool,
    mut emit: impl FnMut(usize, &[f64]) -> Result<(), Failure>,
) -> Result<GridReport, Failure> {
    if options.validation != Validation::Full || grid.dims.iter().any(|&n| n < 3) {
        return Err(Failure::InvalidInput);
    }
    let mut inside = false;
    let report = sample_grid_bounded(
        grid,
        field,
        options,
        host_scratch_bytes,
        gpu,
        cancel,
        |start, values| {
            for (i, &value) in values.iter().enumerate() {
                if i % 256 == 0 {
                    check_cancel(cancel)?;
                }
                if grid.boundary(start + i) && value <= 0. {
                    return Err(Failure::InvalidOutput);
                }
                inside |= value < 0.;
            }
            emit(start, values)
        },
    )?;
    if !inside {
        return Err(Failure::InvalidOutput);
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn grid() -> Grid {
        Grid {
            origin: [-1.1, -0.7, 0.15],
            step: [0.2, 0.3, 0.25],
            dims: [9, 7, 3],
        }
    }
    fn sphere() -> Field {
        Field::Primitive {
            kind: Primitive::Sphere,
            center: [0.; 3],
            size: 1.,
        }
    }
    fn collect(
        g: Grid,
        f: Field,
        options: GridOptions,
        gpu: Option<&mut GpuEngine>,
    ) -> (Vec<f64>, GridReport) {
        let mut out = Vec::new();
        let report = sample_grid(g, f, options, gpu, &AtomicBool::new(false), |start, xs| {
            assert_eq!(start, out.len());
            out.extend_from_slice(xs);
            Ok(())
        })
        .unwrap();
        (out, report)
    }

    #[test]
    fn analytic_fields_and_bcc_geometry() {
        assert_eq!(sphere().evaluate([0.; 3]), Ok(-1.));
        assert_eq!(sphere().evaluate([2., 0., 0.]), Ok(1.));
        let plane = Field::Plane {
            normal: [0., 0., 2.],
            offset: 1.,
        };
        assert_eq!(plane.evaluate([100., 0., 3.]), Ok(2.));
        for (kind, expected) in [
            (Tpms::Gyroid, 0.),
            (Tpms::SchwarzP, 1.),
            (Tpms::Diamond, 0.),
            (Tpms::Neovius, 1.),
            (Tpms::Iwp, 1.),
        ] {
            assert_eq!(
                (Field::TpmsLevel { kind, cell: 2. }).evaluate([0.; 3]),
                Ok(expected)
            );
        }
        for kind in [
            Blend::Union,
            Blend::Intersection,
            Blend::Difference,
            Blend::SmoothUnion,
            Blend::SmoothIntersection,
            Blend::SmoothDifference,
        ] {
            let f = Field::Blend {
                a: Primitive::Sphere,
                b: Primitive::Sphere,
                sizes: [1., 1.],
                offset: [0.; 3],
                kind,
                smoothing: 0.4,
            };
            let expected = match kind {
                Blend::Union | Blend::Intersection => -1.,
                Blend::Difference | Blend::SmoothDifference => 1.,
                Blend::SmoothUnion => -1.1,
                Blend::SmoothIntersection => -0.9,
            };
            assert!((f.evaluate([0.; 3]).unwrap() - expected).abs() < 1e-12);
        }
        for x in -9..10 {
            for y in -8..9 {
                for z in -7..8 {
                    let p = [x as f64 * 0.17, y as f64 * 0.21, z as f64 * 0.13];
                    let q = p.map(|v| (v + 0.5).rem_euclid(1.) - 0.5);
                    let mut expected = f64::INFINITY;
                    for sx in [-0.5, 0.5] {
                        for sy in [-0.5, 0.5] {
                            for sz in [-0.5, 0.5] {
                                let d = [sx, sy, sz];
                                let t = (q[0] * sx + q[1] * sy + q[2] * sz) / 0.75;
                                let t = t.clamp(0., 1.);
                                expected = expected.min(norm(sub(q, d.map(|v| t * v))));
                            }
                        }
                    }
                    assert!(
                        (strut_distance(Lattice::BodyCenteredCubic, p, 1.) - expected).abs()
                            < 1e-12
                    );
                }
            }
        }
    }

    #[test]
    fn tiles_are_ordered_and_independent_of_boundaries() {
        let (a, ra) = collect(
            grid(),
            sphere(),
            GridOptions {
                tile_samples: 1,
                ..Default::default()
            },
            None,
        );
        let (b, rb) = collect(
            grid(),
            sphere(),
            GridOptions {
                tile_samples: 65,
                ..Default::default()
            },
            None,
        );
        assert_eq!(a, b);
        assert_eq!(ra.cpu_tiles, a.len());
        assert_eq!(rb.cpu_tiles, a.len().div_ceil(65));
        for (i, v) in a.iter().enumerate() {
            assert_eq!(*v, sphere().evaluate(grid().point(i)).unwrap());
        }
        assert_eq!(rb.completed_upload_bytes, 0);
    }

    #[test]
    fn limits_precision_and_cancellation() {
        let mut g = grid();
        g.dims = [1024; 3];
        assert_eq!(g.sample_count(), Err(Failure::ResourceLimit));
        g.dims = [2, 1, 1];
        g.origin = [1e12, 0., 0.];
        g.step = [1., 1., 1.];
        assert!(g.sample_count().is_ok());
        assert!(g.metadata(sphere()).is_none());
        g.step[0] = 1e-8;
        assert_eq!(g.sample_count(), Err(Failure::InvalidInput));
        let cancel = AtomicBool::new(false);
        let mut calls = 0;
        let result = sample_grid(
            grid(),
            sphere(),
            GridOptions {
                tile_samples: 7,
                ..Default::default()
            },
            None,
            &cancel,
            |_, _| {
                calls += 1;
                cancel.store(true, Ordering::Relaxed);
                Ok(())
            },
        );
        assert!(matches!(result, Err(Failure::Cancelled)));
        assert_eq!(calls, 1);
        assert!(matches!(
            GpuEngine::new(wgpu::Backends::VULKAN, 65, 0),
            Err(Failure::ResourceLimit)
        ));
    }

    #[test]
    fn validation_detects_wrong_sign_even_within_tolerance_and_nan() {
        let g = Grid {
            origin: [1.000001, 0., 0.],
            step: [1.; 3],
            dims: [1; 3],
        };
        let cancel = AtomicBool::new(false);
        let mut report = GridReport::default();
        assert!(
            !verify_tile(
                g,
                sphere(),
                0,
                &[[-0.000001, 0., 0., 0.]],
                GridOptions::default(),
                &mut report,
                &cancel
            )
            .unwrap()
        );
        assert_eq!(report.checked_samples, 1);
        assert!(matches!(
            verify_tile(
                g,
                sphere(),
                0,
                &[[f32::NAN; 4]],
                GridOptions::default(),
                &mut report,
                &cancel
            ),
            Err(Failure::InvalidOutput)
        ));
    }

    #[test]
    fn preview_receipt_does_not_claim_full_validation() {
        let g = Grid {
            origin: [2., 0., 0.],
            step: [0.01, 1., 1.],
            dims: [513, 1, 1],
        };
        let candidate: Vec<Packed> = (0..513)
            .map(|i| [sphere().evaluate(g.point(i)).unwrap() as f32, 0., 0., 0.])
            .collect();
        let cancel = AtomicBool::new(false);
        let options = GridOptions {
            validation: Validation::Preview,
            ..Default::default()
        };
        let mut report = GridReport::default();
        assert!(verify_tile(g, sphere(), 0, &candidate, options, &mut report, &cancel).unwrap());
        assert_eq!(report.checked_samples, 3);
        let mut bad = candidate;
        bad[256][0] += 1.;
        assert!(
            !verify_tile(
                g,
                sphere(),
                0,
                &bad,
                options,
                &mut GridReport::default(),
                &cancel
            )
            .unwrap()
        );
    }

    #[test]
    fn aspect_aware_grid_budget_and_boundary_preflight() {
        let grid = Grid::from_bounds([-2., -2., -2.], [2., 2., 2.], 0.5).unwrap();
        assert_eq!(grid.dims, [9; 3]);
        let thin = Grid::from_bounds([0.; 3], [4., 2., 1.], 0.5).unwrap();
        assert_eq!(thin.dims, [9, 5, 3]);
        assert!(matches!(
            Grid::from_bounds([0.; 3], [4.; 3], 1e-6),
            Err(Failure::ResourceLimit)
        ));
        let cancel = AtomicBool::new(false);
        let budget = HOST_FIXED_BYTES + 7 * HOST_BYTES_PER_SAMPLE;
        let mut output = Vec::new();
        let report = sample_closed_grid(
            grid,
            sphere(),
            GridOptions::default(),
            budget,
            None,
            &cancel,
            |start, values| {
                assert_eq!(start, output.len());
                assert!(values.len() <= 7);
                output.extend_from_slice(values);
                Ok(())
            },
        )
        .unwrap();
        assert_eq!(output.len(), 729);
        assert_eq!(output[364], -1.);
        assert_eq!(report.cpu_tiles, 729_usize.div_ceil(7));
        assert!(report.logical_host_tile_bound <= budget);
        let clipped = Grid::from_bounds([-0.5; 3], [0.5; 3], 0.25).unwrap();
        let empty = Field::Primitive {
            kind: Primitive::Sphere,
            center: [10.; 3],
            size: 1.,
        };
        for (g, field) in [(clipped, sphere()), (grid, empty)] {
            assert!(matches!(
                sample_closed_grid(
                    g,
                    field,
                    GridOptions::default(),
                    budget,
                    None,
                    &cancel,
                    |_, _| Ok(())
                ),
                Err(Failure::InvalidOutput)
            ));
        }
        assert!(matches!(
            sample_grid_bounded(
                grid,
                sphere(),
                GridOptions::default(),
                HOST_FIXED_BYTES,
                None,
                &cancel,
                |_, _| Ok(())
            ),
            Err(Failure::ResourceLimit)
        ));
        assert!(matches!(
            sample_closed_grid(
                grid,
                sphere(),
                GridOptions {
                    validation: Validation::Preview,
                    ..Default::default()
                },
                budget,
                None,
                &cancel,
                |_, _| Ok(())
            ),
            Err(Failure::InvalidInput)
        ));
    }

    #[test]
    fn zero_boundary_is_not_interchangeable_with_positive_and_periodic_phase_is_finite() {
        let g = Grid {
            origin: [1., 0., 0.],
            step: [1.; 3],
            dims: [1; 3],
        };
        assert!(
            !verify_tile(
                g,
                sphere(),
                0,
                &[[1e-8, 0., 0., 0.]],
                GridOptions::default(),
                &mut GridReport::default(),
                &AtomicBool::new(false)
            )
            .unwrap()
        );
        // TAU / cell would overflow although the point is an exact quarter period.
        let field = Field::TpmsLevel {
            kind: Tpms::Gyroid,
            cell: 1e-310,
        };
        let actual = field.evaluate([2.5e-311, 0., 0.]).unwrap();
        assert!((actual - 2. / 3.).abs() < 1e-12);
    }

    #[test]
    fn rejects_invalid_parameters_and_gpu_range_without_changing_cpu_values() {
        let f = Field::Primitive {
            kind: Primitive::Sphere,
            center: [0.; 3],
            size: 1e-100,
        };
        assert_eq!(f.evaluate([0.; 3]), Ok(-1e-100));
        assert!(f.words(1, 0).is_none());
        assert_eq!(
            (Field::TpmsLevel {
                kind: Tpms::Gyroid,
                cell: 0.
            })
            .evaluate([0.; 3]),
            Err(Failure::InvalidInput)
        );
        assert_eq!(
            (Field::Plane {
                normal: [0.; 3],
                offset: 0.
            })
            .evaluate([0.; 3]),
            Err(Failure::InvalidInput)
        );
        let field = Field::TpmsLevel {
            kind: Tpms::Gyroid,
            cell: 0.001,
        };
        assert!(grid().metadata(field).is_none());
    }

    #[test]
    #[ignore = "requires a physical Vulkan or DX12 adapter; run explicitly"]
    fn physical_gpu_fields_and_tile_boundary() {
        let mut gpu = GpuEngine::new(
            wgpu::Backends::VULKAN | wgpu::Backends::DX12,
            65,
            64 * 65 + 64,
        )
        .unwrap();
        let g = grid();
        let fields = [
            sphere(),
            Field::Plane {
                normal: [1., 0., 0.],
                offset: 0.07,
            },
            Field::Blend {
                a: Primitive::Box,
                b: Primitive::Torus,
                sizes: [0.8, 0.7],
                offset: [0.2, 0.13, 0.1],
                kind: Blend::SmoothUnion,
                smoothing: 0.25,
            },
            Field::TpmsLevel {
                kind: Tpms::Gyroid,
                cell: 2.3,
            },
            Field::TpmsLevel {
                kind: Tpms::SchwarzP,
                cell: 2.3,
            },
            Field::TpmsLevel {
                kind: Tpms::Diamond,
                cell: 2.3,
            },
            Field::TpmsLevel {
                kind: Tpms::Neovius,
                cell: 2.3,
            },
            Field::TpmsLevel {
                kind: Tpms::Iwp,
                cell: 2.3,
            },
            Field::GradedTpms {
                kind: Tpms::Gyroid,
                cell: 2.3,
                band: [0.15, 0.37],
                size: [3.7, 3.1, 2.9],
                cylinder: true,
            },
            Field::GradedLattice {
                kind: Lattice::BodyCenteredCubic,
                cell: 2.3,
                radii: [0.11, 0.32],
                z_range: [-1., 2.],
            },
            Field::Metaballs {
                radius: 1.2,
                separation: 1.7,
                threshold: 0.83,
            },
        ];
        let options = GridOptions {
            tile_samples: 101,
            ..Default::default()
        };
        for f in fields {
            let (cpu, _) = collect(g, f, options, None);
            let (actual, report) = collect(g, f, options, Some(&mut gpu));
            assert_eq!(report.fallback_tiles, 0, "{f:?}: {report:?}");
            assert_eq!(report.verified_tiles, actual.len().div_ceil(65));
            assert_eq!(report.checked_samples, actual.len());
            assert_eq!(
                report.completed_upload_bytes,
                96 * report.verified_tiles as u64
            );
            for (a, b) in actual.iter().zip(cpu) {
                assert!(
                    (a - b).abs()
                        <= options.tolerance.absolute + options.tolerance.relative * b.abs()
                );
                assert_eq!(*a < 0., b < 0.);
            }
        }
        let collapsed = Grid {
            origin: [1e12, 0., 0.],
            step: [1.; 3],
            dims: [3, 1, 1],
        };
        let f = Field::Primitive {
            kind: Primitive::Sphere,
            center: [1e12, 0., 0.],
            size: 1.5,
        };
        let (actual, report) = collect(collapsed, f, options, Some(&mut gpu));
        assert_eq!(actual, vec![-1.5, -0.5, 0.5]);
        assert_eq!(report.fallback_tiles, 1);
    }
}
