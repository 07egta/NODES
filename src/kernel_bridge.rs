//! Bridge between NODES values and the vendored SolidCraft geometry kernel
//! (`crates/sc-geom`, `crates/sc-kernel`, MIT OR Apache-2.0; see docs/SOLIDCRAFT_CHANGES.md).
//!
//! The kernel is used through this module only. It is *adapted* for NODES rather than exposed
//! as-is: every operation takes NODES curves and values, picks sensible defaults (all edges for a
//! fillet, the top face for a shell, a smooth loft with caps), checks size limits and the cancel
//! flag, and turns kernel errors into Japanese messages that say what failed, why, and how to fix
//! it. Kernel panics are caught by `solidcraft_kernel::guard`.
//!
//! The tolerance policy lives in [`tol`] and nowhere else.
use crate::curve_geometry::{CurveGeometry, NurbsCurve};
use crate::model::{Curve, Mesh};
use solidcraft_geom::bspline::basis_bezier;
use solidcraft_geom::{Loop2, MAX_BEZIER_CTRL, Plane, Region2, Seg2, Vec2, Vec3};
use solidcraft_kernel::{self as sk, Body, KernelError};
use std::collections::HashMap;
use std::sync::Arc;

pub type R<T> = Result<T, String>;
pub type Stop<'a> = &'a dyn Fn() -> bool;

/// The single tolerance policy for exact modelling in NODES (mm and radians).
pub mod tol {
    /// Two points closer than this are the same point.
    pub const ABS: f64 = 1e-6;
    /// Two directions closer than this angle are the same direction.
    pub const ANGLE: f64 = 1e-9;
    /// How far a profile curve may leave its plane and still count as planar.
    pub const PLANAR: f64 = 1e-4;
    /// The largest gap a closed profile may have between its end and start (it is closed exactly).
    pub const CLOSE: f64 = 1e-3;
    /// Sewing tolerance for faces that should share edges (caps, split sheets).
    pub const STITCH: f64 = 1e-4;
    /// Display/STL chord tolerance relative to the body size, clamped to [MIN, MAX] mm.
    pub const CHORD_FRACTION: f64 = 1e-3;
    pub const CHORD_MIN: f64 = 0.005;
    pub const CHORD_MAX: f64 = 0.25;
    /// The finest chord a large body is meshed at, as a fraction of its size. [`CHORD_MAX`]
    /// alone made the triangle count grow with the body (a sphere of radius 1e4 mm needed
    /// 700 000 triangles, beyond [`super::limits::MAX_TRIANGLES`]), so above
    /// `CHORD_MAX / CHORD_LARGE_FRACTION` (2.5 m) the chord follows the size again. A body
    /// then never has more than 10 000 chords across its diagonal: about 90 000 triangles for
    /// the densest primitive (a torus), whatever its size. Below 2.5 m nothing changes.
    pub const CHORD_LARGE_FRACTION: f64 = 1e-4;
    /// Maximum volume difference accepted for a faceted Boolean preview.
    pub const BOOLEAN_PREVIEW_VOLUME_ERROR: f64 = 0.01;
    /// Chord tolerance for a body in one piece of the given size (bounding-box diagonal, mm).
    pub fn chord(size: f64) -> f64 {
        chord_in_pieces(size, size)
    }
    /// Chord tolerance for a body of the given size whose largest separate piece has the size
    /// `piece`. Only the piece makes the chord grow past [`CHORD_MAX`]: two 10 mm cylinders
    /// 130 m apart span 130 m, yet a 13 m chord would flatten each of them into a sliver whose
    /// mesh neither closes nor has a volume. A `piece` that is not finite, not positive, or
    /// larger than `size` counts as `size`.
    pub fn chord_in_pieces(size: f64, piece: f64) -> f64 {
        if size.is_finite() && size > 0. {
            let piece = if piece.is_finite() && piece > 0. {
                piece.min(size)
            } else {
                size
            };
            (size * CHORD_FRACTION)
                .clamp(CHORD_MIN, CHORD_MAX)
                .max(piece * CHORD_LARGE_FRACTION)
        } else {
            CHORD_MAX
        }
    }
    /// [`chord_in_pieces`] for `body`: its size and the size of its largest piece.
    pub fn body_chord(body: &solidcraft_kernel::Body) -> f64 {
        chord_in_pieces(body.size(), body.piece_size())
    }
    /// Weld distance for display meshes of a body of the given size.
    pub fn weld(size: f64) -> f64 {
        if size.is_finite() && size > 0. {
            (size * 1e-8).max(ABS)
        } else {
            ABS
        }
    }
}

/// Size limits that keep a single node from freezing the app.
pub mod limits {
    pub const MAX_SECTIONS: usize = 64;
    pub const MAX_PIECES: usize = 4096;
    pub const MAX_FACES: usize = 20_000;
    pub const MAX_TRIANGLES: usize = 600_000;
    pub const MAX_FACETED_BOOLEAN_TRIANGLES: usize = 8_192;
    pub const MAX_STEP_BYTES: usize = 64 * 1024 * 1024;
    /// Aggregate budgets for one STEP/IGES exchange, not per-body limits.
    pub const MAX_EXCHANGE_BODIES: usize = 1024;
    pub const MAX_EXCHANGE_FACES: usize = 100_000;
    pub const MAX_EXCHANGE_TRIANGLES: usize = MAX_TRIANGLES;
    pub const MAX_EXCHANGE_VERTICES: usize = MAX_TRIANGLES * 3;
    pub const MAX_COORDINATE: f64 = 1e6;
    pub const MAX_SAMPLES: usize = 20_000;
    /// Work budgets for the NODES intersection searches (not the native kernel).
    pub const MAX_INTERSECTION_PAIRS: usize = 10_000_000;
    pub const MAX_INTERSECTION_GRID_ENTRIES: usize = 2_000_000;
}

pub const STOPPED: &str = "計算を停止しました。";

pub(crate) fn stopped(stop: Stop) -> R<()> {
    if stop() { Err(STOPPED.into()) } else { Ok(()) }
}

/// A kernel error as a Japanese message: what failed, why, and how to fix it.
pub fn kernel_error(what: &str, e: KernelError) -> String {
    match e {
        KernelError::Invalid(m) => format!(
            "{what}: 入力が正しくありません（{m}）。曲線が閉じて平面上にあるか、寸法が正の値かを確認してください。"
        ),
        KernelError::Failed(m) => format!(
            "{what}: 計算できませんでした（{m}）。形の重なり方や寸法を少し変えて、もう一度試してください。"
        ),
        KernelError::TooLarge(m) => format!(
            "{what}: 値が周りの形に対して大きすぎます（{m}）。半径や距離を小さくしてください。"
        ),
        KernelError::Internal(m) => format!(
            "{what}: 形状カーネルの内部エラーです（{m}）。入力の形は変わっていません。値を少し変えて試してください。"
        ),
    }
}

/// Run a kernel call with panic protection, cancel checks and a Japanese error.
/// Once the kernel's cancellation is set (`sk::watch::cancellable`, installed by the evaluator's
/// caller) the call's result, error or not, is the stop itself: work cut short is never used.
pub(crate) fn kernel<T>(what: &str, stop: Stop, f: impl FnOnce() -> sk::Result<T>) -> R<T> {
    stopped(stop)?;
    let result = sk::guard(what, f);
    if sk::watch::is_cancelled() {
        return Err(STOPPED.into());
    }
    stopped(stop)?;
    result.map_err(|e| kernel_error(what, e))
}

// ---------------------------------------------------------------------------------------------
// The B-rep value
// ---------------------------------------------------------------------------------------------

/// An exact B-rep body (solid or open sheet) with its welded display/STL mesh.
#[derive(Clone, Debug)]
pub struct BrepValue {
    body: Body,
    preview: Arc<Mesh>,
    closed: bool,
    native_closed: bool,
    recovered_boolean_preview: bool,
}

impl PartialEq for BrepValue {
    fn eq(&self, other: &Self) -> bool {
        self.native_closed == other.native_closed
            && self.recovered_boolean_preview == other.recovered_boolean_preview
            && self.closed == other.closed
            && (Arc::ptr_eq(&self.preview, &other.preview) || self.preview == other.preview)
    }
}

impl BrepValue {
    pub fn new(body: Body, stop: Stop) -> R<Self> {
        Self::new_with_display(body, None, stop)
    }

    // Only the guarded Boolean outcome may pass an existing ordinary native display.
    fn new_with_display(body: Body, display: Option<&Arc<Mesh>>, stop: Stop) -> R<Self> {
        let faces = kernel("面の取得", stop, || Ok(body.face_count()))?;
        if faces == 0 {
            return Err(
                "結果の形が空です。入力が重なっているか、寸法が正しいかを確認してください。".into(),
            );
        }
        if faces > limits::MAX_FACES {
            return Err(format!(
                "面が多すぎます（{faces} 面、上限 {}）。分割数や配列の数を減らしてください。",
                limits::MAX_FACES
            ));
        }
        // Keep the meshes the body makes: listing its edges or faces (picks for fillets, blends,
        // trims) asks for the same tessellation again and reuses the one made for display.
        let body = body.keeping_meshes();
        let native_closed = kernel("B-rep の位相検証", stop, || {
            Ok(sk::boolean_checked::has_closed_native_shells(&body))
        })?;
        let preview = if let Some(display) = display {
            // Keep the same operation boundaries for cancellation even when no remeshing
            // or welding is needed. The output's topology above is still checked anew.
            let preview = kernel("メッシュ化", stop, || Ok(Arc::clone(display)))?;
            stopped(stop)?;
            preview
        } else {
            Arc::new(display_mesh(&body, stop)?)
        };
        // Mesh-only imports retain their existing display/volume semantics. A native sheet
        // cannot become a solid just because tessellation welded its boundary shut.
        let closed = is_watertight(&preview) && (body.is_mesh() || native_closed);
        Ok(Self {
            body,
            preview,
            closed,
            native_closed,
            recovered_boolean_preview: false,
        })
    }
    pub fn body(&self) -> &Body {
        &self.body
    }
    /// Welded triangle mesh for display and STL. A Boolean may use a separately
    /// faceted preview while retaining the original B-rep.
    pub fn preview(&self) -> &Arc<Mesh> {
        &self.preview
    }
    /// Whether the display mesh is watertight and, for a native body, its shells are closed.
    pub fn is_closed(&self) -> bool {
        self.closed
    }
    /// Whether the native B-rep has nonempty closed shells, independent of its preview.
    /// Does not prove surface/edge consistency or absence of self-intersection.
    pub fn native_is_closed(&self) -> bool {
        self.native_closed
    }
    /// Whether the display/STL mesh itself is watertight.
    pub fn mesh_is_watertight(&self) -> bool {
        is_watertight(&self.preview)
    }
    pub fn face_count(&self) -> usize {
        self.body.face_count()
    }
    pub fn edge_count(&self) -> usize {
        self.body.edge_count()
    }
    pub fn weight(&self) -> usize {
        256usize
            .saturating_add(self.preview.vertices.len())
            .saturating_add(self.preview.triangles.len().saturating_mul(3))
    }
    /// Enclosed volume (mm³) from the kernel, or the mesh when the kernel cannot measure.
    pub fn volume(&self) -> Option<f64> {
        if !self.closed {
            return None;
        }
        match sk::guard("体積", || sk::measure_volume(&self.body)) {
            Ok(volume) if volume.is_finite() => Some(volume.abs()),
            _ => {
                let volume = mesh_volume(&self.preview).abs();
                volume.is_finite().then_some(volume)
            }
        }
    }
}

/// Signed volume of a closed triangle mesh (mm³).
///
/// Translate to a referenced vertex before taking determinants. For a closed
/// surface the integral is translation invariant, but world-coordinate
/// determinants can lose all significant digits for small distant solids.
pub fn mesh_volume(m: &Mesh) -> f64 {
    let Some(origin) = m
        .triangles
        .iter()
        .find_map(|t| m.vertices.get(t[0] as usize).copied())
    else {
        return 0.0;
    };
    let (mut sum, mut correction) = (0.0, 0.0);
    for t in &m.triangles {
        let (Some(a), Some(b), Some(c)) = (
            m.vertices.get(t[0] as usize),
            m.vertices.get(t[1] as usize),
            m.vertices.get(t[2] as usize),
        ) else {
            continue;
        };
        let term = dot(sub(*a, origin), cross(sub(*b, origin), sub(*c, origin))) / 6.0;
        let adjusted = term - correction;
        let next = sum + adjusted;
        correction = (next - sum) - adjusted;
        sum = next;
    }
    sum
}

/// Whether every undirected edge is used by exactly two triangles in opposite directions.
pub fn is_watertight(m: &Mesh) -> bool {
    if m.triangles.is_empty() {
        return false;
    }
    let mut directed: HashMap<(u32, u32), u32> = HashMap::with_capacity(m.triangles.len() * 3);
    for t in &m.triangles {
        if t.iter()
            .any(|&i| m.vertices.get(i as usize).is_none_or(|p| !finite(*p)))
        {
            return false;
        }
        for k in 0..3 {
            let a = t[k];
            let b = t[(k + 1) % 3];
            if a == b {
                return false;
            }
            *directed.entry((a, b)).or_insert(0) += 1;
        }
    }
    directed
        .iter()
        .all(|(&(a, b), &n)| n == 1 && directed.get(&(b, a)) == Some(&1))
}

/// Edges used by one triangle only (the open boundary of a mesh), as directed pairs.
pub fn boundary_edges(m: &Mesh) -> Vec<(u32, u32)> {
    let mut count: HashMap<(u32, u32), u32> = HashMap::new();
    for t in &m.triangles {
        for k in 0..3 {
            let (a, b) = (t[k], t[(k + 1) % 3]);
            *count.entry((a.min(b), a.max(b))).or_insert(0) += 1;
        }
    }
    let mut out = Vec::new();
    for t in &m.triangles {
        for k in 0..3 {
            let (a, b) = (t[k], t[(k + 1) % 3]);
            if count.get(&(a.min(b), a.max(b))) == Some(&1) {
                out.push((a, b));
            }
        }
    }
    out
}

/// Kernel tessellation at [`tol::chord`], welded so shared edges become shared vertices.
pub fn display_mesh(body: &Body, stop: Stop) -> R<Mesh> {
    let size = body.size();
    let raw = kernel("メッシュ化", stop, || {
        body.tessellate(tol::body_chord(body))
    })?;
    weld_tessellation(&raw, size, stop)
}

const FINE_MESH_MAX_DIAGONAL_MM: f64 = 5.0;
const FINE_MESH_SIZE_ERROR: &str = "「精細」は通常表示と精細出力のメッシュ外形が対角5 mm以下の形状専用です。通常メッシュを使うか形状を分割してください。";

fn fine_mesh_bounds_fit(mesh: &Mesh, stop: Stop) -> R<bool> {
    let Some(first) = mesh.vertices.first().copied() else {
        return Ok(false);
    };
    let mut lo = first;
    let mut hi = first;
    for chunk in mesh.vertices.chunks(4096) {
        stopped(stop)?;
        for &vertex in chunk {
            if !vertex.iter().all(|v| v.is_finite()) {
                return Ok(false);
            }
            for i in 0..3 {
                lo[i] = lo[i].min(vertex[i]);
                hi[i] = hi[i].max(vertex[i]);
            }
        }
    }
    let d2 = (0..3).map(|i| (hi[i] - lo[i]).powi(2)).sum::<f64>();
    Ok(d2 > 0. && d2 <= FINE_MESH_MAX_DIAGONAL_MM.powi(2))
}

/// Explicit finer export tessellation for small native B-reps. This never
/// changes the body's ordinary preview or the canonical native geometry.
pub(crate) fn fine_small_brep_mesh(value: &BrepValue, stop: Stop) -> R<Mesh> {
    stopped(stop)?;
    let body = value.body();
    if body.is_mesh() || !value.native_is_closed() {
        return Err(
            "「精細」は閉じたネイティブB-rep専用です。開いた面は通常メッシュを指定してください。"
                .into(),
        );
    }
    if !body.size().is_finite()
        || body.size() <= 0.
        || body.size() > tol::CHORD_MIN / tol::CHORD_FRACTION
        || value.face_count() > 256
        || value.preview().triangles.len() > 50_000
        || value.preview().vertices.len() > 150_000
    {
        return Err(
            "「精細」は小さな閉じたB-rep専用です。通常メッシュを使うか形状を分割してください。"
                .into(),
        );
    }
    // Native size is derived from topology vertices; a cylinder can extend
    // beyond all of them. Check sampled extents before and after refinement
    // without treating them as a certificate for the analytic surface.
    if !fine_mesh_bounds_fit(value.preview(), stop)? {
        return Err(FINE_MESH_SIZE_ERROR.into());
    }
    let chord = tol::body_chord(body) * 0.5;
    let raw = kernel("精細メッシュ化", stop, || body.tessellate(chord))?;
    if raw.triangles.len() > 200_000 {
        return Err(
            "精細メッシュが大きすぎます。通常メッシュを使うか形状を分割してください。".into(),
        );
    }
    let mesh = weld_tessellation(&raw, body.size(), stop)?;
    if !fine_mesh_bounds_fit(&mesh, stop)? {
        return Err(FINE_MESH_SIZE_ERROR.into());
    }
    if !is_watertight(&mesh) {
        return Err(
            "精細メッシュの境界が開いています。通常メッシュを使うか形状を確認してください。".into(),
        );
    }
    stopped(stop)?;
    Ok(mesh)
}

fn weld_tessellation(raw: &solidcraft_geom::Mesh, size: f64, stop: Stop) -> R<Mesh> {
    if raw.triangles.len() > limits::MAX_TRIANGLES {
        return Err(format!(
            "メッシュが大きすぎます（{} 三角形）。形を小さくするか、面の数を減らしてください。",
            raw.triangles.len()
        ));
    }
    let points: Vec<[f64; 3]> = raw.positions.iter().map(|p| [p.x, p.y, p.z]).collect();
    if points.iter().any(|p| {
        p.iter()
            .any(|v| !v.is_finite() || v.abs() > limits::MAX_COORDINATE)
    }) {
        return Err("メッシュに無効な座標が含まれています。形の寸法を確認してください。".into());
    }
    let (vertices, map) = weld_until(&points, tol::weld(size), stop).ok_or(STOPPED)?;
    let mut triangles = Vec::with_capacity(raw.triangles.len());
    for (n, t) in raw.triangles.iter().enumerate() {
        if n > 0 && n % CANCEL_STRIDE == 0 {
            stopped(stop)?;
        }
        let mut out = [0u32; 3];
        for k in 0..3 {
            let i = map
                .get(t[k] as usize)
                .copied()
                .ok_or("メッシュの頂点番号が範囲外です。")?;
            out[k] = i;
        }
        if out[0] != out[1] && out[1] != out[2] && out[0] != out[2] {
            triangles.push(out);
        }
    }
    stopped(stop)?;
    Ok(Mesh {
        vertices,
        triangles,
    })
}

/// Merge points closer than `eps` (grid hashing with neighbour lookup). Returns the merged
/// points and the new index of every input point. The distance test is inclusive.
/// Invalid (negative or non-finite) tolerances leave the points unmerged.
pub fn weld(points: &[[f64; 3]], eps: f64) -> (Vec<[f64; 3]>, Vec<u32>) {
    // Never stopped, so always `Some`.
    weld_until(points, eps, &|| false).unwrap_or_default()
}

/// How many points or triangles a mesh loop handles between two looks at the cancel flag
/// (a few milliseconds of work). A mesh smaller than this is not looked at in between: the
/// kernel call that made it has just looked.
const CANCEL_STRIDE: usize = 65_536;

/// [`weld`] that looks at the cancel flag as it goes: `None` once `stop` says so.
fn weld_until(points: &[[f64; 3]], eps: f64, stop: Stop) -> Option<(Vec<[f64; 3]>, Vec<u32>)> {
    if !eps.is_finite() || eps < 0.0 {
        return Some((
            points.to_vec(),
            (0..points.len()).map(|i| i as u32).collect(),
        ));
    }
    let cell = eps.max(f64::MIN_POSITIVE) * 4.;
    let key = |p: [f64; 3]| p.map(|v| (v / cell).floor() as i64);
    let mut grid: HashMap<[i64; 3], Vec<u32>> = HashMap::with_capacity(points.len());
    let mut out: Vec<[f64; 3]> = Vec::with_capacity(points.len());
    let mut map = Vec::with_capacity(points.len());
    for (n, &p) in points.iter().enumerate() {
        if n > 0 && n % CANCEL_STRIDE == 0 && stop() {
            return None;
        }
        let k = key(p);
        let mut found = None;
        'search: for dx in -1..=1 {
            for dy in -1..=1 {
                for dz in -1..=1 {
                    // Float-to-integer conversion saturates for extreme cell indices.
                    // Skip nonexistent neighbours instead of overflowing the index.
                    let (Some(x), Some(y), Some(z)) = (
                        k[0].checked_add(dx),
                        k[1].checked_add(dy),
                        k[2].checked_add(dz),
                    ) else {
                        continue;
                    };
                    if let Some(list) = grid.get(&[x, y, z]) {
                        for &i in list {
                            if out
                                .get(i as usize)
                                .is_some_and(|q| v3(*q).dist(v3(p)) <= eps)
                            {
                                found = Some(i);
                                break 'search;
                            }
                        }
                    }
                }
            }
        }
        let i = match found {
            Some(i) => i,
            None => {
                let i = out.len() as u32;
                out.push(p);
                grid.entry(k).or_default().push(i);
                i
            }
        };
        map.push(i);
    }
    Some((out, map))
}

// ---------------------------------------------------------------------------------------------
// Small vector helpers on NODES points
// ---------------------------------------------------------------------------------------------

type P3 = [f64; 3];
fn add(a: P3, b: P3) -> P3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
fn sub(a: P3, b: P3) -> P3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn scale(a: P3, s: f64) -> P3 {
    [a[0] * s, a[1] * s, a[2] * s]
}
fn dot(a: P3, b: P3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: P3, b: P3) -> P3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
fn norm(a: P3) -> f64 {
    dot(a, a).sqrt()
}
fn dist(a: P3, b: P3) -> f64 {
    norm(sub(a, b))
}
pub fn v3(p: P3) -> Vec3 {
    Vec3::new(p[0], p[1], p[2])
}
pub fn p3(v: Vec3) -> P3 {
    [v.x, v.y, v.z]
}
fn finite(p: P3) -> bool {
    p.iter()
        .all(|v| v.is_finite() && v.abs() <= limits::MAX_COORDINATE)
}

// ---------------------------------------------------------------------------------------------
// NODES curves as Bézier pieces
// ---------------------------------------------------------------------------------------------

/// One rational Bézier piece, homogeneous control points `(x·w, y·w, z·w, w)`.
#[derive(Clone, Debug)]
pub struct Piece {
    pub h: Vec<[f64; 4]>,
}

impl Piece {
    pub(crate) fn degree(&self) -> usize {
        self.h.len().saturating_sub(1)
    }
    pub(crate) fn point_at(&self, t: f64) -> P3 {
        let mut work = self.h.clone();
        let n = work.len();
        for r in 1..n {
            for i in 0..n - r {
                let (Some(&a), Some(&b)) = (work.get(i), work.get(i + 1)) else {
                    continue;
                };
                if let Some(slot) = work.get_mut(i) {
                    *slot = std::array::from_fn(|k| a[k] * (1. - t) + b[k] * t);
                }
            }
        }
        let h = work.first().copied().unwrap_or([0., 0., 0., 1.]);
        let w = if h[3].abs() > 1e-300 { h[3] } else { 1. };
        [h[0] / w, h[1] / w, h[2] / w]
    }
    fn start(&self) -> P3 {
        self.point_at(0.)
    }
    fn end(&self) -> P3 {
        self.point_at(1.)
    }
    fn points(&self) -> Vec<(P3, f64)> {
        self.h
            .iter()
            .map(|h| {
                let w = if h[3].abs() > 1e-300 { h[3] } else { 1. };
                ([h[0] / w, h[1] / w, h[2] / w], h[3])
            })
            .collect()
    }
    fn line(a: P3, b: P3) -> Piece {
        Piece {
            h: vec![[a[0], a[1], a[2], 1.], [b[0], b[1], b[2], 1.]],
        }
    }
}

/// A curve as Bézier pieces in order, and whether it is closed.
pub fn curve_pieces(c: &Curve, stop: Stop) -> R<(Vec<Piece>, bool)> {
    curve_pieces_up_to(c, solidcraft_geom::bspline::MAX_SPLINE_DEGREE, stop)
}

/// [`curve_pieces`] with exact Bézier pieces for NURBS up to `degree`; a
/// NURBS of higher degree (or another kind of geometry) becomes a polyline
/// through its preview.
fn curve_pieces_up_to(c: &Curve, degree: usize, stop: Stop) -> R<(Vec<Piece>, bool)> {
    let pieces = match c.geometry.as_ref() {
        Some(g) => match g.as_nurbs() {
            Some(n) if n.degree() <= solidcraft_geom::bspline::MAX_SPLINE_DEGREE => {
                nurbs_pieces(n, g.domain(), stop)?
            }
            Some(n) if n.degree() <= degree => nurbs_pieces_by_insertion(n, g.domain(), stop)?,
            _ => polyline_pieces(&g.preview(512, stop)?, g.closed()?)?,
        },
        None => polyline_pieces(&c.points, c.closed)?,
    };
    if pieces.is_empty() {
        return Err("曲線に長さがありません。点が重なっていないか確認してください。".into());
    }
    if pieces.len() > limits::MAX_PIECES {
        return Err(format!(
            "曲線が細かすぎます（{} 区間、上限 {}）。「曲線を再構築」で制御点を減らしてください。",
            pieces.len(),
            limits::MAX_PIECES
        ));
    }
    let (first, last) = match (pieces.first(), pieces.last()) {
        (Some(f), Some(l)) => (f.start(), l.end()),
        _ => return Err("曲線が空です。".into()),
    };
    let size = pieces
        .iter()
        .flat_map(|p| p.points())
        .fold(0f64, |m, (p, _)| m.max(norm(p)));
    let closed = c.closed || dist(first, last) <= tol::CLOSE.max(size * 1e-9);
    if pieces
        .iter()
        .flat_map(|p| p.points())
        .any(|(p, w)| !finite(p) || w.is_nan() || w <= 0.)
    {
        return Err("曲線に無効な座標または重みがあります。".into());
    }
    Ok((pieces, closed))
}

fn polyline_pieces(points: &[P3], closed: bool) -> R<Vec<Piece>> {
    // Validate the source before removing short edges. A NaN distance would
    // otherwise silently discard both adjacent edges, hiding malformed input.
    if points.iter().any(|&p| !finite(p)) {
        return Err("曲線に無効な座標があります。".into());
    }
    let mut out = Vec::new();
    let n = points.len();
    let count = if closed { n } else { n.saturating_sub(1) };
    for i in 0..count {
        let (Some(&a), Some(&b)) = (points.get(i), points.get((i + 1) % n.max(1))) else {
            continue;
        };
        if dist(a, b) > tol::ABS {
            out.push(Piece::line(a, b));
        }
    }
    Ok(out)
}

/// Exact Bézier decomposition of a NURBS curve over `interval` (reversed when it runs backwards),
/// using each basis function's Bernstein coefficients on every knot span.
fn nurbs_pieces(n: &NurbsCurve, interval: [f64; 2], stop: Stop) -> R<Vec<Piece>> {
    let p = n.degree();
    let knots = n.knots();
    let h: Vec<[f64; 4]> = n
        .control_points()
        .into_iter()
        .zip(n.weights())
        .map(|(q, w)| [q[0] * w, q[1] * w, q[2] * w, w])
        .collect();
    let (lo, hi, reversed) = if interval[0] <= interval[1] {
        (interval[0], interval[1], false)
    } else {
        (interval[1], interval[0], true)
    };
    if !(lo.is_finite() && hi.is_finite() && hi > lo) {
        return Err("曲線の定義域が空です。".into());
    }
    let mut breaks = vec![lo];
    for &k in knots {
        if k > lo && k < hi && breaks.last().is_some_and(|&b| k > b) {
            breaks.push(k);
        }
    }
    breaks.push(hi);
    if breaks.len() > limits::MAX_PIECES + 1 {
        return Err(
            "曲線のノットが多すぎます。「曲線を再構築」で制御点を減らしてください。".into(),
        );
    }
    let mut pieces = Vec::with_capacity(breaks.len());
    for w in breaks.windows(2) {
        stopped(stop)?;
        let &[a, b] = w else { continue };
        if b - a <= 0. {
            continue;
        }
        let mut bez = vec![[0f64; 4]; p + 1];
        for (j, hj) in h.iter().enumerate() {
            let Some(local) = knots.get(j..=j + p + 1) else {
                continue;
            };
            let (Some(&k0), Some(&k1)) = (local.first(), local.last()) else {
                continue;
            };
            if k1 <= a || k0 >= b {
                continue;
            }
            let c = basis_bezier(local, a, b)
                .map_err(|e| format!("曲線の分解に失敗しました（{e}）。"))?;
            for (slot, ck) in bez.iter_mut().zip(c) {
                for d in 0..4 {
                    slot[d] += ck * hj[d];
                }
            }
        }
        pieces.push(Piece { h: bez });
    }
    if reversed {
        pieces.reverse();
        for piece in &mut pieces {
            piece.h.reverse();
        }
    }
    Ok(pieces)
}

/// Exact Bézier decomposition of a NURBS of any degree over `interval`
/// (reversed when it runs backwards): Boehm insertion of every break to
/// multiplicity `degree` on the homogeneous control polygon, so each span's
/// `degree + 1` controls are its Bézier controls. [`nurbs_pieces`] is limited
/// to the spline kernel's degree; the curve-curve intersection uses this for
/// higher degrees instead of a polyline through the preview.
fn nurbs_pieces_by_insertion(n: &NurbsCurve, interval: [f64; 2], stop: Stop) -> R<Vec<Piece>> {
    let p = n.degree();
    let mut knots = n.knots().to_vec();
    let mut h: Vec<[f64; 4]> = n
        .control_points()
        .into_iter()
        .zip(n.weights())
        .map(|(q, w)| [q[0] * w, q[1] * w, q[2] * w, w])
        .collect();
    let (lo, hi, reversed) = if interval[0] <= interval[1] {
        (interval[0], interval[1], false)
    } else {
        (interval[1], interval[0], true)
    };
    let [start, end] = [knots[p], knots[h.len()]];
    if !(lo.is_finite() && hi.is_finite() && hi > lo && lo >= start && hi <= end) {
        return Err("曲線の定義域が空です。".into());
    }
    let mut breaks = vec![lo];
    breaks.extend(knots.iter().copied().filter(|&k| k > lo && k < hi));
    breaks.push(hi);
    breaks.dedup();
    if breaks.len() > limits::MAX_PIECES + 1 {
        return Err(
            "曲線のノットが多すぎます。「曲線を再構築」で制御点を減らしてください。".into(),
        );
    }
    for &t in &breaks {
        stopped(stop)?;
        while knots.iter().filter(|&&k| k == t).count() < p {
            // The non-empty span [knots[k], knots[k + 1]) holding `t`, or
            // the last one for the domain's end.
            let k = (p..h.len())
                .rev()
                .find(|&k| knots[k] < t || (knots[k] == t && t < end))
                .ok_or("曲線の分解に失敗しました。")?;
            let mut next = Vec::with_capacity(h.len() + 1);
            for i in 0..=h.len() {
                next.push(if i + p <= k {
                    h[i]
                } else if i > k {
                    h[i - 1]
                } else {
                    let alpha = (t - knots[i]) / (knots[i + p] - knots[i]);
                    std::array::from_fn(|d| h[i - 1][d] * (1. - alpha) + h[i][d] * alpha)
                });
            }
            h = next;
            knots.insert(k + 1, t);
        }
    }
    let mut pieces = Vec::with_capacity(breaks.len());
    for w in breaks.windows(2) {
        // The last knot index at the span's start; its `p + 1` controls end there.
        let k = knots
            .iter()
            .rposition(|&x| x == w[0])
            .filter(|&k| k >= p && k < h.len())
            .ok_or("曲線の分解に失敗しました。")?;
        pieces.push(Piece {
            h: h[k - p..=k].to_vec(),
        });
    }
    if reversed {
        pieces.reverse();
        for piece in &mut pieces {
            piece.h.reverse();
        }
    }
    Ok(pieces)
}

/// Points along a curve (every piece sampled by its degree), for paths, rails and fitting.
pub fn sample_curve(c: &Curve, per_piece: usize, stop: Stop) -> R<Vec<P3>> {
    let (pieces, closed) = curve_pieces(c, stop)?;
    let mut out: Vec<P3> = Vec::new();
    for piece in &pieces {
        let k = if piece.degree() <= 1 {
            1
        } else {
            per_piece.max(2) * piece.degree()
        };
        for i in 0..k {
            out.push(piece.point_at(i as f64 / k as f64));
        }
        if out.len() > limits::MAX_SAMPLES {
            return Err("曲線の点が多すぎます。「曲線を再構築」で単純にしてください。".into());
        }
    }
    if let Some(last) = pieces.last() {
        if closed {
            if let Some(&first) = out.first() {
                out.push(first);
            }
        } else {
            out.push(last.end());
        }
    }
    out.dedup_by(|a, b| dist(*a, *b) <= tol::ABS);
    Ok(out)
}

// ---------------------------------------------------------------------------------------------
// Planar profiles
// ---------------------------------------------------------------------------------------------

/// The plane of a set of points (Newell normal of the polygon, centroid origin), oriented along
/// `hint` when given. Fails when the points are not planar within [`tol::PLANAR`].
pub fn fit_plane(points: &[P3], hint: Option<P3>) -> R<Plane> {
    // Two points define a line, not a unique plane. With a hint normal they
    // still define the plane containing the line whose normal is the hint
    // projected perpendicular to it; without one, the collinear fallback below
    // still reports that no plane can be chosen.
    if points.len() < 2 {
        return Err("平面を決めるには 2 点以上が必要です。".into());
    }
    if points.iter().flatten().any(|v| !v.is_finite())
        || hint.is_some_and(|h| h.iter().any(|v| !v.is_finite()))
    {
        return Err("平面の点または方向に無効な数値があります。".into());
    }
    let c = scale(
        points.iter().fold([0.; 3], |s, p| add(s, *p)),
        1. / points.len() as f64,
    );
    let mut nrm = [0.; 3];
    for (i, a) in points.iter().enumerate() {
        let b = points.get((i + 1) % points.len()).copied().unwrap_or(*a);
        nrm = add(nrm, cross(sub(*a, c), sub(b, c)));
    }
    let size = points.iter().fold(0f64, |m, p| m.max(dist(*p, c)));
    if norm(nrm) <= (size * size) * 1e-12 {
        match hint {
            Some(h) if norm(h) > 0. => {
                // A straight profile: any plane through it that contains the hint direction.
                let along = points.iter().fold([0.; 3], |best, p| {
                    let d = sub(*p, c);
                    if norm(d) > norm(best) { d } else { best }
                });
                nrm = cross(along, cross(h, along));
                if norm(nrm) <= 1e-12 {
                    nrm = h;
                }
            }
            _ => return Err("曲線が一直線上にあり、平面を決められません。".into()),
        }
    }
    let mut n = scale(nrm, 1. / norm(nrm));
    if let Some(h) = hint
        && dot(n, h) < 0.
    {
        n = scale(n, -1.);
    }
    let worst = points
        .iter()
        .fold(0f64, |m, p| m.max(dot(sub(*p, c), n).abs()));
    let allowed = tol::PLANAR.max(size * 1e-7);
    if worst > allowed {
        return Err(format!(
            "断面曲線が平面上にありません（平面から最大 {worst:.4} mm 離れています）。平らな曲線を使ってください。"
        ));
    }
    Plane::from_normal(v3(c), v3(n)).ok_or_else(|| "断面の平面を作れませんでした。".to_string())
}

fn to2(plane: &Plane, p: P3) -> Vec2 {
    plane.to_local(v3(p))
}

/// Sketch segments of pieces on a plane, each starting exactly where the one before it ends.
pub fn pieces_to_segs(plane: &Plane, pieces: &[Piece], close: bool) -> R<Vec<Seg2>> {
    let mut raw: Vec<(Vec<Vec2>, Vec<f64>)> = Vec::with_capacity(pieces.len());
    for piece in pieces {
        let pts = piece.points();
        let p2: Vec<Vec2> = pts.iter().map(|(p, _)| to2(plane, *p)).collect();
        let w: Vec<f64> = pts.iter().map(|(_, w)| *w).collect();
        if p2.windows(2).all(|q| {
            q.first()
                .zip(q.get(1))
                .is_some_and(|(a, b)| a.dist(*b) <= tol::ABS)
        }) {
            continue;
        }
        raw.push((p2, w));
    }
    // Chain exactly: every start is the previous end, and a closed chain ends at its start.
    for i in 1..raw.len() {
        let prev_end = raw.get(i - 1).and_then(|(p, _)| p.last().copied());
        if let (Some(end), Some((p, _))) = (prev_end, raw.get_mut(i))
            && let Some(first) = p.first_mut()
        {
            *first = end;
        }
    }
    if close {
        let start = raw.first().and_then(|(p, _)| p.first().copied());
        let gap = match (start, raw.last().and_then(|(p, _)| p.last().copied())) {
            (Some(s), Some(e)) => s.dist(e),
            _ => 0.,
        };
        if gap > tol::CLOSE {
            return Err(format!(
                "断面曲線が閉じていません（端点の間が {gap:.4} mm 空いています）。閉じた曲線を使ってください。"
            ));
        }
        if let (Some(s), Some((p, _))) = (start, raw.last_mut())
            && let Some(last) = p.last_mut()
        {
            *last = s;
        }
    }
    let mut segs = Vec::with_capacity(raw.len());
    for (p, w) in raw {
        segs.extend(seg_of(&p, &w));
    }
    if segs.is_empty() {
        return Err("断面曲線に長さがありません。".into());
    }
    Ok(segs)
}

fn seg_of(p: &[Vec2], w: &[f64]) -> Vec<Seg2> {
    let deg = p.len().saturating_sub(1);
    let w0 = w.first().copied().unwrap_or(1.);
    let rational = w.iter().any(|x| (x / w0 - 1.).abs() > 1e-12);
    let at = |i: usize| p.get(i).copied().unwrap_or_default();
    match (deg, rational) {
        (1, _) => vec![Seg2::Line { a: at(0), b: at(1) }],
        (2, _) => {
            let (wa, wm, wb) = (
                w0,
                w.get(1).copied().unwrap_or(1.),
                w.get(2).copied().unwrap_or(1.),
            );
            let k = (wa * wb).sqrt();
            if k > 0. && wm > 0. {
                vec![Seg2::Conic {
                    a: at(0),
                    apex: at(1),
                    b: at(2),
                    w: wm / k,
                }]
            } else {
                vec![Seg2::Line { a: at(0), b: at(2) }]
            }
        }
        (3, false) => vec![Seg2::Cubic {
            p0: at(0),
            p1: at(1),
            p2: at(2),
            p3: at(3),
        }],
        (4..=9, false) if deg < MAX_BEZIER_CTRL => {
            let mut ctrl = [Vec2::default(); MAX_BEZIER_CTRL];
            for (slot, q) in ctrl.iter_mut().zip(p) {
                *slot = *q;
            }
            vec![Seg2::Bezier {
                n: deg as u8,
                p: ctrl,
            }]
        }
        _ => {
            // A rational piece above degree 2: followed by short lines (approximation).
            let piece = Piece {
                h: p.iter()
                    .zip(w)
                    .map(|(q, wi)| [q.x * wi, q.y * wi, 0., *wi])
                    .collect(),
            };
            let k = 8 * deg.max(1);
            let pts: Vec<Vec2> = (0..=k)
                .map(|i| {
                    let q = piece.point_at(i as f64 / k as f64);
                    Vec2::new(q[0], q[1])
                })
                .collect();
            let mut out = Vec::with_capacity(k);
            for i in 0..k {
                let a = if i == 0 {
                    at(0)
                } else {
                    pts.get(i).copied().unwrap_or_default()
                };
                let b = if i + 1 == k {
                    at(deg)
                } else {
                    pts.get(i + 1).copied().unwrap_or_default()
                };
                out.push(Seg2::Line { a, b });
            }
            out
        }
    }
}

/// A closed planar curve as a plane and a counter-clockwise loop on it.
pub fn profile(c: &Curve, hint: Option<P3>, stop: Stop) -> R<(Plane, Loop2)> {
    let (pieces, closed) = curve_pieces(c, stop)?;
    if !closed {
        return Err(
            "断面曲線が閉じていません。円・多角形など閉じた曲線を接続してください。".into(),
        );
    }
    let samples = sample_curve(c, 4, stop)?;
    let plane = fit_plane(&samples, hint)?;
    let segs = pieces_to_segs(&plane, &pieces, true)?;
    let lp = Loop2 { segs };
    Ok((
        plane,
        if lp.signed_area() < 0. {
            lp.reversed()
        } else {
            lp
        },
    ))
}

/// A planar curve projected onto a given plane (it must lie on it).
fn loop_on(plane: &Plane, c: &Curve, stop: Stop) -> R<Loop2> {
    let (pieces, closed) = curve_pieces(c, stop)?;
    if !closed {
        return Err("穴の曲線が閉じていません。".into());
    }
    for p in sample_curve(c, 2, stop)? {
        if plane.height(v3(p)).abs() > tol::PLANAR.max(1e-7 * norm(p)) {
            return Err("穴の曲線が外形と同じ平面にありません。".into());
        }
    }
    let lp = Loop2 {
        segs: pieces_to_segs(plane, &pieces, true)?,
    };
    Ok(if lp.signed_area() < 0. {
        lp.reversed()
    } else {
        lp
    })
}

// ---------------------------------------------------------------------------------------------
// Operations
// ---------------------------------------------------------------------------------------------

pub(crate) fn brep(body: Body, stop: Stop) -> R<BrepValue> {
    BrepValue::new(body, stop)
}

/// Tests native shell topology only, without tessellation or mass properties.
pub fn has_closed_brep_topology(body: &Body) -> bool {
    sk::boolean_checked::has_closed_native_shells(body)
}

/// Native topology is independent of a watertight faceted display.
pub(crate) fn require_brep_topology(what: &str, body: &Body, stop: Stop) -> R<()> {
    if !kernel(what, stop, || Ok(has_closed_brep_topology(body)))? {
        return Err(format!(
            "{what}: 閉じた精密 B-rep ではありません（開いたシェル、面方向、またはメッシュ形状）。"
        ));
    }
    Ok(())
}

fn require_closed_preview(what: &str, value: &BrepValue, stop: Stop) -> R<()> {
    stopped(stop)?;
    if !value.is_closed() {
        return Err(format!(
            "{what}: 結果のメッシュに開きまたは面方向の問題があるため、立体として返せません。"
        ));
    }
    let volume = mesh_volume(value.preview());
    if !volume.is_finite() || volume <= 0.0 {
        return Err(format!("{what}: 結果の体積または面方向が無効です。"));
    }
    stopped(stop)
}

pub(crate) fn require_closed_brep(what: &str, value: &BrepValue, stop: Stop) -> R<()> {
    require_brep_topology(what, value.body(), stop)?;
    require_closed_preview(what, value, stop)
}

/// Construct a solid result transactionally. Open sheets still use `brep`.
pub(crate) fn solid_result(what: &str, body: Body, stop: Stop) -> R<BrepValue> {
    require_brep_topology(what, &body, stop)?;
    let result = brep(body, stop)?;
    require_closed_preview(what, &result, stop)?;
    Ok(result)
}

/// Accept a solid-making operation only if its candidate has native closed shells.
/// The input body is never modified; no faceted substitute can satisfy this check.
pub(crate) fn brep_solid(what: &str, body: Body, stop: Stop) -> R<BrepValue> {
    let result = brep(body, stop)?;
    if !result.native_is_closed() {
        return Err(format!(
            "{what}: B-rep のシェルが閉じていません。入力の形は変わっていません。"
        ));
    }
    Ok(result)
}

pub(crate) fn first_body(what: &str, bodies: Vec<Body>, stop: Stop) -> R<BrepValue> {
    let mut iter = bodies.into_iter();
    let Some(first) = iter.next() else {
        return Err(format!(
            "{what}: 結果が空です。断面の大きさを確認してください。"
        ));
    };
    let mut acc = first;
    for b in iter {
        stopped(stop)?;
        acc = kernel(what, stop, || sk::boolean(&acc, &b, sk::BoolOp::Union))?
            .ok_or_else(|| format!("{what}: 複数の部分を結合できませんでした。"))?;
    }
    brep(acc, stop)
}

pub(crate) fn positive(what: &str, v: f64) -> R<f64> {
    if v.is_finite() && v > tol::ABS && v <= limits::MAX_COORDINATE {
        Ok(v)
    } else {
        Err(format!(
            "{what}は 0 より大きく {} 以下の値にしてください。",
            limits::MAX_COORDINATE
        ))
    }
}

/// Exact axis-aligned box centred on the XY origin, standing on Z = 0.
pub fn box_solid(w: f64, d: f64, h: f64, stop: Stop) -> R<BrepValue> {
    let (w, d, h) = (
        positive("幅", w)?,
        positive("奥行", d)?,
        positive("高さ", h)?,
    );
    let body = kernel("直方体", stop, || {
        sk::box_solid(
            Vec3::new(-w / 2., -d / 2., 0.),
            Vec3::new(w / 2., d / 2., h),
        )
    })?;
    brep(body, stop)
}

/// Exact cylinder with an arbitrary base point and axis.
pub fn cylinder(base: P3, axis: P3, radius: f64, height: f64, stop: Stop) -> R<BrepValue> {
    let (r, h) = (positive("半径", radius)?, positive("高さ", height)?);
    if !finite(base) || norm(axis) <= tol::ABS {
        return Err("円柱の基点または軸の向きが無効です。".into());
    }
    let body = kernel("円柱", stop, || sk::cylinder(v3(base), v3(axis), r, h))?;
    brep(body, stop)
}

/// Exact sphere.
pub fn sphere(center: P3, radius: f64, stop: Stop) -> R<BrepValue> {
    let r = positive("半径", radius)?;
    if !finite(center) {
        return Err("球の中心が無効です。".into());
    }
    let body = kernel("球", stop, || sk::sphere(v3(center), r))?;
    brep(body, stop)
}

/// Exact ring torus about the Z axis, with dimensions in millimetres.
pub fn torus(major: f64, minor: f64, stop: Stop) -> R<BrepValue> {
    stopped(stop)?;
    let (major, minor) = (positive("大半径", major)?, positive("小半径", minor)?);
    if major - minor <= tol::ABS || major + minor > limits::MAX_COORDINATE {
        return Err(
            "トーラスは大半径を小半径より十分大きくし、外半径を座標上限以下にしてください。".into(),
        );
    }
    // A hair-thin ring (ratio in the thousands) tessellates into enormous meshes and makes
    // later exact operations run for minutes.
    if major > minor * 1000. {
        return Err("トーラスの大半径は小半径の 1000 倍以下にしてください。".into());
    }
    let body = kernel("トーラス", stop, || sk::torus(Vec3::ZERO, major, minor))?;
    brep(body, stop)
}

/// Extrude a closed planar curve (with optional holes) by `height` along its plane normal
/// (the normal faces +Z where it can).
pub fn extrude(outer: &Curve, holes: &[&Curve], height: f64, stop: Stop) -> R<BrepValue> {
    if !height.is_finite() || height.abs() <= tol::ABS || height.abs() > limits::MAX_COORDINATE {
        return Err("押し出しの高さは 0 以外の有限な値にしてください。".into());
    }
    let (plane, lp) = profile(outer, Some([0., 0., 1.]), stop)?;
    let holes = holes
        .iter()
        .map(|h| loop_on(&plane, h, stop).map(|l| l.reversed()))
        .collect::<R<Vec<_>>>()?;
    let region = Region2 { outer: lp, holes };
    let (start, end) = if height > 0. {
        (0., height)
    } else {
        (height, 0.)
    };
    let bodies = kernel("押し出し", stop, || {
        sk::extrude(&plane, std::slice::from_ref(&region), start, end)
    })?;
    first_body("押し出し", bodies, stop)
}

/// Revolve a planar profile about an axis lying in its plane. An open profile is closed with
/// a straight line (a vase profile whose ends sit on the axis closes along the axis).
pub fn revolve(
    profile_curve: &Curve,
    axis_point: P3,
    axis_dir: P3,
    angle_deg: f64,
    stop: Stop,
) -> R<BrepValue> {
    if !finite(axis_point) || norm(axis_dir) <= tol::ABS {
        return Err("回転軸の点または向きが無効です。".into());
    }
    if !angle_deg.is_finite() || angle_deg.abs() <= 1e-6 || angle_deg.abs() > 360. {
        return Err("回転角度は 0 より大きく 360 以下にしてください。".into());
    }
    let (pieces, closed) = curve_pieces(profile_curve, stop)?;
    let mut samples = sample_curve(profile_curve, 4, stop)?;
    let dir = scale(axis_dir, 1. / norm(axis_dir));
    let length = samples
        .iter()
        .fold(1f64, |m, p| m.max(dist(*p, axis_point)));
    samples.push(axis_point);
    samples.push(add(axis_point, scale(dir, length)));
    let plane = fit_plane(&samples, None).map_err(|_| {
        "回転軸が断面曲線と同じ平面にありません。断面を軸を含む平面（例: XZ 平面）に描いてください。".to_string()
    })?;
    let mut pieces = pieces;
    if !closed {
        let (Some(first), Some(last)) = (
            pieces.first().map(Piece::start),
            pieces.last().map(Piece::end),
        ) else {
            return Err("断面曲線が空です。".into());
        };
        pieces.push(Piece::line(last, first));
    }
    let segs = pieces_to_segs(&plane, &pieces, true)?;
    let lp = Loop2 { segs };
    let lp = if lp.signed_area() < 0. {
        lp.reversed()
    } else {
        lp
    };
    let o2 = to2(&plane, axis_point);
    let d2 = to2(&plane, add(axis_point, dir)) - o2;
    let region = Region2 {
        outer: lp,
        holes: Vec::new(),
    };
    let bodies = kernel("回転体", stop, || {
        sk::revolve(
            &plane,
            std::slice::from_ref(&region),
            o2,
            d2,
            angle_deg.to_radians(),
        )
    })?;
    first_body("回転体", bodies, stop)
}

fn sections_of(curves: &[&Curve], stop: Stop) -> R<Vec<(Plane, Loop2)>> {
    if curves.len() < 2 {
        return Err("ロフトには 2 本以上の断面曲線が必要です。".into());
    }
    if curves.len() > limits::MAX_SECTIONS {
        return Err(format!(
            "断面が多すぎます（上限 {}）。",
            limits::MAX_SECTIONS
        ));
    }
    let centroid = |c: &Curve| -> R<P3> {
        let s = sample_curve(c, 2, stop)?;
        Ok(scale(
            s.iter().fold([0.; 3], |a, p| add(a, *p)),
            1. / s.len().max(1) as f64,
        ))
    };
    let (Some(first), Some(last)) = (curves.first(), curves.last()) else {
        return Err("断面がありません。".into());
    };
    let along = sub(centroid(last)?, centroid(first)?);
    let hint = if norm(along) > tol::ABS {
        along
    } else {
        [0., 0., 1.]
    };
    curves
        .iter()
        .map(|c| profile(c, Some(hint), stop))
        .collect()
}

/// Loft closed planar sections into a solid. Smooth (one B-spline wall through all sections,
/// capped with planar faces and sewn) when there are three or more sections and `smooth` is set;
/// otherwise the kernel's ruled solid loft.
pub fn loft(curves: &[&Curve], smooth: bool, stop: Stop) -> R<BrepValue> {
    let sections = sections_of(curves, stop)?;
    if smooth && sections.len() >= 3 {
        match smooth_loft(&sections, stop) {
            Ok(b) if b.is_closed() => return Ok(b),
            Ok(_) | Err(_) => {}
        }
    }
    let body = kernel("ロフト", stop, || sk::loft(&sections))?;
    brep(body, stop)
}

fn smooth_loft(sections: &[(Plane, Loop2)], stop: Stop) -> R<BrepValue> {
    let chains: Vec<(Plane, Vec<Seg2>)> =
        sections.iter().map(|(p, l)| (*p, l.segs.clone())).collect();
    let wall = kernel("ロフト", stop, || sk::loft_sheet(&chains))?;
    let (Some(first), Some(last)) = (sections.first(), sections.last()) else {
        return Err("断面がありません。".into());
    };
    let cap = |s: &(Plane, Loop2)| {
        let region = Region2 {
            outer: s.1.clone(),
            holes: Vec::new(),
        };
        kernel("ロフトの端面", stop, || {
            sk::patch_region(&s.0, &region)
        })
    };
    let (a, b) = (cap(first)?, cap(last)?);
    let solid = kernel("ロフトの縫い合わせ", stop, || {
        sk::stitch(&[&wall, &a, &b], tol::STITCH)
    })?;
    brep(solid, stop)
}

/// A smooth open surface lofted through sections (closed or open, planar).
pub fn loft_sheet(curves: &[&Curve], stop: Stop) -> R<BrepValue> {
    let chains = curves
        .iter()
        .map(|c| {
            let (pieces, closed) = curve_pieces(c, stop)?;
            let plane = fit_plane(&sample_curve(c, 4, stop)?, Some([0., 0., 1.]))?;
            Ok((plane, pieces_to_segs(&plane, &pieces, closed)?))
        })
        .collect::<R<Vec<_>>>()?;
    let body = kernel("ロフト（面）", stop, || sk::loft_sheet(&chains))?;
    brep(body, stop)
}

/// Sample only the Sweep1 rail more densely when the existing smooth sweep can use the
/// extra stations. Its rotation-minimising frame uses chord tangents, so coarse conic
/// chords bias both end frames and section positions. Keep degree-one pieces and the
/// legacy minimum density; do not change the sampler used by Sweep2 or other operations.
fn sample_sweep1_rail(rail: &Curve, stop: Stop) -> R<Vec<P3>> {
    stopped(stop)?;
    let (pieces, closed) = curve_pieces(rail, stop)?;
    // Match the existing smooth-path station budget (120 intervals). For complex rails
    // already above that budget, retain the former six samples per degree.
    const SMOOTH_INTERVALS: usize = 120;
    let lines = pieces.iter().filter(|p| p.degree() <= 1).count();
    let degrees: usize = pieces.iter().map(Piece::degree).filter(|&d| d > 1).sum();
    let density = SMOOTH_INTERVALS
        .saturating_sub(lines)
        .checked_div(degrees)
        .unwrap_or(6)
        .clamp(6, 60);
    let mut out = Vec::new();
    for piece in &pieces {
        stopped(stop)?;
        let degree = piece.degree();
        let k = if degree <= 1 { 1 } else { density * degree };
        for i in 0..k {
            out.push(piece.point_at(i as f64 / k as f64));
        }
        if out.len() > limits::MAX_SAMPLES {
            return Err("曲線の点が多すぎます。「曲線を再構築」で単純にしてください。".into());
        }
    }
    let end = if closed {
        out.first().copied()
    } else {
        pieces.last().map(Piece::end)
    };
    out.dedup_by(|a, b| dist(*a, *b) <= tol::ABS);
    if let Some(end) = end {
        // Preserve the exact rail endpoint even if its last sample is within tolerance.
        if out.len() > 1 && out.last().is_some_and(|p| dist(*p, end) <= tol::ABS) {
            if let Some(last) = out.last_mut() {
                *last = end;
            }
        } else if out.last().is_none_or(|p| dist(*p, end) > tol::ABS) {
            out.push(end);
        }
    }
    Ok(out)
}

/// Sweep a closed planar profile along a rail (Sweep1).
pub fn sweep1(profile_curve: &Curve, rail: &Curve, stop: Stop) -> R<BrepValue> {
    let path = sample_sweep1_rail(rail, stop)?;
    let tangent = match path.as_slice() {
        [a, b, ..] => sub(*b, *a),
        _ => return Err("レール曲線が短すぎます。".into()),
    };
    let (plane, lp) = profile(profile_curve, Some(tangent), stop)?;
    // Parallel transport along a planar rail keeps a parallel profile in its
    // original plane, so there is no volume to sweep.
    let start = path[0];
    let normal = plane.normal();
    if path
        .iter()
        .skip(1)
        .all(|point| normal.dot(v3(sub(*point, start))).abs() <= tol::ABS)
    {
        return Err("断面とレールが平行な平面にあり、立体を作れません。レールが断面を抜ける向きに変えてください。".into());
    }
    let region = Region2 {
        outer: lp,
        holes: Vec::new(),
    };
    let path3: Vec<Vec3> = path.iter().map(|p| v3(*p)).collect();
    let body = kernel("スイープ", stop, || {
        sk::sweep_path(&plane, &region, &path3)
    })?;
    brep(body, stop)
}

/// A rail has exactly one end at the supplied section endpoint.
fn sweep2_direction(points: &[P3], endpoint: P3) -> Option<bool> {
    let first = dist(*points.first()?, endpoint) <= tol::ABS;
    let last = dist(*points.last()?, endpoint) <= tol::ABS;
    match (first, last) {
        (true, false) => Some(false),
        (false, true) => Some(true),
        _ => None,
    }
}

/// Keep the legacy closed-section convention, but correct an unambiguously
/// backwards rail whose other end lies on the starting section plane.
fn sweep2_orient_to_plane(points: &mut [P3], plane: &Plane) {
    if let (Some(first), Some(last)) = (points.first(), points.last())
        && plane.height(v3(*first)).abs() > tol::ABS
        && plane.height(v3(*last)).abs() <= tol::ABS
    {
        points.reverse();
    }
}

/// Sweep an open planar section between two rails, or a legacy closed profile
/// along a path with a second guide. The existing kernel fits sampled rails.
pub fn sweep2(profile_curve: &Curve, rail: &Curve, rail2: &Curve, stop: Stop) -> R<BrepValue> {
    let mut path = sample_curve(rail, 6, stop)?;
    let mut second = sample_curve(rail2, 6, stop)?;
    if path.len() < 2 || second.len() < 2 {
        return Err("レール曲線が短すぎます。".into());
    }
    let (pieces, closed) = curve_pieces(profile_curve, stop)?;
    let mut samples = sample_curve(profile_curve, 4, stop)?;
    if closed {
        let plane = fit_plane(&samples, Some(sub(path[1], path[0])))?;
        sweep2_orient_to_plane(&mut path, &plane);
        sweep2_orient_to_plane(&mut second, &plane);
    } else {
        let (Some(first), Some(last)) = (pieces.first(), pieces.last()) else {
            return Err("断面曲線が空です。".into());
        };
        let (a, b) = (first.start(), last.end());
        let direct = sweep2_direction(&path, a).zip(sweep2_direction(&second, b));
        let swapped = sweep2_direction(&path, b).zip(sweep2_direction(&second, a));
        let (reverse_path, reverse_second) = match (direct, swapped) {
            (Some(pair), None) | (None, Some(pair)) => pair,
            _ => return Err("断面の両端を別々のレールの端点に一致させてください。".into()),
        };
        if reverse_path {
            path.reverse();
        }
        if reverse_second {
            second.reverse();
        }

        // The guide kernel intersects planes normal to the primary path.
        // Refuse unmatched terminal stations instead of silently using an
        // interior point of the guide or projecting away a section endpoint.
        let n = path.len();
        let m = second.len();
        for (p, q, t) in [
            (path[0], second[0], sub(path[1], path[0])),
            (path[n - 1], second[m - 1], sub(path[n - 1], path[n - 2])),
        ] {
            if dot(sub(q, p), t).abs() > tol::PLANAR * norm(t) {
                return Err("レールの端点が経路に直交する同じ断面上にありません。".into());
            }
        }
        // A two-point line is a valid section; fit_plane needs three samples.
        // Its straight-section fallback uses the initial path direction.
        if let [a, b] = samples.as_slice() {
            samples.insert(1, scale(add(*a, *b), 0.5));
        }
    }

    let tangent = sub(path[1], path[0]);
    let path3: Vec<Vec3> = path.into_iter().map(v3).collect();
    let ctl = sk::SweepControl {
        rails: vec![second.into_iter().map(v3).collect()],
        ..Default::default()
    };
    let body = if closed {
        let (plane, lp) = profile(profile_curve, Some(tangent), stop)?;
        let region = Region2 {
            outer: lp,
            holes: Vec::new(),
        };
        kernel("2 レールスイープ", stop, || {
            sk::sweep_path_with(&plane, &region, &path3, &ctl)
        })?
    } else {
        let plane = fit_plane(&samples, Some(tangent))?;
        let segs = pieces_to_segs(&plane, &pieces, false)?;
        kernel("2 レールスイープ（面）", stop, || {
            sk::sweep_sheet_points_with(&plane, &[segs], &path3, &ctl)
        })?
    };
    brep(body, stop)
}

/// A B-spline surface through a network of curves (Gordon / Coons / loft).
pub fn network_surface(u: &[&Curve], v: &[&Curve], stop: Stop) -> R<BrepValue> {
    if u.len() < 2 && v.len() < 2 {
        return Err("曲線ネットワークには、どちらかの向きに 2 本以上の曲線が必要です。".into());
    }
    let make = |list: &[&Curve], name: &str| -> R<Vec<sk::BoundaryCurve<'static>>> {
        list.iter()
            .enumerate()
            .map(|(i, c)| {
                Ok(sk::BoundaryCurve {
                    label: format!("{name}{}", i + 1),
                    source: sk::CurveSource::Points(
                        sample_curve(c, 6, stop)?.into_iter().map(v3).collect(),
                    ),
                    continuity: sk::Continuity::G0,
                })
            })
            .collect()
    };
    let (uc, vc) = (make(u, "U")?, make(v, "V")?);
    let body = kernel("ネットワーク曲面", stop, || {
        sk::boundary_surface(&uc, &vc)
    })?;
    brep(body, stop)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bool {
    Union,
    Difference,
    Intersection,
}

/// Exact solid boolean.
pub fn boolean(a: &BrepValue, b: &BrepValue, op: Bool, stop: Stop) -> R<BrepValue> {
    boolean_with_native_preview_policy(a, b, op, true, stop)
}

fn boolean_with_native_preview_policy(
    a: &BrepValue,
    b: &BrepValue,
    op: Bool,
    reuse_unchanged_cut: bool,
    stop: Stop,
) -> R<BrepValue> {
    let (what, kop) = match op {
        Bool::Union => ("和（ブーリアン）", sk::BoolOp::Union),
        Bool::Difference => ("差（ブーリアン）", sk::BoolOp::Cut),
        Bool::Intersection => ("積（ブーリアン）", sk::BoolOp::Intersect),
    };
    require_closed_brep(what, a, stop)?;
    require_closed_brep(what, b, stop)?;
    match kernel(what, stop, || sk::boolean(a.body(), b.body(), kop))? {
        Some(body) => {
            require_brep_topology(what, &body, stop)?;
            let display = (reuse_unchanged_cut
                && op == Bool::Difference
                && a.is_closed()
                && a.native_is_closed()
                && !a.recovered_boolean_preview
                && body.shares_plain_native_display_source(a.body())
                && body.history().is_some_and(|h| h.operands == 2))
            .then(|| a.preview());
            // Reuse only the display. Do not substitute the stock for the solver's body:
            // the result carries the current operation's face/edge ancestry.
            let mut result = BrepValue::new_with_display(body, display, stop)?;
            if !result.is_closed() {
                // The kernel may produce a valid B-rep whose trimmed faces leave gaps in
                // the mesh, for example at the tangencies of two equal crossing cylinders.
                // Keep the original body for STEP, measurement and subsequent operations.
                let preview =
                    faceted_boolean_preview(a.body(), b.body(), result.body(), kop, stop)?;
                result.preview = Arc::new(preview);
                result.closed = true;
                result.recovered_boolean_preview = true;
            }
            require_closed_preview(what, &result, stop)?;
            Ok(result)
        }
        None => Err(format!(
            "{what}: 結果が空です。2 つの立体が重なっているか確認してください。"
        )),
    }
}

fn faceted_boolean_preview(
    a: &Body,
    b: &Body,
    result: &Body,
    op: sk::BoolOp,
    stop: Stop,
) -> R<Mesh> {
    let chord = tol::body_chord(result);
    let a = a.keeping_meshes();
    let (target, tool) = kernel("ブーリアンの表示メッシュ", stop, || {
        Ok((a.tessellate(chord)?, b.tessellate(chord)?))
    })?;
    if target.triangles.len().saturating_add(tool.triangles.len())
        > limits::MAX_FACETED_BOOLEAN_TRIANGLES
    {
        return planned_native_boolean_preview(result, chord, stop)?
            .ok_or_else(|| "ブーリアンの表示メッシュが大きすぎます。".into());
    }
    for (body, mesh) in [(&a, &target), (b, &tool)] {
        if !is_watertight(&weld_tessellation(mesh, body.size(), stop)?) {
            return Err("入力の表示メッシュが閉じていません。".into());
        }
    }
    let Some(faceted) = kernel("ブーリアンの表示メッシュ", stop, || {
        sk::faceted_boolean(&a, &tool, op, chord)
    })?
    else {
        if op == sk::BoolOp::Intersect
            && let Some(preview) = tiny_far_intersection_preview(result, chord, stop)?
        {
            return Ok(preview);
        }
        return Err("ブーリアンの表示メッシュが空です。".into());
    };
    let raw = kernel("メッシュ化", stop, || faceted.tessellate(chord))?;
    let bounds = raw.bounds();
    let mesh = weld_tessellation(&raw, result.size(), stop)?;
    if !is_watertight(&mesh) {
        return Err("ブーリアンの表示メッシュが閉じていません。".into());
    }
    let volume = crate::mesh_fabrication::signed_volume(&mesh, stop)?;
    let exact = kernel("体積", stop, || sk::measure_mass(result))?;
    if !exact.volume.is_finite()
        || volume <= 0.0
        || (volume - exact.volume).abs() > exact.volume * tol::BOOLEAN_PREVIEW_VOLUME_ERROR
        || bounds
            .min
            .dist(exact.bbox.min)
            .max(bounds.max.dist(exact.bbox.max))
            > chord * 4.0
    {
        return Err("表示メッシュがブーリアンの形状と一致しません。".into());
    }
    Ok(mesh)
}

/// Re-tessellate a very thin, distant, five-face native intersection in
/// a local frame if the separate faceted intersection returned no surface.
/// Only the display mesh is placed back; the world B-rep is never replaced.
fn tiny_far_intersection_preview(result: &Body, chord: f64, stop: Stop) -> R<Option<Mesh>> {
    let bounds = result.outline_bounds();
    let span = bounds.max - bounds.min;
    let origin = bounds.min + span * 0.5;
    let mut dimensions = [span.x, span.y, span.z];
    dimensions.sort_by(f64::total_cmp);
    if result.is_mesh()
        || result.face_count() != 5
        || result.shell_count() != 1
        || !origin.is_finite()
        || !dimensions.iter().all(|v| *v > 0. && v.is_finite())
        || dimensions[1] >= chord
        || origin.len() <= 64. * result.size()
    {
        return Ok(None);
    }
    let centered = match kernel("ブーリアンの表示メッシュ", stop, || {
        sk::transform(result, -origin, Vec3::ZERO, Vec3::Z, 0.)
    }) {
        Ok(body) => body,
        Err(e) if e == STOPPED => return Err(e),
        Err(_) => return Ok(None),
    };
    let detail = chord.min(dimensions[0] / 4.);
    let Some(mut mesh) = planned_native_boolean_preview(&centered, detail, stop)? else {
        return Ok(None);
    };
    for vertex in &mut mesh.vertices {
        let moved = Vec3::new(vertex[0], vertex[1], vertex[2]) + origin;
        if !moved.is_finite() {
            return Ok(None);
        }
        *vertex = [moved.x, moved.y, moved.z];
    }
    let actual: solidcraft_geom::Aabb3 = mesh
        .triangles
        .iter()
        .flatten()
        .map(|&index| {
            let [x, y, z] = mesh.vertices[index as usize];
            Vec3::new(x, y, z)
        })
        .collect();
    let volume = crate::mesh_fabrication::signed_volume(&mesh, stop)?;
    let expected = kernel("体積", stop, || sk::measure_mass(result))?.volume;
    let keep = is_watertight(&mesh)
        && volume > 0.
        && expected.is_finite()
        && expected > 0.
        && (volume - expected).abs() <= expected * tol::BOOLEAN_PREVIEW_VOLUME_ERROR
        && actual.min.dist(bounds.min).max(actual.max.dist(bounds.max)) <= detail * 4.;
    stopped(stop)?;
    Ok(keep.then_some(mesh))
}

/// Recover the display of a small native result when a separate faceted Boolean
/// would exceed its input budget. This is a new mesh of the same trimmed faces,
/// not a gap fill and not an increase to the faceted-Boolean budget.
fn planned_native_boolean_preview(
    result: &Body,
    original_chord: f64,
    stop: Stop,
) -> R<Option<Mesh>> {
    const MAX_PLAN_FACES: usize = 16;
    const MAX_PLAN_TRIANGLES: usize = 24_576;
    const MAX_PLAN_VERTICES: usize = 32_768;
    stopped(stop)?;
    let face_count = result.face_count();
    if !(1..=MAX_PLAN_FACES).contains(&face_count)
        || !sk::boolean_checked::has_closed_native_shells(result)
    {
        return Ok(None);
    }
    let plan = match kernel("ブーリアンの表示メッシュ", stop, || {
        result.display_plan_without_fills(original_chord / 8.)
    }) {
        Ok(plan) => plan,
        Err(e) if e == STOPPED => return Err(e),
        Err(_) => return Ok(None),
    };
    let triangles = plan.faces.iter().map(|f| f.triangles.len()).sum::<usize>();
    let edges = plan.edges.iter().map(Vec::len).sum::<usize>();
    if plan.faces.len() != face_count
        || !(1..=MAX_PLAN_TRIANGLES).contains(&triangles)
        || plan.vertex_count().saturating_add(edges) > MAX_PLAN_VERTICES
        || plan.faces.iter().any(|f| f.triangles.is_empty())
    {
        return Ok(None);
    }
    let raw = kernel("ブーリアンの表示メッシュ", stop, || {
        Ok(plan.evaluate())
    })?;
    if raw.triangles.len() != triangles {
        return Ok(None);
    }
    let mesh = weld_tessellation(&raw, result.size(), stop)?;
    if !is_watertight(&mesh) {
        return Ok(None);
    }
    let bounds: solidcraft_geom::Aabb3 = mesh
        .triangles
        .iter()
        .flatten()
        .map(|&id| {
            let [x, y, z] = mesh.vertices[id as usize];
            Vec3::new(x, y, z)
        })
        .collect();
    let volume = crate::mesh_fabrication::signed_volume(&mesh, stop)?;
    let exact = kernel("体積", stop, || sk::measure_mass(result))?;
    let keep = exact.volume.is_finite()
        && volume > 0.0
        && (volume - exact.volume).abs() <= exact.volume * tol::BOOLEAN_PREVIEW_VOLUME_ERROR
        && bounds
            .min
            .dist(exact.bbox.min)
            .max(bounds.max.dist(exact.bbox.max))
            <= original_chord * 4.0;
    stopped(stop)?;
    Ok(keep.then_some(mesh))
}

/// Edge pick points: every edge, or the listed edge numbers.
pub(crate) fn edge_picks(b: &BrepValue, only: &[usize], stop: Stop) -> R<Vec<Vec3>> {
    let edges = kernel("稜線の取得", stop, || {
        b.body().edges(tol::body_chord(b.body()))
    })?;
    if only.is_empty() {
        return Ok(edges.iter().map(|e| e.mid).collect());
    }
    only.iter()
        .map(|&i| {
            edges.get(i).map(|e| e.mid).ok_or_else(|| {
                format!(
                    "稜線番号 {i} はありません（0〜{} を指定してください）。",
                    edges.len().saturating_sub(1)
                )
            })
        })
        .collect()
}

/// Constant-radius fillet of all edges (or the listed ones).
pub fn fillet(b: &BrepValue, radius: f64, only: &[usize], stop: Stop) -> R<BrepValue> {
    let r = positive("フィレット半径", radius)?;
    require_closed_brep("フィレット", b, stop)?;
    let picks = edge_picks(b, only, stop)?;
    let body = kernel("フィレット", stop, || sk::fillet(b.body(), &picks, r))?;
    solid_result("フィレット", body, stop)
}

/// Equal-distance chamfer of all edges (or the listed ones).
pub fn chamfer(b: &BrepValue, distance: f64, only: &[usize], stop: Stop) -> R<BrepValue> {
    let d = positive("面取り距離", distance)?;
    require_closed_brep("面取り", b, stop)?;
    let picks = edge_picks(b, only, stop)?;
    let body = kernel("面取り", stop, || sk::chamfer(b.body(), &picks, d))?;
    solid_result("面取り", body, stop)
}

/// Hollow a solid, removing the given native face or the highest face. Positive thickness
/// is inward; negative is outward and requires an opening. The legacy no-opening request
/// is delegated unchanged to the inward kernel path.
pub fn shell(b: &BrepValue, thickness: f64, open: Option<usize>, stop: Stop) -> R<BrepValue> {
    stopped(stop)?;
    if !b.native_is_closed() {
        return Err("シェル: 閉じた B-rep 立体を指定してください。".into());
    }
    let t = positive("厚みの絶対値", thickness.abs())?;
    require_closed_brep("シェル", b, stop)?;
    let faces = kernel("面の取得", stop, || {
        b.body().faces(tol::body_chord(b.body()))
    })?;
    let selected = match open {
        Some(usize::MAX) => Some(
            faces
                .iter()
                .filter(|f| f.area.is_finite() && f.area > 0.0)
                .max_by(|x, y| x.centroid.z.total_cmp(&y.centroid.z))
                .ok_or("シェル: 開ける上面を特定できません。")?
                .index,
        ),
        Some(i) if i >= b.face_count() => {
            return Err(format!(
                "シェル: 面番号 {i} はありません（0〜{} を指定してください）。",
                b.face_count().saturating_sub(1)
            ));
        }
        other => other,
    };
    if thickness < 0.0 {
        let face = selected.ok_or("シェル: 外向きの厚みには開ける面を指定してください。")?;
        return crate::kernel_ops::shell_faces(b, thickness, &[face], stop);
    }
    if let Some(face) = selected {
        if b.face_count() == 1 {
            return Err("シェル: 少なくとも1面を残してください。".into());
        }
        match kernel("シェル", stop, || {
            sk::shell_convex_by_face_indices(b.body(), &[face], t)
        }) {
            Ok(body) => return crate::kernel_ops::shell_checked_result("シェル", body, stop),
            Err(e) if e == STOPPED => return Err(e),
            Err(e)
                if e.contains("bodies with curved faces")
                    || e.contains("shell and draft of non-convex bodies") =>
            {
                // Retain the existing non-convex/curved inward kernel path.
            }
            Err(e) if e.contains("selected opening is too narrow for the requested thickness") => {
                return Err(
                    "シェル: この厚みでは指定した面に開口が残りません。厚みを減らしてください。"
                        .into(),
                );
            }
            Err(e) => return Err(e),
        }
    }
    let open_at: Vec<Vec3> = match selected {
        None => Vec::new(),
        Some(i) => vec![
            faces
                .get(i)
                .filter(|f| f.area.is_finite() && f.area > 0.0)
                .map(|f| f.centroid)
                .ok_or_else(|| format!("シェル: 面番号 {i} の位置を確認できません。"))?,
        ],
    };
    match kernel("シェル", stop, || sk::shell(b.body(), &open_at, t)) {
        Ok(body) => crate::kernel_ops::shell_checked_result("シェル", body, stop),
        Err(e) if e == STOPPED => Err(e),
        Err(planar) => {
            // Curved solids: take the open face away and thicken the rest inward.
            let face = match selected {
                Some(i) => i,
                None => {
                    return Err(format!(
                        "{planar}（閉じたままの中空化は平面の凸形状だけに対応しています。開ける面を選んでください。）"
                    ));
                }
            };
            crate::kernel_ops::shell_curved(b, t, face, stop).map_err(|curved| {
                if curved == STOPPED {
                    curved
                } else {
                    format!("{curved}（平面の方法でも失敗しました: {planar}）")
                }
            })
        }
    }
}

/// Close the open boundary loops of a surface body with fill faces and sew it into a solid.
pub fn cap_holes(b: &BrepValue, stop: Stop) -> R<BrepValue> {
    if b.is_closed() {
        return Ok(b.clone());
    }
    let mesh = b.preview();
    let open = boundary_edges(mesh);
    if open.is_empty() {
        return Err("ふさぐ穴が見つかりません。".into());
    }
    // Group the open mesh edges into loops (connected components).
    let mut parent: HashMap<u32, u32> = HashMap::new();
    fn find(parent: &mut HashMap<u32, u32>, x: u32) -> u32 {
        let mut r = x;
        let mut guard = 0;
        while let Some(&p) = parent.get(&r) {
            if p == r || guard > 1_000_000 {
                break;
            }
            r = p;
            guard += 1;
        }
        parent.insert(x, r);
        r
    }
    for &(a, c) in &open {
        parent.entry(a).or_insert(a);
        parent.entry(c).or_insert(c);
        let (ra, rc) = (find(&mut parent, a), find(&mut parent, c));
        if ra != rc {
            parent.insert(ra, rc);
        }
    }
    let mut loops: HashMap<u32, Vec<(P3, P3)>> = HashMap::new();
    for &(a, c) in &open {
        let root = find(&mut parent, a);
        if let (Some(&pa), Some(&pc)) =
            (mesh.vertices.get(a as usize), mesh.vertices.get(c as usize))
        {
            loops.entry(root).or_default().push((pa, pc));
        }
    }
    let chord = tol::body_chord(b.body());
    let edges = kernel("稜線の取得", stop, || b.body().edges(chord))?;
    let near = chord * 4. + tol::ABS;
    let mut caps: Vec<Body> = Vec::new();
    let mut keys: Vec<_> = loops.keys().copied().collect();
    keys.sort_unstable();
    for key in keys {
        stopped(stop)?;
        let Some(segments) = loops.get(&key) else {
            continue;
        };
        let picks: Vec<Vec3> = edges
            .iter()
            .filter(|e| {
                let m = p3(e.mid);
                segments
                    .iter()
                    .any(|(a, c)| point_segment_distance(m, *a, *c) <= near)
            })
            .map(|e| e.mid)
            .collect();
        if picks.is_empty() {
            return Err("穴のふちの稜線が見つかりませんでした。面の形を確認してください。".into());
        }
        caps.push(kernel("穴をふさぐ", stop, || {
            sk::patch_edges(b.body(), &picks)
        })?);
    }
    let mut all: Vec<&Body> = vec![b.body()];
    all.extend(caps.iter());
    let solid = kernel("縫い合わせ", stop, || sk::stitch(&all, tol::STITCH))?;
    brep(solid, stop)
}

fn point_segment_distance(p: P3, a: P3, b: P3) -> f64 {
    let ab = sub(b, a);
    let l2 = dot(ab, ab);
    let t = if l2 > 0. {
        (dot(sub(p, a), ab) / l2).clamp(0., 1.)
    } else {
        0.
    };
    dist(p, add(a, scale(ab, t)))
}

/// Error-free TwoSum: the residual must be zero before reusing a preview.
/// Rounded coordinates could otherwise collapse an edge even with the same indices.
fn exact_preview_coordinate(value: f64, offset: f64) -> Option<f64> {
    let sum = value + offset;
    let part = sum - value;
    let residual = (value - (sum - part)) + (offset - part);
    (sum.is_finite() && sum.abs() <= limits::MAX_COORDINATE && residual == 0.).then_some(sum)
}

fn move_recovered_preview(preview: &Mesh, d: P3, stop: Stop) -> R<Option<Mesh>> {
    stopped(stop)?;
    let mut vertices = Vec::with_capacity(preview.vertices.len());
    for (i, &[x, y, z]) in preview.vertices.iter().enumerate() {
        if i % 1024 == 0 {
            stopped(stop)?;
        }
        let (Some(x), Some(y), Some(z)) = (
            exact_preview_coordinate(x, d[0]),
            exact_preview_coordinate(y, d[1]),
            exact_preview_coordinate(z, d[2]),
        ) else {
            return Ok(None);
        };
        vertices.push([x, y, z]);
    }
    let moved = Mesh {
        vertices,
        triangles: preview.triangles.clone(),
    };
    if !is_watertight(&moved) {
        return Ok(None);
    }
    let volume = crate::mesh_fabrication::signed_volume(&moved, stop);
    stopped(stop)?;
    Ok(volume
        .is_ok_and(|value| value.is_finite() && value > 0.)
        .then_some(moved))
}

/// Move a body.
pub fn translate(b: &BrepValue, d: P3, stop: Stop) -> R<BrepValue> {
    if !finite(d) {
        return Err("移動量が無効です。".into());
    }
    let body = kernel("移動", stop, || {
        sk::transform(b.body(), v3(d), Vec3::ZERO, Vec3::Z, 0.)
    })?;
    let mut moved = brep(body, stop)?;
    // Prefer the fresh native tessellation. If it has gaps, reuse only a
    // previously checked Boolean fallback, under exact rigid translation.
    // The new native body, its topology, and its analytic data stay intact.
    if b.recovered_boolean_preview
        && b.is_closed()
        && b.native_is_closed()
        && moved.native_is_closed()
        && !moved.is_closed()
        && let Some(preview) = move_recovered_preview(b.preview(), d, stop)?
    {
        moved.preview = Arc::new(preview);
        moved.closed = true;
        moved.recovered_boolean_preview = true;
    }
    Ok(moved)
}

#[cfg(test)]
mod recovered_boolean_motion_tests {
    use super::*;

    #[test]
    fn recentering_is_exact_but_a_rounded_move_is_refused() {
        let x = 65_536.;
        assert_eq!(exact_preview_coordinate(x + 0.25, -x), Some(0.25));
        assert_eq!(exact_preview_coordinate(x - 0.25, -x), Some(-0.25));
        assert_eq!(exact_preview_coordinate(0.25, x), Some(x + 0.25));
        assert_eq!(exact_preview_coordinate(2_f64.powi(-40), x), None);
        assert_eq!(exact_preview_coordinate(x, f64::INFINITY), None);
    }
}

// ---------------------------------------------------------------------------------------------
// STEP
// ---------------------------------------------------------------------------------------------

/// Check the complete exchange before starting expensive preview generation or writing.
fn check_exchange_faces(faces: impl ExactSizeIterator<Item = usize>, stop: Stop) -> R<()> {
    stopped(stop)?;
    if faces.len() > limits::MAX_EXCHANGE_BODIES {
        return Err(format!(
            "交換ファイルの形状数が多すぎます（上限 {}）。",
            limits::MAX_EXCHANGE_BODIES
        ));
    }
    let mut total = 0usize;
    for count in faces {
        stopped(stop)?;
        total = total.saturating_add(count);
        if total > limits::MAX_EXCHANGE_FACES {
            return Err(format!(
                "交換ファイルの面数が多すぎます（上限 {}）。",
                limits::MAX_EXCHANGE_FACES
            ));
        }
    }
    Ok(())
}

/// Bound the retained preview buffers across all imported bodies.
#[derive(Default)]
struct ExchangePreviewBudget {
    triangles: usize,
    vertices: usize,
}

impl ExchangePreviewBudget {
    fn add(&mut self, triangles: usize, vertices: usize) -> R<()> {
        let triangles = self.triangles.saturating_add(triangles);
        let vertices = self.vertices.saturating_add(vertices);
        if triangles > limits::MAX_EXCHANGE_TRIANGLES || vertices > limits::MAX_EXCHANGE_VERTICES {
            return Err(
                "交換ファイルの表示メッシュが大きすぎます。ファイルを分割してください。".into(),
            );
        }
        self.triangles = triangles;
        self.vertices = vertices;
        Ok(())
    }
}

fn finish_exchange_import(bodies: Vec<Body>, stop: Stop) -> R<Vec<BrepValue>> {
    check_exchange_faces(bodies.iter().map(Body::face_count), stop)?;
    let mut result = Vec::with_capacity(bodies.len());
    let mut budget = ExchangePreviewBudget::default();
    for body in bodies {
        stopped(stop)?;
        let value = brep(body, stop)?;
        budget.add(
            value.preview().triangles.len(),
            value.preview().vertices.len(),
        )?;
        result.push(value);
    }
    stopped(stop)?;
    Ok(result)
}

/// STEP AP242 text for the bodies (one part).
pub fn step_export(bodies: &[&BrepValue], stop: Stop) -> R<String> {
    if bodies.is_empty() {
        return Err("書き出す B-rep がありません。".into());
    }
    check_exchange_faces(bodies.iter().map(|b| b.face_count()), stop)?;
    let refs: Vec<&Body> = bodies.iter().map(|b| b.body()).collect();
    let text = kernel("STEP 書き出し", stop, || {
        sk::step_export(&refs, "NODES")
    })?;
    if text.len() > limits::MAX_STEP_BYTES {
        return Err("STEP が大きすぎます。".into());
    }
    Ok(text)
}

/// IGES 5.3 text for the bodies (through SolidCraft's STEP → IGES writer).
pub fn iges_export(bodies: &[&BrepValue], stop: Stop) -> R<String> {
    if bodies.is_empty() {
        return Err("書き出す B-rep がありません。".into());
    }
    check_exchange_faces(bodies.iter().map(|b| b.face_count()), stop)?;
    let list: Vec<sk::ExportBody> = bodies
        .iter()
        .enumerate()
        .map(|(i, b)| sk::ExportBody {
            name: format!("Body{}", i + 1),
            body: b.body(),
            color: b.body().color(),
        })
        .collect();
    let header = sk::StepHeader {
        file_name: "NODES".into(),
        time_stamp: String::new(),
        author: String::new(),
        organization: String::new(),
        description: "NODES model".into(),
    };
    let text = kernel("IGES 書き出し", stop, || {
        sk::iges_export_bodies(&list, &header)
    })?;
    if text.len() > limits::MAX_STEP_BYTES {
        return Err("IGES が大きすぎます。".into());
    }
    Ok(text)
}

// The kernel also supports best-effort import for inspection. NODES' exact CAD node
// must instead fail closed when the importer reports discarded geometry or repairs.
// Do not return any of the successfully read bodies if another one was lost.
const STEP_UNIT_CONFLICT: &str = "conflicting STEP length and angle units";

// step_in emits these diagnostics with numeric entity IDs. Do not search the
// entire string: other warnings can quote user-supplied product or solid names.
fn step_unit_conflict_warning(warning: &str) -> bool {
    let count = |text: &str| {
        if text.is_empty() || !text.bytes().all(|x| x.is_ascii_digit()) {
            return None;
        }
        text.parse::<u64>().ok()
    };
    let warning = warning
        .rsplit_once(" (×")
        .and_then(|(w, n)| (count(n.strip_suffix(')')?)? > 1).then_some(w))
        .unwrap_or(warning);
    for (prefix, suffix) in [
        ("representation #", ""),
        ("mapped item #", ""),
        ("component placement #", " (placed at the origin)"),
    ] {
        let Some((id, detail)) = warning
            .strip_prefix(prefix)
            .and_then(|rest| rest.split_once(": "))
        else {
            continue;
        };
        if count(id).is_some()
            && detail.strip_suffix(suffix).is_some_and(|detail| {
                detail
                    .strip_prefix(STEP_UNIT_CONFLICT)
                    .is_some_and(|rest| matches!(rest, "" | " in geometry uncertainty"))
            })
        {
            return true;
        }
    }
    false
}

fn step_units_guidance(detail: &str) -> String {
    format!(
        "STEPの単位指定が矛盾しています。元のCADで長さ・角度の単位と許容差を確認し、STEPを書き出し直してください。形状は読み込んでいません。詳細: {detail}"
    )
}

fn step_read_error(error: KernelError) -> String {
    match error {
        KernelError::Failed(detail)
            if detail
                .strip_prefix("STEP import: no bodies (")
                .and_then(|warning| warning.strip_suffix(')'))
                .is_some_and(step_unit_conflict_warning) =>
        {
            step_units_guidance(&detail)
        }
        other => kernel_error("STEP 読み込み", other),
    }
}

fn require_complete_exchange(import: &sk::StepImport, format: &str, stop: Stop) -> R<()> {
    stopped(stop)?;
    if !import.warnings.is_empty() {
        let details = import.warnings.iter().take(8).cloned().collect::<Vec<_>>();
        let details = details.join(" / ");
        let summary = format!(
            "{format} の厳密読み込みを中止しました（警告 {} 件、先頭8件まで: {details}）。不完全な形状は出力しません。",
            import.warnings.len()
        );
        if format == "STEP"
            && let Some(conflict) = import
                .warnings
                .iter()
                .find(|message| step_unit_conflict_warning(message))
        {
            return Err(format!("{}\n{summary}", step_units_guidance(conflict)));
        }
        return Err(summary);
    }
    Ok(())
}

#[cfg(test)]
mod step_unit_guidance_tests {
    use super::*;

    #[test]
    fn only_canonical_unit_diagnostics_get_localized() {
        let good = [
            format!("representation #109: {STEP_UNIT_CONFLICT}"),
            format!("mapped item #312: {STEP_UNIT_CONFLICT} in geometry uncertainty"),
            format!("component placement #99: {STEP_UNIT_CONFLICT} (placed at the origin) (×3)"),
        ];
        let bad = [
            format!("solid '{STEP_UNIT_CONFLICT}': 1 face(s) could not be meshed"),
            format!("solid 'mapped item #7: {STEP_UNIT_CONFLICT}' could not be read"),
            format!("representation #+7: {STEP_UNIT_CONFLICT}"),
            format!("representation #: {STEP_UNIT_CONFLICT}"),
            format!("representation #18446744073709551616: {STEP_UNIT_CONFLICT}"),
            format!("representation #109: {STEP_UNIT_CONFLICT} in another context"),
            format!("component placement #99: {STEP_UNIT_CONFLICT}"),
            format!("representation #7: {STEP_UNIT_CONFLICT} (×1)"),
            format!("representation #7: {STEP_UNIT_CONFLICT} (×+2)"),
            format!("mapped item #7: {STEP_UNIT_CONFLICT}\nrepresentation #7"),
        ];
        for warning in &good {
            assert!(step_unit_conflict_warning(warning), "{warning}");
            let detail = format!("STEP import: no bodies ({warning})");
            assert!(
                step_read_error(KernelError::Failed(detail)).starts_with("STEPの単位指定"),
                "{warning}"
            );
        }
        for warning in &bad {
            assert!(!step_unit_conflict_warning(warning), "{warning}");
            let detail = format!("STEP import: no bodies ({warning})");
            let text = step_read_error(KernelError::Failed(detail));
            assert!(!text.starts_with("STEPの単位指定"), "{text}");
            assert!(text.contains(warning), "{text}");
        }
    }

    #[test]
    fn late_unit_conflict_keeps_representation_id_and_format_and_stop_are_unchanged() {
        let mut warnings: Vec<_> = (0..8).map(|i| format!("OTHER_NOTICES_{i}")).collect();
        warnings.push(format!(
            "representation #109: {STEP_UNIT_CONFLICT} in geometry uncertainty"
        ));
        let import = sk::StepImport {
            bodies: Vec::new(),
            tree: Vec::new(),
            warnings,
            schema: String::new(),
            system: String::new(),
            preprocessor: String::new(),
            description: String::new(),
        };
        let msg = require_complete_exchange(&import, "STEP", &|| false).unwrap_err();
        assert!(msg.starts_with("STEPの単位指定が矛盾しています。"), "{msg}");
        assert!(
            msg.contains("representation #109")
                && msg.contains("警告 9 件")
                && msg.contains("OTHER_NOTICES_7"),
            "{msg}"
        );
        let iges = require_complete_exchange(&import, "IGES", &|| false).unwrap_err();
        assert!(
            !iges.contains("STEPの単位指定") && !iges.contains("representation #109"),
            "{iges}"
        );
        assert_eq!(
            require_complete_exchange(&import, "STEP", &|| true).unwrap_err(),
            STOPPED
        );
    }
}

/// Exact IGES document, including names, assembly metadata, colours and source identifiers
/// provided by the kernel. Does not build the NODES display mesh.
pub fn iges_import_document(text: &str, stop: Stop) -> R<sk::StepImport> {
    if text.len() > limits::MAX_STEP_BYTES {
        return Err(format!(
            "IGES ファイルが大きすぎます（上限 {} MB）。",
            limits::MAX_STEP_BYTES >> 20
        ));
    }
    let import = kernel("IGES 読み込み", stop, || sk::iges_import(text))?;
    require_complete_exchange(&import, "IGES", stop)?;
    if import.bodies.is_empty() {
        return Err(
            "IGES に読み込める立体がありませんでした（面だけのファイルは未対応のことがあります）。"
                .into(),
        );
    }
    Ok(import)
}

/// Bodies read from IGES text. Partial imports are rejected.
pub fn iges_import(text: &str, stop: Stop) -> R<Vec<BrepValue>> {
    let import = iges_import_document(text, stop)?;
    finish_exchange_import(import.bodies.into_iter().map(|b| b.body).collect(), stop)
}

/// Exact STEP document, retaining the kernel's assembly tree and import metadata.
/// Body geometry is in millimetres and already placed in the world coordinate system.
pub fn step_import_document(text: &str, stop: Stop) -> R<sk::StepImport> {
    if text.len() > limits::MAX_STEP_BYTES {
        return Err(format!(
            "STEP ファイルが大きすぎます（上限 {} MB）。",
            limits::MAX_STEP_BYTES >> 20
        ));
    }
    stopped(stop)?;
    let import = sk::guard("STEP 読み込み", || sk::step_import(text)).map_err(step_read_error);
    stopped(stop)?;
    let import = import?;
    require_complete_exchange(&import, "STEP", stop)?;
    if import.bodies.is_empty() {
        return Err("STEP に読み込める立体がありませんでした。".into());
    }
    Ok(import)
}

/// Bodies read from STEP text. Partial imports are rejected.
pub fn step_import(text: &str, stop: Stop) -> R<Vec<BrepValue>> {
    let import = step_import_document(text, stop)?;
    finish_exchange_import(import.bodies.into_iter().map(|b| b.body).collect(), stop)
}

// ---------------------------------------------------------------------------------------------
// Curves: rebuild and intersections (independent numerical code)
// ---------------------------------------------------------------------------------------------

/// A NODES curve value from exact geometry.
pub fn curve_value(g: CurveGeometry, stop: Stop) -> R<Curve> {
    let closed = g.closed()?;
    let points = g.preview(128, stop)?;
    Ok(Curve {
        points,
        closed,
        geometry: Some(g),
    })
}

pub mod curve_fit;

/// Approximate the original mathematical curve in a chord-length-weighted
/// least-squares sense. The existing Rebuild node still requests a fixed
/// control count and degree; open endpoints and periodic closure are preserved.
pub fn rebuild_curve(c: &Curve, count: usize, degree: usize, stop: Stop) -> R<Curve> {
    if !(2..=128).contains(&count)
        || degree == 0
        || degree > crate::curve_geometry::MAX_DEGREE
        || degree >= count
    {
        return Err("制御点数は 2〜128、次数は制御点数より小さくしてください。".into());
    }
    stopped(stop)?;
    let geometry = if let Some(g) = &c.geometry {
        g.clone()
    } else {
        if c.points.len() > limits::MAX_PIECES + 1 {
            return Err("曲線の点が多すぎます。".into());
        }
        CurveGeometry::nurbs(NurbsCurve::polyline(c.points.clone(), c.closed)?)
    };
    let periodic = c.closed || geometry.closed()?;
    let result = curve_fit::fit_geometry(
        &geometry,
        curve_fit::FitOptions {
            count,
            degree,
            periodic,
            smoothing: 0.,
            arc_length_weights: true,
            max_error: None,
        },
        stop,
    )?;
    curve_value(CurveGeometry::nurbs(result.curve), stop)
}

/// Dense polyline of a curve with the piece parameter of every sample, for intersections.
/// A dense sample: piece index, piece parameter and point.
type Sample = (usize, f64, P3);

fn dense(c: &Curve, stop: Stop) -> R<(Vec<Piece>, Vec<Sample>)> {
    dense_pieces(curve_pieces(c, stop)?.0)
}

fn dense_pieces(pieces: Vec<Piece>) -> R<(Vec<Piece>, Vec<Sample>)> {
    let mut out = Vec::new();
    for (i, piece) in pieces.iter().enumerate() {
        let k = if piece.degree() <= 1 {
            1
        } else {
            12 * piece.degree()
        };
        for s in 0..=k {
            let t = s as f64 / k as f64;
            out.push((i, t, piece.point_at(t)));
        }
        if out.len() > limits::MAX_SAMPLES {
            return Err(
                "曲線が細かすぎて交点を計算できません。「曲線を再構築」で単純にしてください。"
                    .into(),
            );
        }
    }
    Ok((pieces, out))
}

// Intersection-only numerical helpers. Keep the shared geometry/tolerance
// policies unchanged. A Gram determinant loses the shallow angle by subtraction.
fn intersection_cross(a: P3, b: P3) -> P3 {
    std::array::from_fn(|i| {
        let j = (i + 1) % 3;
        let k = (i + 2) % 3;
        let q = a[k] * b[j];
        a[j].mul_add(b[k], -q) + (-a[k]).mul_add(b[j], q)
    })
}

fn intersection_norm(a: P3) -> f64 {
    a[0].hypot(a[1]).hypot(a[2])
}

fn segment_closest(a0: P3, a1: P3, b0: P3, b1: P3) -> (f64, f64, f64) {
    let (d1, d2, r) = (sub(a1, a0), sub(b1, b0), sub(a0, b0));
    let (l1, l2) = (intersection_norm(d1), intersection_norm(d2));
    let u = if l1 > 0. { d1.map(|x| x / l1) } else { [0.; 3] };
    let v = if l2 > 0. { d2.map(|x| x / l2) } else { [0.; 3] };
    let (s, t) = if l1 == 0. {
        (0., dot(v, r).clamp(0., l2))
    } else if l2 == 0. {
        ((-dot(u, r)).clamp(0., l1), 0.)
    } else {
        let n = intersection_cross(u, v);
        let nlen = intersection_norm(n);
        let mut s = if nlen > 0. {
            let direction = n.map(|x| x / nlen);
            dot(intersection_cross(v, r), direction) / nlen
        } else {
            0.
        };
        s = s.clamp(0., l1);
        let uv = dot(u, v);
        let mut t = uv.mul_add(s, dot(v, r));
        if t < 0. {
            t = 0.;
            s = (-dot(u, r)).clamp(0., l1);
        } else if t > l2 {
            t = l2;
            s = uv.mul_add(l2, -dot(u, r)).clamp(0., l1);
        }
        (s, t)
    };
    let sp = if l1 > 0. { s / l1 } else { 0. };
    let tp = if l2 > 0. { t / l2 } else { 0. };
    // Evaluate the separation before translating either point back to world coordinates.
    let gap = intersection_norm(sub(add(r, scale(d1, sp)), scale(d2, tp)));
    (sp, tp, gap)
}

/// Analytic rational Bézier point/first derivative in a common local frame.
/// De Casteljau's penultimate row gives the homogeneous derivative. No finite
/// differences of nearly equal world coordinates and no heap allocation per jet.
fn intersection_jet(piece: &Piece, t: f64, origin: P3) -> Option<(P3, P3)> {
    const CAP: usize = crate::curve_geometry::MAX_DEGREE + 1;
    let n = piece.h.len();
    if !(2..=CAP).contains(&n) || !(0.0..=1.0).contains(&t) {
        return None;
    }
    let mut work = [[0.; 4]; CAP];
    for (dst, h) in work.iter_mut().zip(&piece.h) {
        if !h.iter().all(|x| x.is_finite()) || h[3] <= 0. {
            return None;
        }
        for (k, value) in dst[..3].iter_mut().enumerate() {
            *value = (-origin[k]).mul_add(h[3], h[k]);
        }
        dst[3] = h[3];
    }
    for row in 1..n - 1 {
        for i in 0..n - row {
            let a = work[i];
            let b = work[i + 1];
            work[i] = std::array::from_fn(|k| a[k] * (1. - t) + b[k] * t);
        }
    }
    let a = work[0];
    let b = work[1];
    let h: [f64; 4] = std::array::from_fn(|k| a[k] * (1. - t) + b[k] * t);
    let dh: [f64; 4] = std::array::from_fn(|k| (b[k] - a[k]) * (n - 1) as f64);
    if h[3] <= 0. || !h[3].is_finite() {
        return None;
    }
    let p: P3 = std::array::from_fn(|k| h[k] / h[3]);
    let d: P3 = std::array::from_fn(|k| (-p[k]).mul_add(dh[3], dh[k]) / h[3]);
    p.iter().chain(&d).all(|x| x.is_finite()).then_some((p, d))
}

/// Rational Bézier point with its first and second derivatives, in the same
/// translated local frame as [`intersection_jet`].
fn intersection_jet2(piece: &Piece, t: f64, origin: P3) -> Option<[P3; 3]> {
    const CAP: usize = crate::curve_geometry::MAX_DEGREE + 1;
    let n = piece.h.len();
    if !(2..=CAP).contains(&n) || !(0.0..=1.0).contains(&t) {
        return None;
    }
    let mut c = [[0.; 4]; CAP];
    for (dst, h) in c.iter_mut().zip(&piece.h) {
        if !h.iter().all(|x| x.is_finite()) || h[3] <= 0. {
            return None;
        }
        for (k, value) in dst[..3].iter_mut().enumerate() {
            *value = (-origin[k]).mul_add(h[3], h[k]);
        }
        dst[3] = h[3];
    }
    let casteljau = |src: &[[f64; 4]]| -> [f64; 4] {
        let mut w = [[0.; 4]; CAP];
        w[..src.len()].copy_from_slice(src);
        for row in 1..src.len() {
            for i in 0..src.len() - row {
                let (a, b) = (w[i], w[i + 1]);
                w[i] = std::array::from_fn(|k| a[k] * (1. - t) + b[k] * t);
            }
        }
        w[0]
    };
    let degree = n - 1;
    let mut d1 = [[0.; 4]; CAP];
    for i in 0..degree {
        d1[i] = std::array::from_fn(|k| (c[i + 1][k] - c[i][k]) * degree as f64);
    }
    let mut d2 = [[0.; 4]; CAP];
    for i in 0..degree.saturating_sub(1) {
        d2[i] = std::array::from_fn(|k| (d1[i + 1][k] - d1[i][k]) * (degree - 1) as f64);
    }
    let h = casteljau(&c[..n]);
    let dh = casteljau(&d1[..degree]);
    let ddh = if degree >= 2 {
        casteljau(&d2[..degree - 1])
    } else {
        [0.; 4]
    };
    if h[3] <= 0. || !h[3].is_finite() {
        return None;
    }
    let p: P3 = std::array::from_fn(|k| h[k] / h[3]);
    let d: P3 = std::array::from_fn(|k| (-p[k]).mul_add(dh[3], dh[k]) / h[3]);
    let dd: P3 = std::array::from_fn(|k| (ddh[k] - 2. * d[k] * dh[3] - p[k] * ddh[3]) / h[3]);
    p.iter()
        .chain(&d)
        .chain(&dd)
        .all(|x| x.is_finite())
        .then_some([p, d, dd])
}

/// Full Newton on the gradient of half the squared gap, with a descent line
/// search. At a transverse root this converges quadratically. At a tangential
/// touch the Gauss-Newton Jacobian is rank one and the gap is only quadratic
/// in the parameter error, so Gauss-Newton may stop anywhere inside the
/// residual allowance, displaced along the common tangent by up to the square
/// root of that allowance. Newton with curvature terms still converges
/// (linearly) to the contact itself.
fn polish_curve_pair(
    a: &Piece,
    b: &Piece,
    mut u: f64,
    mut v: f64,
    origin: P3,
    stop: Stop,
) -> R<(f64, f64)> {
    let gap2 = |u: f64, v: f64| -> Option<f64> {
        let p = intersection_jet(a, u, origin)?.0;
        let q = intersection_jet(b, v, origin)?.0;
        let r = sub(p, q);
        Some(dot(r, r))
    };
    for _ in 0..96 {
        stopped(stop)?;
        let (Some([p, da, dda]), Some([q, db, ddb])) = (
            intersection_jet2(a, u, origin),
            intersection_jet2(b, v, origin),
        ) else {
            break;
        };
        let r = sub(p, q);
        let f = dot(r, r);
        if f == 0. {
            break;
        }
        let g = [dot(r, da), -dot(r, db)];
        let h00 = dot(da, da) + dot(r, dda);
        let h11 = dot(db, db) - dot(r, ddb);
        let h01 = -dot(da, db);
        let det = h00.mul_add(h11, -(h01 * h01));
        let du = -h11.mul_add(g[0], -(h01 * g[1])) / det;
        let dv = -h00.mul_add(g[1], -(h01 * g[0])) / det;
        if !du.is_finite() || !dv.is_finite() {
            break;
        }
        let mut factor: f64 = 1.;
        let mut accepted = None;
        for _ in 0..12 {
            let nu = factor.mul_add(du, u).clamp(0., 1.);
            let nv = factor.mul_add(dv, v).clamp(0., 1.);
            if nu == u && nv == v {
                break;
            }
            if gap2(nu, nv).is_some_and(|nf| nf < f) {
                accepted = Some((nu, nv));
                break;
            }
            factor *= 0.5;
        }
        let Some(next) = accepted else {
            break;
        };
        (u, v) = next;
    }
    Ok((u, v))
}

/// Bounded, residual-decreasing Gauss-Newton correction. Solve with the cross
/// product of unit tangent columns rather than squaring their condition
/// number in the Gram determinant. Rank-one projection remains available at a
/// singular tangent pair. This is numerical refinement, not a root certificate.
fn refine_curve_pair(a: &Piece, b: &Piece, mut u: f64, mut v: f64, stop: Stop) -> R<Refined> {
    let origin = a.point_at(u);
    let jet = |piece: &Piece, t| {
        intersection_jet(piece, t, origin).ok_or_else(|| "曲線交差の微分が無効です。".to_string())
    };
    for _ in 0..40 {
        stopped(stop)?;
        let (p, da) = jet(a, u)?;
        let (q, db) = jet(b, v)?;
        let r = sub(p, q);
        let gap = intersection_norm(r);
        if gap == 0. {
            break;
        }
        let la = intersection_norm(da);
        let lb = intersection_norm(db);
        let ua = if la > 0. { da.map(|x| x / la) } else { [0.; 3] };
        let ub = if lb > 0. { db.map(|x| x / lb) } else { [0.; 3] };
        let normal = intersection_cross(ua, ub);
        let nlen = intersection_norm(normal);
        let trial = |du: f64, dv: f64| -> R<Option<(f64, f64)>> {
            if !du.is_finite() || !dv.is_finite() {
                return Ok(None);
            }
            let mut factor = 1.;
            for _ in 0..12 {
                let nu = (u + factor * du).clamp(0., 1.);
                let nv = (v + factor * dv).clamp(0., 1.);
                if nu == u && nv == v {
                    break;
                }
                let np = jet(a, nu)?.0;
                let nq = jet(b, nv)?.0;
                if intersection_norm(sub(np, nq)) < gap {
                    return Ok(Some((nu, nv)));
                }
                factor *= 0.5;
            }
            Ok(None)
        };
        let mut next = None;
        if nlen > 0. && la > 0. && lb > 0. {
            let n = normal.map(|x| x / nlen);
            let target = scale(r, -1.);
            // r + da*du - db*dv = 0 in the least-squares sense.
            let du = dot(intersection_cross(target, ub), n) / nlen / la;
            let dv = dot(intersection_cross(target, ua), n) / nlen / lb;
            next = trial(du, dv)?;
        }
        if next.is_none() && la > 0. {
            next = trial(-dot(ua, r) / la, 0.)?;
        }
        if next.is_none() && lb > 0. {
            next = trial(0., dot(ub, r) / lb)?;
        }
        let Some((nu, nv)) = next else {
            break;
        };
        (u, v) = (nu, nv);
    }
    (u, v) = polish_curve_pair(a, b, u, v, origin, stop)?;
    let ((p, da), (q, db)) = (jet(a, u)?, jet(b, v)?);
    let r = sub(p, q);
    let (la, lb) = (intersection_norm(da), intersection_norm(db));
    let parallel = la > 0.
        && lb > 0.
        && intersection_norm(intersection_cross(scale(da, 1. / la), scale(db, 1. / lb))) <= 1e-3;
    // Whether the gap still decreases past a clamped piece end, judged with
    // the other parameter at its own nearest point (the joint search may stop
    // before that 1D optimum, which can flip the sign of the derivative).
    // The descent search approaches a clamped end geometrically without
    // always landing on it, so "at the end" allows a 1e-6 parameter margin.
    let outward = |fixed: &Piece, t: f64, free: &Piece, s: f64| -> (bool, bool) {
        let (at_end, at_start) = (t >= 1. - 1e-6, t <= 1e-6);
        if !at_end && !at_start {
            return (false, false);
        }
        let Some([p, dp, _]) = intersection_jet2(fixed, t, origin) else {
            return (false, false);
        };
        let mut s = s;
        for _ in 0..16 {
            let Some([q, dq, ddq]) = intersection_jet2(free, s, origin) else {
                break;
            };
            let r = sub(p, q);
            let h = dot(dq, dq) - dot(r, ddq);
            let next = (s + dot(r, dq) / h).clamp(0., 1.);
            if !next.is_finite() || h <= 0. || next == s {
                break;
            }
            s = next;
        }
        let Some((q, _)) = intersection_jet(free, s, origin) else {
            return (false, false);
        };
        let g = dot(sub(p, q), dp);
        (at_end && g < 0., at_start && g > 0.)
    };
    Ok(Refined {
        point: add(origin, add(scale(p, 0.5), scale(q, 0.5))),
        residual: intersection_norm(r),
        u,
        v,
        parallel,
        a_out: outward(a, u, b, v),
        b_out: outward(b, v, a, u),
    })
}

/// A refined candidate. `*_out` = (stopped at the piece end with the gap still
/// decreasing past it, stopped at the piece start likewise).
#[derive(Clone, Copy)]
struct Refined {
    point: P3,
    residual: f64,
    u: f64,
    v: f64,
    /// Tangents parallel within 1e-3 rad: a tangential touch or a coincident stretch.
    parallel: bool,
    a_out: (bool, bool),
    b_out: (bool, bool),
}

/// True when a candidate clamped at a piece end could continue into an
/// adjacent piece of the same curve, so that piece owns the contact.
fn continues_past(out: (bool, bool), piece: usize, count: usize, closed: bool) -> bool {
    across_joint(out, piece, count, closed).is_some()
}

/// The adjacent piece and its parameter at the shared joint, for a candidate
/// clamped at a piece end with the gap still decreasing past it.
fn across_joint(
    out: (bool, bool),
    piece: usize,
    count: usize,
    closed: bool,
) -> Option<(usize, f64)> {
    if out.0 && (piece + 1 < count || closed) {
        Some(((piece + 1) % count, 0.))
    } else if out.1 && (piece > 0 || closed) {
        Some(((piece + count - 1) % count, 1.))
    } else {
        None
    }
}

mod ccx_overlap;

/// A stretch over which two curves coincide (gap at round-off level), as its
/// two end points on curve A in A's direction. `closed` marks two closed
/// curves that coincide everywhere (then `start == end`, A's seam point).
#[derive(Clone, Debug)]
pub struct CurveOverlap {
    pub start: P3,
    pub end: P3,
    pub closed: bool,
}

/// Curve-curve intersection events: isolated points and coincident
/// stretches. Points inside or at the ends of a stretch are not repeated in
/// `points`.
#[derive(Clone, Debug, Default)]
pub struct CurveCurveReport {
    pub points: Vec<P3>,
    pub overlaps: Vec<CurveOverlap>,
}

/// Isolated intersection points and coincident stretches of two curves.
pub fn curve_curve_report(a: &Curve, b: &Curve, stop: Stop) -> R<CurveCurveReport> {
    Ok(curve_curve_events(a, b, stop)?.0)
}

/// Candidate intersections, with a fixed maximum residual of ten times [`tol::ABS`]
/// after refinement on the exact pieces. A coincident stretch (overlapping
/// lines, arcs of one circle, identical NURBS spans) is not a cloud of points:
/// it contributes only its two end points, in A's parameter order with the
/// isolated points (one point for two closed curves that coincide
/// everywhere). Use [`curve_curve_report`] to tell the two kinds apart.
pub fn curve_curve(a: &Curve, b: &Curve, stop: Stop) -> R<Vec<P3>> {
    Ok(curve_curve_events(a, b, stop)?.1)
}

fn curve_curve_events(a: &Curve, b: &Curve, stop: Stop) -> R<(CurveCurveReport, Vec<P3>)> {
    // Exact pieces up to the curve model's own degree limit, not a polyline
    // through the preview above the spline kernel's (crossings near the ends
    // of degree-8/9 curves were 1e-5 off on that polyline).
    let degree = crate::curve_geometry::MAX_DEGREE;
    let (pa, closed_a) = curve_pieces_up_to(a, degree, stop)?;
    let (pb, closed_b) = curve_pieces_up_to(b, degree, stop)?;
    let (pa, sa) = dense_pieces(pa)?;
    let (pb, sb) = dense_pieces(pb)?;
    // Keep the existing residual allowance for numerical refinement, without
    // loosening it as the same curves are moved farther from the world origin.
    let intersection_distance = tol::ABS * 10.;
    let mut found: Vec<P3> = Vec::new();
    // Every seed inside a coincident stretch converges to a contact with
    // parallel tangents, so without one there is no stretch to look for.
    let mut parallel_contact = false;
    let mut hops: Vec<((usize, usize, f64, f64), Refined)> = Vec::new();
    let mut pairs = 0usize;
    for wa in sa.windows(2) {
        stopped(stop)?;
        let (Some(x0), Some(x1)) = (wa.first(), wa.get(1)) else {
            continue;
        };
        if x0.0 != x1.0 {
            continue;
        }
        let la = dist(x0.2, x1.2);
        for wb in sb.windows(2) {
            intersection_pair(&mut pairs, stop)?;
            let (Some(y0), Some(y1)) = (wb.first(), wb.get(1)) else {
                continue;
            };
            if y0.0 != y1.0 {
                continue;
            }
            let (s, t, d) = segment_closest(x0.2, x1.2, y0.2, y1.2);
            if d > (la + dist(y0.2, y1.2)) * 0.5 + tol::ABS {
                continue;
            }
            // Analytic local-frame refinement of the exact candidate pieces.
            let (Some(qa), Some(qb)) = (pa.get(x0.0), pb.get(y0.0)) else {
                continue;
            };
            let u = x0.1 + (x1.1 - x0.1) * s;
            let v = y0.1 + (y1.1 - y0.1) * t;
            let mut refined = refine_curve_pair(qa, qb, u, v, stop)?;
            // A search clamped at a piece joint with the gap still decreasing
            // past it continues on the adjacent piece. Two roots can share one
            // pair of dense segments (a shallow secant across a piece joint);
            // the pair then seeds only one of them, and the other one is
            // reached only from a neighbouring piece across the joint.
            let (mut ia, mut ib) = (x0.0, y0.0);
            for _ in 0..4 {
                if refined.residual <= intersection_distance * 1e-5 {
                    break;
                }
                let next_a = across_joint(refined.a_out, ia, pa.len(), closed_a);
                let next_b = across_joint(refined.b_out, ib, pb.len(), closed_b);
                if next_a.is_none() && next_b.is_none() {
                    break;
                }
                let ((na, nu), (nb, nv)) = (
                    next_a.unwrap_or((ia, refined.u)),
                    next_b.unwrap_or((ib, refined.v)),
                );
                let (Some(qa), Some(qb)) = (pa.get(na), pb.get(nb)) else {
                    break;
                };
                (ia, ib) = (na, nb);
                // Many seeds stop at the same joint point; refine from it once.
                let key = (na, nb, nu, nv);
                let near = |k: &(usize, usize, f64, f64)| {
                    k.0 == na && k.1 == nb && (k.2 - nu).abs() <= 1e-9 && (k.3 - nv).abs() <= 1e-9
                };
                refined = match hops.iter().find(|h| near(&h.0)) {
                    Some(h) => h.1,
                    None => {
                        let r = refine_curve_pair(qa, qb, nu, nv, stop)?;
                        hops.push((key, r));
                        r
                    }
                };
            }
            let (m, residual) = (refined.point, refined.residual);
            // A gap that is not yet at round-off level at a clamped piece
            // joint is a displaced near-duplicate of a tangential contact that
            // the adjacent piece's own seeds reach exactly.
            if residual > intersection_distance * 1e-5
                && (continues_past(refined.a_out, ia, pa.len(), closed_a)
                    || continues_past(refined.b_out, ib, pb.len(), closed_b))
            {
                continue;
            }
            if residual > intersection_distance {
                continue;
            }
            parallel_contact |= refined.parallel;
            if !found.iter().any(|f| dist(*f, m) <= tol::ABS * 100.) {
                found.push(m);
            }
        }
    }
    let da = ccx_overlap::Dense {
        pieces: &pa,
        samples: &sa,
        closed: closed_a,
    };
    let db = ccx_overlap::Dense {
        pieces: &pb,
        samples: &sb,
        closed: closed_b,
    };
    let runs = if parallel_contact {
        ccx_overlap::coincident_runs(&da, &db, stop)?
    } else {
        Vec::new()
    };
    if runs.is_empty() {
        let report = CurveCurveReport {
            points: found.clone(),
            overlaps: Vec::new(),
        };
        return Ok((report, found));
    }
    let span = pa.len() as f64;
    let ends: Vec<(f64, P3)> = runs
        .iter()
        .flat_map(|r| [r.g0, r.g1])
        .map(|g| {
            let g = if closed_a { g.rem_euclid(span) } else { g };
            (g, da.point(g))
        })
        .collect();
    let mut events: Vec<(f64, P3)> = Vec::new();
    let mut points = Vec::new();
    for p in found {
        stopped(stop)?;
        let g = da.project(p).0;
        if ends.iter().any(|e| dist(e.1, p) <= tol::ABS * 100.)
            || runs
                .iter()
                .any(|r| ccx_overlap::absorbed(&da, &db, r, g, intersection_distance))
        {
            continue;
        }
        points.push(p);
        events.push((g, p));
    }
    for e in ends {
        if !events.iter().any(|x| dist(x.1, e.1) <= tol::ABS * 100.) {
            events.push(e);
        }
    }
    events.sort_by(|x, y| x.0.total_cmp(&y.0));
    let overlaps = runs
        .iter()
        .map(|r| CurveOverlap {
            start: da.point(r.g0),
            end: da.point(r.g1),
            closed: r.whole,
        })
        .collect();
    let report = CurveCurveReport { points, overlaps };
    Ok((report, events.into_iter().map(|e| e.1).collect()))
}

/// A numerical contact of an exact NURBS Bézier piece with an infinite plane.
/// The local parameter is in [0, 1] on the oriented extracted piece.
#[derive(Clone, Debug)]
pub struct CurvePlaneContact {
    pub piece: usize,
    pub parameter: f64,
    pub point: P3,
    pub residual: f64,
    /// True when a near-zero stationary value is indistinguishable from zero
    /// at the polynomial's floating-point resolution. Not an exact-root proof.
    pub roundoff_candidate: bool,
}

/// Coincident intervals are reported separately, never as a cloud of samples.
/// Each listed piece overlaps the plane over its entire local [0, 1] interval.
#[derive(Clone, Debug, Default)]
pub struct CurvePlaneReport {
    pub contacts: Vec<CurvePlaneContact>,
    pub overlap_pieces: Vec<usize>,
    pub evaluations: usize,
}

#[derive(Clone, Copy)]
struct PlaneRoot {
    t: f64,
    roundoff: bool,
}

fn bernstein_value(c: &[f64], t: f64, work_count: &mut usize, stop: Stop) -> R<f64> {
    const CAP: usize = solidcraft_geom::bspline::MAX_SPLINE_DEGREE + 1;
    const MAX_EVALUATIONS: usize = 1_000_000;
    *work_count += 1;
    if *work_count > MAX_EVALUATIONS {
        return Err("曲線と平面の交差探索が上限に達しました。".into());
    }
    if (*work_count).is_multiple_of(64) {
        stopped(stop)?;
    }
    let mut w = [0.; CAP];
    w[..c.len()].copy_from_slice(c);
    for row in 1..c.len() {
        for i in 0..c.len() - row {
            w[i] = w[i] * (1. - t) + w[i + 1] * t;
        }
    }
    Ok(w[0])
}

fn opposite_sign(a: f64, b: f64) -> bool {
    (a < 0. && b > 0.) || (a > 0. && b < 0.)
}

/// Isolate the roots of the scalar rational numerator by splitting at the
/// derivative's roots. On each monotone interval a sign change is bisected.
/// Stationary zeros also cover even-multiplicity contacts. The convex hull
/// excludes one-sided interiors. Not a directed-rounding interval proof.
fn bernstein_roots(c: &[f64], work: &mut usize, stop: Stop) -> R<Vec<PlaneRoot>> {
    stopped(stop)?;
    if c.len() < 2 || c.iter().all(|&x| x == 0.) {
        return Ok(Vec::new());
    }
    let max = c.iter().map(|x| x.abs()).fold(0., f64::max);
    let roundoff = 16. * f64::EPSILON * max;
    // If all Bernstein coefficients are one-sided, the interior is strictly
    // one-sided, even if some coefficients are zero. Only endpoints can touch.
    if c.iter().all(|&x| x >= 0.) || c.iter().all(|&x| x <= 0.) {
        let mut roots = Vec::new();
        if c[0] == 0. {
            roots.push(PlaneRoot {
                t: 0.,
                roundoff: false,
            });
        }
        if c[c.len() - 1] == 0. {
            roots.push(PlaneRoot {
                t: 1.,
                roundoff: false,
            });
        }
        return Ok(roots);
    }
    let derivative: Vec<f64> = c.windows(2).map(|w| w[1] - w[0]).collect();
    let mut boundaries = vec![0.];
    for root in bernstein_roots(&derivative, work, stop)? {
        if root.t > 0. && root.t < 1. {
            boundaries.push(root.t);
        }
    }
    boundaries.push(1.);
    boundaries.sort_by(f64::total_cmp);
    boundaries.dedup();
    let values: Vec<f64> = boundaries
        .iter()
        .map(|&t| bernstein_value(c, t, work, stop))
        .collect::<R<_>>()?;
    let mut roots = Vec::new();
    for i in 0..boundaries.len() {
        let y = values[i];
        if y == 0. {
            roots.push(PlaneRoot {
                t: boundaries[i],
                roundoff: false,
            });
        } else if i > 0
            && i + 1 < boundaries.len()
            && y.abs() <= roundoff
            && !opposite_sign(values[i - 1], y)
            && !opposite_sign(y, values[i + 1])
        {
            // Do not collapse two close crossing roots into a tangent merely
            // because their intervening stationary value is very small.
            roots.push(PlaneRoot {
                t: boundaries[i],
                roundoff: true,
            });
        }
        if i + 1 == boundaries.len() || !opposite_sign(y, values[i + 1]) {
            continue;
        }
        let (mut lo, mut hi) = (boundaries[i], boundaries[i + 1]);
        let (mut fl, mut fh) = (y, values[i + 1]);
        for _ in 0..64 {
            let mid = lo + (hi - lo) * 0.5;
            if mid == lo || mid == hi {
                break;
            }
            let fm = bernstein_value(c, mid, work, stop)?;
            if fm == 0. {
                lo = mid;
                hi = mid;
                break;
            }
            if opposite_sign(fl, fm) {
                hi = mid;
                fh = fm;
            } else {
                lo = mid;
                fl = fm;
            }
        }
        roots.push(PlaneRoot {
            t: if fl.abs() <= fh.abs() { lo } else { hi },
            roundoff: false,
        });
    }
    roots.sort_by(|a, b| a.t.total_cmp(&b.t));
    roots.dedup_by(|a, b| a.t == b.t);
    Ok(roots)
}

/// Intersect a supported native NURBS curve with an arbitrary infinite plane,
/// without using display tessellation. The signed-distance numerator of a
/// positive-weight rational Bézier is a scalar Bernstein polynomial. Reject
/// unsupported curves, exhausted work, cancellation and excessive residuals
/// explicitly. This report is numerical, not a certified intersection topology.
pub fn curve_plane_contacts(
    curve: &Curve,
    origin: P3,
    normal: P3,
    tolerance: f64,
    stop: Stop,
) -> R<CurvePlaneReport> {
    stopped(stop)?;
    if !origin.iter().chain(&normal).all(|x| x.is_finite())
        || !tolerance.is_finite()
        || tolerance < 0.
    {
        return Err("交差平面または許容差が無効です。".into());
    }
    let length = intersection_norm(normal);
    if length == 0. || !length.is_finite() {
        return Err("交差平面の法線が無効です。".into());
    }
    let n = normal.map(|x| x / length);
    // curve_pieces can intentionally fall back to polylines for other
    // geometry; never present those samples as native curve/plane results.
    if !curve
        .geometry
        .as_ref()
        .and_then(CurveGeometry::as_nurbs)
        .is_some_and(|c| c.degree() <= solidcraft_geom::bspline::MAX_SPLINE_DEGREE)
    {
        return Err("精密な曲線・平面交差には対応次数の NURBS が必要です。".into());
    }
    let (pieces, _) = curve_pieces(curve, stop)?;
    let mut report = CurvePlaneReport::default();
    for (i, piece) in pieces.iter().enumerate() {
        stopped(stop)?;
        if piece
            .h
            .iter()
            .any(|h| h[3] <= 0. || !h.iter().all(|x| x.is_finite()))
        {
            return Err("交差曲線の同次座標が無効です。".into());
        }
        let c: Vec<f64> = piece
            .h
            .iter()
            .map(|h| {
                let local: P3 = std::array::from_fn(|k| (-origin[k]).mul_add(h[3], h[k]));
                dot(local, n)
            })
            .collect();
        if c.iter().any(|x| !x.is_finite()) {
            return Err("平面の符号付き距離が有限ではありません。".into());
        }
        let scale = c.iter().map(|x| x.abs()).fold(0., f64::max);
        if scale == 0. {
            report.overlap_pieces.push(i);
            continue;
        }
        // Power-of-two scaling avoids perturbing the relative coefficient
        // bits merely to normalize their range (particularly at double roots).
        let exponent = scale.to_bits() & 0x7ff0_0000_0000_0000;
        let divisor = if exponent == 0 {
            f64::MIN_POSITIVE
        } else {
            f64::from_bits(exponent)
        };
        let coefficients: Vec<f64> = c.iter().map(|x| x / divisor).collect();
        for root in bernstein_roots(&coefficients, &mut report.evaluations, stop)? {
            let (local, _) =
                intersection_jet(piece, root.t, origin).ok_or("交点を評価できません。")?;
            let point = add(origin, local);
            let residual = dot(local, n).abs().max(dot(sub(point, origin), n).abs());
            if !residual.is_finite() || residual > tolerance {
                return Err(format!(
                    "曲線・平面交差の残差 {residual:e} が許容差を超えました。"
                ));
            }
            // The same knot is visited by adjacent pieces. Do not spatially
            // merge other visits or distinct close roots.
            if root.t == 0.
                && report
                    .contacts
                    .last()
                    .is_some_and(|last| last.piece + 1 == i && last.parameter == 1.)
            {
                continue;
            }
            report.contacts.push(CurvePlaneContact {
                piece: i,
                parameter: root.t,
                point,
                residual,
                roundoff_candidate: root.roundoff,
            });
        }
    }
    if curve.closed
        && report.contacts.len() > 1
        && report
            .contacts
            .first()
            .is_some_and(|c| c.piece == 0 && c.parameter == 0.)
        && report
            .contacts
            .last()
            .is_some_and(|c| c.piece + 1 == pieces.len() && c.parameter == 1.)
    {
        report.contacts.pop();
    }
    stopped(stop)?;
    Ok(report)
}

fn intersection_pair(pairs: &mut usize, stop: Stop) -> R<()> {
    *pairs += 1;
    if *pairs > limits::MAX_INTERSECTION_PAIRS {
        return Err("交差候補が多すぎます。入力を分割してください。".into());
    }
    if (*pairs).is_multiple_of(1024) {
        stopped(stop)?;
    }
    Ok(())
}

fn triangle(m: &Mesh, t: &[u32; 3]) -> Option<[P3; 3]> {
    Some([
        *m.vertices.get(t[0] as usize)?,
        *m.vertices.get(t[1] as usize)?,
        *m.vertices.get(t[2] as usize)?,
    ])
}

// Intersection-local index. Use the existing BVH, not a new shared spatial
// structure. A missing/non-finite triangle never supplies a certified bound.
struct CurveSurfaceIndex {
    boxes: Vec<solidcraft_geom::Aabb3>,
    tree: solidcraft_geom::Bvh,
}

impl CurveSurfaceIndex {
    fn build(mesh: &Mesh, stop: Stop) -> R<Option<Self>> {
        let mut boxes = Vec::with_capacity(mesh.triangles.len());
        for (i, t) in mesh.triangles.iter().enumerate() {
            if i.is_multiple_of(1024) {
                stopped(stop)?;
            }
            let Some(tri) = triangle(mesh, t) else {
                boxes.push(solidcraft_geom::Aabb3::EMPTY);
                continue;
            };
            if tri.iter().flatten().any(|v| !v.is_finite()) {
                // Preserve the existing scan's handling of malformed geometry.
                return Ok(None);
            }
            let lo = tri[0].map2(tri[1], f64::min).map2(tri[2], f64::min);
            let hi = tri[0].map2(tri[1], f64::max).map2(tri[2], f64::max);
            boxes.push(solidcraft_geom::Aabb3 {
                min: v3(lo),
                max: v3(hi),
            });
        }
        stopped(stop)?;
        let tree = solidcraft_geom::Bvh::new(&boxes);
        stopped(stop)?;
        Ok(Some(Self { boxes, tree }))
    }

    // The BVH visits whole leaves. Check each actual item box and retain the
    // original triangle order: the first hit wins when the chord weld merges
    // several candidates. The existing pair budget counts leaf items tested.
    fn query(&self, lo: P3, hi: P3, pairs: &mut usize, out: &mut Vec<usize>, stop: Stop) -> R<()> {
        stopped(stop)?;
        out.clear();
        let query = solidcraft_geom::Aabb3 {
            min: v3(lo.map(|x| x - tol::ABS)),
            max: v3(hi.map(|x| x + tol::ABS)),
        };
        let failed = std::cell::Cell::new(false);
        let mut result = Ok(());
        self.tree.visit(
            |bounds| !failed.get() && bounds.meets(&query),
            |item| {
                if failed.get() {
                    return;
                }
                if let Err(e) = intersection_pair(pairs, stop) {
                    result = Err(e);
                    failed.set(true);
                    return;
                }
                let i = item as usize;
                if self.boxes.get(i).is_some_and(|b| b.meets(&query)) {
                    out.push(i);
                }
            },
        );
        result?;
        stopped(stop)?;
        out.sort_unstable();
        stopped(stop)
    }
}

fn segment_triangle(p0: P3, p1: P3, tri: [P3; 3]) -> Option<f64> {
    let [a, b, c] = tri;
    let (e1, e2, d) = (sub(b, a), sub(c, a), sub(p1, p0));
    let h = cross(d, e2);
    let det = dot(e1, h);
    if det.abs() <= 1e-300 {
        return None;
    }
    let f = 1. / det;
    let s = sub(p0, a);
    let u = f * dot(s, h);
    if !(-1e-12..=1. + 1e-12).contains(&u) {
        return None;
    }
    let q = cross(s, e1);
    let v = f * dot(d, q);
    if v < -1e-12 || u + v > 1. + 1e-12 {
        return None;
    }
    let t = f * dot(e2, q);
    (-1e-12..=1. + 1e-12)
        .contains(&t)
        .then_some(t.clamp(0., 1.))
}

/// Points where a curve crosses a B-rep's surface. Accuracy follows the display mesh
/// ([`tol::chord`]): an approximation from sampled curve segments and mesh triangles.
pub fn curve_brep(c: &Curve, b: &BrepValue, stop: Stop) -> R<Vec<P3>> {
    let (pieces, samples) = dense(c, stop)?;
    let mesh = b.preview();
    let chord = tol::body_chord(b.body());
    // (piece, exact-ish parameter on that piece, parameter range of the sampled
    // segment, approximate hit on the display mesh). The parameter is kept
    // because mesh-triangle order is unrelated to curve direction.
    let mut hits: Vec<(usize, f64, f64, f64, P3)> = Vec::new();
    let mut pairs = 0usize;
    // A direct scan avoids building an index for tiny or one-segment queries.
    let index = if samples.len() >= 8 && mesh.triangles.len() >= 64 {
        CurveSurfaceIndex::build(mesh, stop)?
    } else {
        None
    };
    let mut candidates = Vec::new();
    for w in samples.windows(2) {
        stopped(stop)?;
        let (Some(x0), Some(x1)) = (w.first(), w.get(1)) else {
            continue;
        };
        if x0.0 != x1.0 {
            continue;
        }
        let (lo, hi) = (x0.2.map2(x1.2, f64::min), x0.2.map2(x1.2, f64::max));
        let indexed = if let Some(index) = &index
            && x0.2.iter().chain(&x1.2).all(|v| v.is_finite())
        {
            index.query(lo, hi, &mut pairs, &mut candidates, stop)?;
            true
        } else {
            false
        };
        let count = if indexed {
            candidates.len()
        } else {
            mesh.triangles.len()
        };
        let mut candidate = candidates.iter().copied();
        for i in 0..count {
            let j = if indexed {
                if i.is_multiple_of(1024) {
                    stopped(stop)?;
                }
                candidate
                    .next()
                    .expect("candidate count matches its length")
            } else {
                intersection_pair(&mut pairs, stop)?;
                i
            };
            let Some(tri) = mesh.triangles.get(j).and_then(|t| triangle(mesh, t)) else {
                continue;
            };
            let tlo = tri[0].map2(tri[1], f64::min).map2(tri[2], f64::min);
            let thi = tri[0].map2(tri[1], f64::max).map2(tri[2], f64::max);
            if (0..3).any(|k| thi[k] < lo[k] - tol::ABS || tlo[k] > hi[k] + tol::ABS) {
                continue;
            }
            if let Some(s) = segment_triangle(x0.2, x1.2, tri) {
                let p = add(x0.2, scale(sub(x1.2, x0.2), s));
                if !hits.iter().any(|h| dist(h.4, p) <= chord) {
                    let parameter = x0.1 + (x1.1 - x0.1) * s;
                    hits.push((x0.0, parameter, x0.1, x1.1, p));
                }
            }
        }
        if hits.len() > 10_000 {
            return Err("交点が多すぎます。".into());
        }
    }
    // Mesh triangles are visited in storage order, which is unrelated to where
    // their hits lie along the curve. Sort by curve parameter so reversing the
    // input curve reverses the output points.
    hits.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.total_cmp(&b.1)));
    // The display mesh only locates a hit to within `chord`. Where the hit lies on a plane,
    // cylinder, cone, sphere or torus, move it onto the exact curve/surface crossing.
    let surfaces = analytic_surfaces(b, stop)?;
    let mut out: Vec<P3> = Vec::with_capacity(hits.len());
    for (piece, _, t0, t1, p) in hits {
        stopped(stop)?;
        let q = pieces
            .get(piece)
            .map_or(p, |pc| refine_on_analytic(&surfaces, pc, t0, t1, p, chord));
        if !out.iter().any(|o| dist(*o, q) <= tol::ABS) {
            out.push(q);
        }
    }
    Ok(out)
}

#[cfg(test)]
mod curve_surface_index_tests {
    use super::*;

    fn separated_triangles(count: u32) -> Mesh {
        let mut mesh = Mesh::default();
        for i in 0..count {
            let x = f64::from(i) * 4.;
            let j = i * 3;
            mesh.vertices
                .extend([[x, 0., 0.], [x + 1., 0., 0.], [x, 1., 0.]]);
            mesh.triangles.push([j, j + 1, j + 2]);
        }
        mesh
    }

    fn scan(mesh: &Mesh, lo: P3, hi: P3) -> Vec<usize> {
        mesh.triangles
            .iter()
            .enumerate()
            .filter_map(|(i, t)| {
                let tri = triangle(mesh, t)?;
                let tlo = tri[0].map2(tri[1], f64::min).map2(tri[2], f64::min);
                let thi = tri[0].map2(tri[1], f64::max).map2(tri[2], f64::max);
                (!(0..3).any(|k| thi[k] < lo[k] - tol::ABS || tlo[k] > hi[k] + tol::ABS))
                    .then_some(i)
            })
            .collect()
    }

    #[test]
    fn indexed_candidates_match_original_scan_including_contact() {
        let mut mesh = separated_triangles(1_024);
        mesh.triangles.push([u32::MAX; 3]);
        mesh.triangles.push([0, 1, 2]);
        let index = CurveSurfaceIndex::build(&mesh, &|| false).unwrap().unwrap();
        let mut out = Vec::new();
        for (lo, hi) in [
            ([-2., -2., -1.], [-1., -1., 1.]),
            ([0., 0., -1.], [1., 1., 1.]),
            ([1. + tol::ABS * 0.5, 0., 0.], [1. + tol::ABS * 0.5, 0., 0.]),
            ([2048.25, 0.25, -1.], [2048.25, 0.25, 1.]),
            ([0., 0., 0.], [4097., 1., 0.]),
        ] {
            let mut pairs = 0;
            index
                .query(lo, hi, &mut pairs, &mut out, &|| false)
                .unwrap();
            assert_eq!(out, scan(&mesh, lo, hi));
            if hi[0] - lo[0] < 2. {
                assert!(pairs < mesh.triangles.len() / 8);
            }
        }
        // Same exact triangle-hit function, with stable input ordering.
        let p0 = [2048.25, 0.25, -1.];
        let p1 = [2048.25, 0.25, 1.];
        let mut pairs = 0;
        index
            .query(p0, p1, &mut pairs, &mut out, &|| false)
            .unwrap();
        let hits: Vec<_> = out
            .iter()
            .filter_map(|&i| segment_triangle(p0, p1, triangle(&mesh, &mesh.triangles[i])?))
            .collect();
        assert_eq!(hits, vec![0.5]);
    }

    #[test]
    fn index_retains_cancellation_and_work_limit() {
        let mesh = separated_triangles(128);
        let index = CurveSurfaceIndex::build(&mesh, &|| false).unwrap().unwrap();
        let mut out = Vec::new();
        let mut pairs = limits::MAX_INTERSECTION_PAIRS;
        assert!(
            index
                .query([0.; 3], [1.; 3], &mut pairs, &mut out, &|| false)
                .is_err()
        );
        assert_eq!(
            index.query([0.; 3], [1.; 3], &mut 0, &mut out, &|| true),
            Err(STOPPED.to_owned())
        );
        assert!(CurveSurfaceIndex::build(&mesh, &|| true).is_err());
    }

    #[test]
    #[ignore = "manual timing; no wall-clock assertions"]
    fn curve_surface_candidate_benchmark() {
        use std::time::Instant;
        let mesh = separated_triangles(10_000);
        let queries: Vec<_> = (0..1_000)
            .map(|i| {
                let x = f64::from(i) * 40. + 0.25;
                ([x, 0.25, -1.], [x, 0.25, 1.])
            })
            .collect();
        let now = Instant::now();
        let expected: Vec<_> = queries
            .iter()
            .map(|&(lo, hi)| scan(&mesh, lo, hi))
            .collect();
        let scan_time = now.elapsed();
        let now = Instant::now();
        let index = CurveSurfaceIndex::build(&mesh, &|| false).unwrap().unwrap();
        let build_time = now.elapsed();
        let now = Instant::now();
        let mut pairs = 0;
        let mut out = Vec::new();
        for (&(lo, hi), want) in queries.iter().zip(&expected) {
            index
                .query(lo, hi, &mut pairs, &mut out, &|| false)
                .unwrap();
            assert_eq!(&out, want);
        }
        println!(
            "scan={scan_time:?}, build={build_time:?}, query={:?}, pair tests {} -> {pairs}",
            now.elapsed(),
            mesh.triangles.len() * queries.len()
        );
    }
}

/// The analytic surface of every face of an exact body (`None` for free-form faces).
/// Empty for mesh bodies and for bodies with too many faces to search per hit.
fn analytic_surfaces(b: &BrepValue, stop: Stop) -> R<Vec<sk::FaceSurface>> {
    const MAX_FACES: usize = 2_000;
    if b.body().is_mesh() || b.face_count() > MAX_FACES {
        return Ok(Vec::new());
    }
    kernel("解析曲面の取得", stop, || {
        Ok((0..b.face_count())
            .filter_map(|i| sk::face_surface(b.body(), i))
            .collect())
    })
}

/// Move `p` (a mesh-accurate crossing of a curve segment with the body) to the exact crossing
/// of the curve and the nearest analytic surface, by alternating projection: the surface's
/// nearest point to the curve point, then the curve point nearest that. The result is kept only
/// if it converged to 1e-10 and moved less than two chords; otherwise `p` is returned.
fn refine_on_analytic(
    surfaces: &[sk::FaceSurface],
    piece: &Piece,
    t0: f64,
    t1: f64,
    p: P3,
    chord: f64,
) -> P3 {
    let x0 = v3(p);
    let mut best: Option<(f64, &sk::FaceSurface)> = None;
    for s in surfaces {
        if let Some(q) = s.nearest(x0) {
            let d = q.dist(x0);
            if d.is_finite() && best.is_none_or(|(b, _)| d < b) {
                best = Some((d, s));
            }
        }
    }
    let Some((d0, surface)) = best else {
        return p;
    };
    if d0 > 2. * chord {
        return p;
    }
    let (lo, hi) = (t0.min(t1), t0.max(t1));
    let margin = (hi - lo).max(1e-9);
    let (lo, hi) = ((lo - margin).max(0.), (hi + margin).min(1.));
    // Start at the sampled parameter nearest `p`.
    let mut t = lo;
    let mut best_d = f64::INFINITY;
    for k in 0..=32 {
        let u = lo + (hi - lo) * f64::from(k) / 32.;
        let d = dist(piece.point_at(u), p);
        if d < best_d {
            best_d = d;
            t = u;
        }
    }
    let h = 1e-6;
    for _ in 0..200 {
        let c = piece.point_at(t);
        let Some(q) = surface.nearest(v3(c)) else {
            return p;
        };
        let gap = dist(c, p3(q));
        if gap < 1e-10 {
            return if dist(c, p) <= 2. * chord { c } else { p };
        }
        let d = scale(
            sub(
                piece.point_at((t + h).min(1.)),
                piece.point_at((t - h).max(0.)),
            ),
            1. / (((t + h).min(1.)) - ((t - h).max(0.))),
        );
        let dd = dot(d, d);
        if dd.is_nan() || dd <= 1e-300 {
            return p;
        }
        let step = dot(sub(p3(q), c), d) / dd;
        let next = (t + step).clamp(lo, hi);
        if !next.is_finite() || (next - t).abs() < 1e-16 {
            return p;
        }
        t = next;
    }
    p
}

trait Map2 {
    fn map2(self, o: Self, f: fn(f64, f64) -> f64) -> Self;
}
impl Map2 for P3 {
    fn map2(self, o: Self, f: fn(f64, f64) -> f64) -> Self {
        [f(self[0], o[0]), f(self[1], o[1]), f(self[2], o[2])]
    }
}

/// The segment where two triangles cross, if they do.
///
/// Every side decision uses the certified [`orient3d`](crate::robust_geometry::orient3d)
/// sign of the represented corners (binary64 error-bound filter, then exact
/// expansions, interval filter and exact integer fallback),
/// never a rounded plane distance. Pairs whose boxes are strictly apart, or
/// whose pieces on the planes' common line are exactly disjoint, are rejected
/// before any crossing point is built. Exact ties are handled one way only:
/// coplanar or degenerate pairs and single-point contacts give `None`; a corner
/// exactly on the other plane is returned as itself, so a shared edge comes back
/// with its own endpoints. Only the crossing points inside an edge are rounded:
/// their parameter comes from double-double plane distances and is clamped to
/// that edge.
fn triangle_triangle(t1: [P3; 3], t2: [P3; 3]) -> Option<(P3, P3)> {
    use crate::robust_geometry::{OrientPlane, PlaneEstimate};
    use std::cmp::Ordering::{Equal, Greater, Less};
    // Exact sides of `t`'s corners against `plane`; `None` for non-finite
    // corners. Each plane's minors are prepared once for its three queries.
    let sides = |plane: [P3; 3], t: [P3; 3]| -> Option<[std::cmp::Ordering; 3]> {
        let plane = OrientPlane::new(plane[0], plane[1], plane[2])?;
        Some([plane.side(t[0])?, plane.side(t[1])?, plane.side(t[2])?])
    };
    let separated = |s: [std::cmp::Ordering; 3]| {
        s.iter().all(|&x| x == Greater) || s.iter().all(|&x| x == Less)
    };
    // The part of `t` on the plane of `other`, from exact sides `s`.
    let crossing = |t: [P3; 3], s: [std::cmp::Ordering; 3], other: [P3; 3]| -> Option<(P3, P3)> {
        // Estimated distances only place a point inside an edge whose ends
        // are already certified to lie strictly on opposite sides.
        // Each corner's distance is estimated at most once.
        let plane = PlaneEstimate::new(other[0], other[1], other[2]);
        let mut dist = [None; 3];
        let mut dist_at = |k: usize| *dist[k].get_or_insert_with(|| plane.value(t[k]));
        let mut pts = [[0.; 3]; 3];
        let mut count = 0;
        for k in 0..3 {
            let (a, b) = (k, (k + 1) % 3);
            let (pa, pb) = (t[a], t[b]);
            let (sa, sb) = (s[a], s[b]);
            if sa == Equal {
                pts[count] = pa;
                count += 1;
            } else if sb != Equal && sa != sb {
                let (da, db) = (dist_at(a), dist_at(b));
                let u = da / (da - db);
                let u = if u.is_finite() { u.clamp(0., 1.) } else { 0.5 };
                pts[count] = add(pa, scale(sub(pb, pa), u));
                count += 1;
            }
        }
        (count == 2).then_some((pts[0], pts[1]))
    };
    // Boxes strictly apart on one axis: the triangles cannot even touch.
    // Exact comparisons of represented coordinates; NaN compares false and
    // is refused below like every non-finite corner.
    for i in 0..3 {
        let lo = |t: [P3; 3]| t[0][i].min(t[1][i]).min(t[2][i]);
        let hi = |t: [P3; 3]| t[0][i].max(t[1][i]).max(t[2][i]);
        if hi(t1) < lo(t2) || hi(t2) < lo(t1) {
            return None;
        }
    }
    let s1 = sides(t2, t1)?;
    if separated(s1) {
        return None;
    }
    let s2 = sides(t1, t2)?;
    // All corners on the other plane: coplanar faces or a degenerate triangle.
    if separated(s2) || s1.iter().all(|&x| x == Equal) || s2.iter().all(|&x| x == Equal) {
        return None;
    }
    if !closed_crossing_overlaps(t1, s1, t2, s2) {
        return None;
    }
    let (a0, a1) = crossing(t1, s1, t2)?;
    let (b0, b1) = crossing(t2, s2, t1)?;
    // Both pieces lie on the planes' common line; measure along the longer
    // piece instead of a rounded cross product of two nearly parallel normals.
    let (da, db) = (sub(a1, a0), sub(b1, b0));
    let dir = if dot(da, da) >= dot(db, db) { da } else { db };
    let len2 = dot(dir, dir);
    if len2.is_nan() || len2 <= 0. {
        return None;
    }
    let (ta0, ta1) = (dot(a0, dir), dot(a1, dir));
    let (tb0, tb1) = (dot(b0, dir), dot(b1, dir));
    let (alo, ahi, pa_lo, pa_hi) = if ta0 <= ta1 {
        (ta0, ta1, a0, a1)
    } else {
        (ta1, ta0, a1, a0)
    };
    let (blo, bhi, pb_lo, pb_hi) = if tb0 <= tb1 {
        (tb0, tb1, b0, b1)
    } else {
        (tb1, tb0, b1, b0)
    };
    let lo = if alo >= blo { pa_lo } else { pb_lo };
    let hi = if ahi <= bhi { pa_hi } else { pb_hi };
    (alo.max(blo) < ahi.min(bhi)).then_some((lo, hi))
}

/// Guigue and Devillers' exact overlap test (2003) for two triangles that
/// each straddle or touch the other's plane, neither lying in it: whether the
/// closed pieces of the two triangles on the planes' common line meet.
///
/// `s1` are the sides of `t1`'s corners against `t2`'s plane and `s2` the
/// reverse. Both triangles are relabelled so that the first corner is alone
/// on its side; the pieces then overlap exactly when two further certified
/// orientations are not positive.
fn closed_crossing_overlaps(
    t1: [P3; 3],
    s1: [std::cmp::Ordering; 3],
    t2: [P3; 3],
    s2: [std::cmp::Ordering; 3],
) -> bool {
    use crate::robust_geometry::orient3d_side;
    use std::cmp::Ordering::{Equal, Greater, Less};
    // Rotation (first corner index) and whether the other triangle's last two
    // corners swap, from the sides of one triangle's corners.
    let canonical = |s: [std::cmp::Ordering; 3]| -> (usize, bool) {
        match (s[0], s[1], s[2]) {
            (Greater, Greater, _) => (2, true),
            (Greater, _, Greater) => (1, true),
            (Greater, _, _) => (0, false),
            (Less, Less, _) => (2, false),
            (Less, _, Less) => (1, false),
            (Less, _, _) => (0, true),
            (Equal, Less, Equal | Greater) => (1, true),
            (Equal, Less, Less) => (0, false),
            (Equal, Greater, Greater) => (0, true),
            (Equal, Greater, _) => (1, false),
            (Equal, Equal, Greater) => (2, false),
            (Equal, Equal, _) => (2, true),
        }
    };
    let rotate = |t: [P3; 3], r: usize| [t[r], t[(r + 1) % 3], t[(r + 2) % 3]];
    let (r1, flip2) = canonical(s1);
    let [a, b, c] = rotate(t1, r1);
    let (x, y, z, d2) = if flip2 {
        (t2[0], t2[2], t2[1], [s2[0], s2[2], s2[1]])
    } else {
        (t2[0], t2[1], t2[2], s2)
    };
    // The same relabelling for the second triangle, swapping the first's
    // last two corners instead.
    let (r2, flip1) = canonical(d2);
    let [p2, q2, rr2] = rotate([x, y, z], r2);
    let (p1, q1, rr1) = if flip1 { (a, c, b) } else { (a, b, c) };
    let positive = |p: P3, q: P3, r: P3, s: P3| orient3d_side(p, q, r, s) == Some(Greater);
    !(positive(q1, p2, p1, q2) || positive(p1, p2, rr1, rr2))
}

#[cfg(test)]
mod triangle_triangle_tests;

/// Closed solids: checked fitted intersection curves, or an explicit error.
/// Open sheets: the documented mesh approximation. No silent fallback on solid failure.
pub fn brep_brep(a: &BrepValue, b: &BrepValue, stop: Stop) -> R<Vec<Curve>> {
    if a.is_closed() && b.is_closed() {
        return crate::kernel_ops::exact_intersection(a, b, stop);
    }
    brep_brep_mesh(a, b, stop)
}

mod mesh_intersection_candidates;
use mesh_intersection_candidates::{CellBounds, MeshIntersectionIndex};

/// Curves where two B-reps' surfaces cross, as polylines chained from their display meshes
/// (approximate, within [`tol::chord`]).
pub fn brep_brep_mesh(a: &BrepValue, b: &BrepValue, stop: Stop) -> R<Vec<Curve>> {
    let (ma, mb) = (a.preview(), b.preview());
    let size = a.body().size().max(b.body().size());
    // Keep the old tolerance-dependent grid coverage, but index the occupied
    // cell boxes instead of materializing every cell/triangle membership.
    let cell = (size / 32.).max(tol::ABS * 1000.);
    let index = MeshIntersectionIndex::build(mb, cell, stop)?;
    let mut segments: Vec<(P3, P3)> = Vec::new();
    let mut candidates = Vec::new();
    let mut pairs = 0usize;
    let mut visited_cells = 0usize;
    for t in &ma.triangles {
        stopped(stop)?;
        let Some(tri) = triangle(ma, t) else { continue };
        let bounds = CellBounds::from_triangle(tri, cell);
        let count = bounds.count();
        if count > 4096 {
            return Err("交線の計算に必要な分割が大きすぎます。".into());
        }
        visited_cells = visited_cells.saturating_add(count as usize);
        if visited_cells > limits::MAX_INTERSECTION_PAIRS {
            return Err("交線の空間検索が大きすぎます。".into());
        }
        index.candidates(bounds, &mut candidates, &mut pairs, stop)?;
        for (i, &(_, j)) in candidates.iter().enumerate() {
            if i.is_multiple_of(1024) {
                stopped(stop)?;
            }
            let Some(other) = mb.triangles.get(j).and_then(|u| triangle(mb, u)) else {
                continue;
            };
            if let Some(s) = triangle_triangle(tri, other) {
                segments.push(s);
            }
        }
        if segments.len() > 200_000 {
            return Err("交線が細かすぎます。".into());
        }
    }
    chain_segments(&segments, tol::weld(size) * 100., stop)
}

fn chain_segments(segments: &[(P3, P3)], eps: f64, stop: Stop) -> R<Vec<Curve>> {
    stopped(stop)?;
    let mut points = Vec::with_capacity(segments.len() * 2);
    for (a, b) in segments {
        points.push(*a);
        points.push(*b);
    }
    let (verts, map) = weld(&points, eps);
    let mut adj: HashMap<u32, Vec<u32>> = HashMap::new();
    for pair in map.chunks(2) {
        let (Some(&a), Some(&b)) = (pair.first(), pair.get(1)) else {
            continue;
        };
        if a != b {
            adj.entry(a).or_default().push(b);
            adj.entry(b).or_default().push(a);
        }
    }
    let mut used: std::collections::HashSet<(u32, u32)> = std::collections::HashSet::new();
    let mut curves = Vec::new();
    let mut starts: Vec<u32> = adj.keys().copied().collect();
    // Open chains start at their ends; then closed loops anywhere.
    starts.sort_by_key(|k| (adj.get(k).map_or(0, Vec::len) == 2, *k));
    for s in starts {
        stopped(stop)?;
        let mut path = vec![s];
        let mut cur = s;
        loop {
            let next = adj.get(&cur).and_then(|n| {
                n.iter()
                    .find(|&&m| !used.contains(&(cur.min(m), cur.max(m))))
                    .copied()
            });
            let Some(m) = next else { break };
            used.insert((cur.min(m), cur.max(m)));
            path.push(m);
            cur = m;
            if path.len().is_multiple_of(1024) {
                stopped(stop)?;
            }
            if path.len() > 1_000_000 {
                return Err("交線が長すぎます。".into());
            }
        }
        if path.len() < 2 {
            continue;
        }
        let closed = path.len() > 3 && path.first() == path.last();
        if closed {
            path.pop();
        }
        let pts: Vec<P3> = path
            .iter()
            .filter_map(|&i| verts.get(i as usize).copied())
            .collect();
        curves.push(Curve {
            points: pts,
            closed,
            geometry: None,
        });
    }
    Ok(curves)
}

// ---------------------------------------------------------------------------------------------
// T-spline sheets and sewing (used by `subd`)
// ---------------------------------------------------------------------------------------------

/// A T-spline surface as a surface body of NURBS faces (SolidCraft `tspline_sheet`).
pub fn tspline_body(ts: &solidcraft_geom::tspline::TSpline, stop: Stop) -> R<Body> {
    kernel("T-spline → B-rep", stop, || sk::tspline_sheet(ts))
}

/// Sew surface bodies along coincident edges ([`tol::STITCH`]).
pub fn stitch_bodies(bodies: &[Body], stop: Stop) -> R<BrepValue> {
    let refs: Vec<&Body> = bodies.iter().collect();
    let body = kernel("縫い合わせ", stop, || sk::stitch(&refs, tol::STITCH))?;
    brep(body, stop)
}

#[cfg(test)]
mod native_closure_tests {
    use super::*;

    #[test]
    fn solid_boolean_requires_native_closed_shells_not_just_a_mesh() {
        let go = || false;
        let what = "差（ブーリアン）";
        let solid = sk::box_solid(Vec3::ZERO, Vec3::new(10.0, 10.0, 10.0)).unwrap();
        let sheet = sk::remove_faces(&solid, &[0]).unwrap();
        let tetrahedron = sk::mesh_body(
            &[Vec3::ZERO, Vec3::X, Vec3::Y, Vec3::Z],
            &[[0, 2, 1], [0, 1, 3], [1, 2, 3], [2, 0, 3]],
        )
        .unwrap();
        assert!(tetrahedron.validity().is_empty());
        assert!(require_brep_topology(what, &solid, &go).is_ok());
        assert!(require_brep_topology(what, &sheet, &go).is_err());
        assert!(require_brep_topology(what, &tetrahedron, &go).is_err());
        assert_eq!(
            require_brep_topology(what, &solid, &|| true),
            Err(STOPPED.to_owned())
        );
    }

    #[test]
    fn cancel_after_planning_or_at_publication_preserves_native_body() {
        use std::cell::Cell;
        let sphere = sk::sphere(Vec3::ZERO, 5.).unwrap();
        let cutter = sk::cylinder(Vec3::new(0., 0., -10.), Vec3::Z, 4.875, 20.).unwrap();
        let raw = sk::boolean(&sphere, &cutter, sk::BoolOp::Cut)
            .unwrap()
            .unwrap();
        let chord = tol::body_chord(&raw);
        let native = sk::encode_native_body(&raw).unwrap();
        let reference = Cell::new(0usize);
        let baseline = planned_native_boolean_preview(&raw, chord, &|| {
            reference.set(reference.get() + 1);
            false
        })
        .unwrap()
        .expect("valid recovery control");
        assert!(is_watertight(&baseline));
        let audit = Cell::new(0usize);
        let signed = crate::mesh_fabrication::signed_volume(&baseline, &|| {
            audit.set(audit.get() + 1);
            false
        })
        .unwrap();
        assert!(signed > 0.);
        // Count the final publication guard independently of the baseline's
        // observed count, so deleting the guard cannot shift the test earlier.
        let last = audit.get() + 9;
        assert_eq!(reference.get(), last, "independently counted phase drift");
        // Plan complete, evaluation complete, weld complete, audit entry, publication.
        for phase in [3, 5, 6, 7, last] {
            let seen = Cell::new(0usize);
            let stopped = planned_native_boolean_preview(&raw, chord, &|| {
                seen.set(seen.get() + 1);
                seen.get() == phase
            });
            assert_eq!(seen.get(), phase);
            assert_eq!(stopped.unwrap_err(), STOPPED);
            assert_eq!(sk::encode_native_body(&raw).unwrap(), native);
        }
    }
}

#[cfg(test)]
mod exchange_budget_tests {
    use super::*;

    #[test]
    fn exchange_face_budget_is_inclusive_and_overflow_safe() {
        let go = || false;
        assert!(check_exchange_faces([limits::MAX_EXCHANGE_FACES].into_iter(), &go).is_ok());
        assert!(check_exchange_faces([limits::MAX_EXCHANGE_FACES, 1].into_iter(), &go).is_err());
        assert!(check_exchange_faces([usize::MAX, 1].into_iter(), &go).is_err());
        assert_eq!(
            check_exchange_faces([1].into_iter(), &|| true),
            Err(STOPPED.to_owned())
        );
    }

    #[test]
    fn aggregate_preview_budget_rejects_each_limit_without_mutation() {
        let mut budget = ExchangePreviewBudget::default();
        assert!(
            budget
                .add(
                    limits::MAX_EXCHANGE_TRIANGLES,
                    limits::MAX_EXCHANGE_VERTICES
                )
                .is_ok()
        );
        assert!(budget.add(1, 0).is_err());
        assert!(budget.add(0, 1).is_err());
        assert!(budget.add(usize::MAX, usize::MAX).is_err());
        assert_eq!(budget.triangles, limits::MAX_EXCHANGE_TRIANGLES);
        assert_eq!(budget.vertices, limits::MAX_EXCHANGE_VERTICES);
        assert!(budget.add(0, 0).is_ok());
    }
}

#[cfg(test)]
mod intersection_local_refinement_tests {
    use super::*;

    fn make_curve(points: Vec<P3>) -> Curve {
        curve_value(
            CurveGeometry::nurbs(NurbsCurve::bezier(points).unwrap()),
            &|| false,
        )
        .unwrap()
    }

    #[test]
    fn shallow_curve_curve_crossing_keeps_the_middle_at_large_translations() {
        let l = 2_f64.powi(18);
        for origin in [0., 2_f64.powi(18)] {
            for h in [2_f64.powi(-8), 2_f64.powi(-16), 2_f64.powi(-24)] {
                let a = make_curve(vec![[origin, 0., 0.], [origin + l, 0., 0.]]);
                let b = make_curve(vec![[origin, -h, 0.], [origin + l, h, 0.]]);
                let expected = [origin + l * 0.5, 0., 0.];
                for (x, y) in [(&a, &b), (&b, &a)] {
                    let hits = curve_curve(x, y, &|| false).unwrap();
                    assert_eq!(hits.len(), 1, "{hits:?}");
                    assert!(dist(hits[0], expected) <= 1e-7, "{hits:?}");
                }
            }
        }
    }

    fn quadratic(a: f64, b: f64, scale: f64, x0: f64, offset: f64) -> Curve {
        make_curve(vec![
            [x0, offset + scale * a * b, 0.],
            [x0 + 0.5, offset + scale * (a * b - 0.5 * (a + b)), 0.],
            [x0 + 1., offset + scale * (1. - a) * (1. - b), 0.],
        ])
    }

    #[test]
    fn native_plane_tangency_close_pair_and_overlap_are_distinct() {
        let a = 0.375;
        for scale in [2_f64.powi(-30), 1., 2_f64.powi(16)] {
            let tangent = quadratic(a, a, scale, 0., 0.);
            let hits =
                curve_plane_contacts(&tangent, [0.; 3], [0., 1., 0.], scale * 1e-12, &|| false)
                    .unwrap();
            assert_eq!(hits.contacts.len(), 1, "{hits:?}");
            assert!((hits.contacts[0].parameter - a).abs() <= 1e-9);
            assert!(hits.overlap_pieces.is_empty());

            let b = a + 2_f64.powi(-16);
            let crossing = quadratic(a, b, scale, 0., 0.);
            let hits =
                curve_plane_contacts(&crossing, [0.; 3], [0., 1., 0.], scale * 1e-12, &|| false)
                    .unwrap();
            assert_eq!(hits.contacts.len(), 2, "{hits:?}");
            for (contact, want) in hits.contacts.iter().zip([a, b]) {
                assert!((contact.parameter - want).abs() < 1e-7, "{contact:?}");
            }

            let miss = quadratic(a, a, scale, 0., scale * 2_f64.powi(-20));
            let hits = curve_plane_contacts(&miss, [0.; 3], [0., 1., 0.], scale * 1e-12, &|| false)
                .unwrap();
            assert!(hits.contacts.is_empty(), "{hits:?}");
        }
        let coincident = make_curve(vec![[0., 0., 0.], [1., 0., 0.], [2., 0., 0.]]);
        let hits = curve_plane_contacts(&coincident, [0.; 3], [0., 1., 0.], 0., &|| false).unwrap();
        assert!(hits.contacts.is_empty());
        assert_eq!(hits.overlap_pieces, vec![0]);
        assert!(curve_plane_contacts(&coincident, [0.; 3], [0.; 3], 0., &|| false).is_err());
        assert!(curve_plane_contacts(&coincident, [0.; 3], [0., 1., 0.], 0., &|| true).is_err());
    }

    #[test]
    fn rational_quarter_circle_plane_contact_and_reversal() {
        let curve = NurbsCurve::new(
            2,
            vec![[1., 0., 0.], [1., 1., 0.], [0., 1., 0.]],
            vec![1., std::f64::consts::FRAC_1_SQRT_2, 1.],
            vec![0., 0., 0., 1., 1., 1.],
        )
        .unwrap();
        let geometry = CurveGeometry::nurbs(curve);
        let mut params = Vec::new();
        for g in [geometry.clone(), geometry.reversed()] {
            let c = curve_value(g, &|| false).unwrap();
            let report =
                curve_plane_contacts(&c, [0.5, 0., 0.], [1., 0., 0.], 1e-10, &|| false).unwrap();
            assert_eq!(report.contacts.len(), 1, "{report:?}");
            let hit = &report.contacts[0];
            assert!((hit.point[0] - 0.5).abs() < 1e-10);
            assert!((hit.point[1] - 0.75_f64.sqrt()).abs() < 1e-10);
            params.push(hit.parameter);
            let tangent =
                curve_plane_contacts(&c, [1., 0., 0.], [1., 0., 0.], 1e-10, &|| false).unwrap();
            assert_eq!(tangent.contacts.len(), 1, "{tangent:?}");
            assert!(tangent.overlap_pieces.is_empty());
        }
        assert!((params[0] + params[1] - 1.).abs() < 1e-10);
    }

    fn analytic_campaign(count: usize) -> (usize, f64, usize) {
        let mut seed = 0xa146_b95d_321f_10ab_u64;
        let mut next = || {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
            ((seed >> 32) % 1023 + 1) as f64 / 1024.
        };
        let mut successes = 0;
        let mut max_residual = 0_f64;
        let mut work = 0;
        for i in 0..count {
            let r = next();
            let s = next();
            if r == s {
                continue;
            }
            let (a, b) = (r.min(s), r.max(s));
            let scale = 2_f64.powi((i % 37) as i32 - 20);
            let x0 = if i % 2 == 0 { 0. } else { 2_f64.powi(18) };
            let curve = quadratic(a, b, scale, x0, 0.);
            let result =
                curve_plane_contacts(&curve, [0.; 3], [0., 1., 0.], scale * 1e-10, &|| false)
                    .unwrap();
            assert_eq!(result.contacts.len(), 2, "roots {a}, {b}: {result:?}");
            for (hit, want) in result.contacts.iter().zip([a, b]) {
                assert!((hit.parameter - want).abs() < 1e-8, "{hit:?}");
                assert!((hit.point[0] - x0 - want).abs() < 1e-7, "{hit:?}");
                max_residual = max_residual.max(hit.residual);
            }
            work += result.evaluations;
            successes += 1;
        }
        (successes, max_residual, work)
    }

    #[test]
    fn native_plane_roots_match_seeded_analytic_quadratics() {
        let (successes, _, _) = analytic_campaign(512);
        assert!(successes >= 500);
    }

    /// cargo test --release --lib plane_intersection_benchmark -- --ignored --nocapture
    #[test]
    #[ignore = "manual timing in release mode"]
    fn plane_intersection_benchmark() {
        let start = std::time::Instant::now();
        let (successes, max_residual, work) = analytic_campaign(4096);
        eprintln!(
            "successes={successes}, max residual={max_residual:e}, evaluations={work}, elapsed={:?}",
            start.elapsed()
        );
    }
}

#[cfg(test)]
mod boolean_preview_reuse_tests {
    use super::*;
    use sk::history::FaceOrigin;
    use std::cell::Cell;

    fn stack_of_boxes(pieces: usize) -> BrepValue {
        let parts: Vec<_> = (0..pieces)
            .map(|i| {
                let base = Vec3::new((i % 8) as f64 * 4., (i / 8) as f64 * 6., 0.);
                sk::box_solid(base, base + Vec3::new(1., 2., 3.)).unwrap()
            })
            .collect();
        let body = if pieces == 1 {
            parts.into_iter().next().unwrap()
        } else {
            sk::join_apart(&parts).unwrap().unwrap()
        };
        assert_eq!(
            (body.shell_count(), body.face_count()),
            (pieces, pieces * 6)
        );
        let value = brep(body, &|| false).unwrap();
        assert!(value.native_is_closed() && value.is_closed() && value.mesh_is_watertight());
        assert!((mesh_volume(value.preview()) - pieces as f64 * 6.).abs() < 1e-9);
        value
    }

    fn assert_result(
        result: &BrepValue,
        stock: &BrepValue,
        tool: &BrepValue,
        expected: f64,
        occupancy: [bool; 4],
    ) {
        let body = result.body();
        assert!(result.is_closed() && result.native_is_closed() && !body.is_mesh());
        assert!(result.mesh_is_watertight());
        assert_eq!(body.shell_count(), 1);
        assert!((sk::measure_volume(body).unwrap() - expected).abs() < 1e-6);
        assert!((mesh_volume(result.preview()) - expected).abs() < 1e-6);
        let mesh = body.tessellate_with(0.01, true).unwrap();
        let points = [
            Vec3::new(0., 0., 4.),
            Vec3::new(6.5, 0., 4.),
            Vec3::new(5., 0., 4.),
            Vec3::new(8., 0., 4.),
        ];
        assert_eq!(points.map(|point| mesh.contains(point)), occupancy);
        let history = body
            .history()
            .expect("real planar Boolean must expose lineage");
        assert_eq!(history.operands, 2);
        history.check(body, &[stock.body(), tool.body()]).unwrap();
        for operand in [0, 1] {
            assert!(
                history.faces.iter().flat_map(|f| &f.origins).any(|origin| {
                    matches!(origin, FaceOrigin::Face { operand: source, .. } if *source == operand)
                }),
                "no native face ancestry from operand {operand}"
            );
        }
        assert!(!history.edges.is_empty());
    }

    fn assert_exact_parity(old: &BrepValue, new: &BrepValue) {
        assert_eq!(
            old.body().inspection_topology().unwrap(),
            new.body().inspection_topology().unwrap()
        );
        assert_eq!(old.body().history(), new.body().history());
        assert_eq!(old.body().face_sources(), new.body().face_sources());
        assert_eq!(
            mesh_volume(old.preview()).to_bits(),
            mesh_volume(new.preview()).to_bits()
        );
        assert_eq!(old.recovered_boolean_preview, new.recovered_boolean_preview);
    }

    #[test]
    fn production_difference_reuses_only_a_witnessed_plain_native_display() {
        let go = || false;
        let one = box_solid(12., 10., 8., &go).unwrap();
        let many = stack_of_boxes(64);
        let tool = box_solid(4., 6., 4., &go).unwrap();
        let overlap = translate(&tool, [5., 1., 2.], &go).unwrap();
        let distant = translate(&tool, [501., 1., 2.], &go).unwrap();
        let lookalike = box_solid(12., 10., 8., &go).unwrap();
        assert!(
            !one.body()
                .shares_plain_native_display_source(lookalike.body())
        );
        let moved = translate(&one, [10., 0., 0.], &go).unwrap();
        assert!(!one.body().shares_plain_native_display_source(moved.body()));
        let split = one
            .body()
            .clone()
            .with_split_lines(Some(Arc::new(vec![vec![Vec3::ZERO, Vec3::X]])));
        assert!(one.body().same_shape(&split));
        assert!(!one.body().shares_plain_native_display_source(&split));
        for (label, stock, other, want, reuse) in [
            ("distant-box", &one, &distant, 960., true),
            ("overlap-box", &one, &overlap, 888., false),
            ("distant-compound", &many, &distant, 384., true),
        ] {
            let original = sk::encode_native_body(stock.body()).unwrap();
            let control =
                boolean_with_native_preview_policy(stock, other, Bool::Difference, false, &go)
                    .unwrap();
            let polls = Cell::new(0usize);
            let actual = boolean(stock, other, Bool::Difference, &|| {
                polls.set(polls.get() + 1);
                false
            })
            .unwrap();
            assert_eq!(actual, control, "{label} welded display or validity");
            assert_exact_parity(&control, &actual);
            assert_eq!(
                Arc::ptr_eq(actual.preview(), stock.preview()),
                reuse,
                "{label}"
            );
            assert!(
                !Arc::ptr_eq(control.preview(), stock.preview()),
                "{label} control must rebuild"
            );
            assert!((sk::measure_volume(actual.body()).unwrap() - want).abs() < 1e-6);
            assert!(actual.body().history().is_some_and(|h| {
                h.check(actual.body(), &[stock.body(), other.body()])
                    .is_ok()
            }));
            if label == "overlap-box" {
                assert_result(&actual, stock, other, want, [true, false, false, false]);
            }
            for boundary in [1, polls.get()] {
                let seen = Cell::new(0usize);
                let stopped = boolean(stock, other, Bool::Difference, &|| {
                    seen.set(seen.get() + 1);
                    seen.get() >= boundary
                });
                assert_eq!(stopped.unwrap_err(), STOPPED);
                assert!(seen.get() >= boundary);
            }
            let retry = boolean(stock, other, Bool::Difference, &go).unwrap();
            assert_exact_parity(&control, &retry);
            assert_eq!(retry, control);
            assert_eq!(original, sk::encode_native_body(stock.body()).unwrap());
        }

        let mut recovered = one.clone();
        recovered.recovered_boolean_preview = true;
        let plain = boolean(&recovered, &distant, Bool::Difference, &go).unwrap();
        assert!(!Arc::ptr_eq(plain.preview(), recovered.preview()));
        let joined = boolean(&one, &overlap, Bool::Union, &go).unwrap();
        let overlap_region = boolean(&one, &overlap, Bool::Intersection, &go).unwrap();
        assert!(!Arc::ptr_eq(joined.preview(), one.preview()));
        assert!(!Arc::ptr_eq(overlap_region.preview(), one.preview()));
    }
}
