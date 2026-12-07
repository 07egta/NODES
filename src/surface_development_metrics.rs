//! Intrinsic metric audit for physical surface development patterns.
//!
//! A flat chart's 2D edges are compared with the lengths of the corresponding
//! straight UV paths evaluated on the source surface, not with 3D chords.
//! Areas are compared against integrals of |Su × Sv| over source UV triangles.
//! This is independent of the flattening solver and rendering tessellation.
use crate::surface_kernel::Surface;
use std::collections::{BTreeMap, BTreeSet};

pub type Point2 = [f64; 2];
type Point3 = [f64; 3];
type R<T> = Result<T, String>;

const MAX_VERTICES: usize = 8_192;
const MAX_TRIANGLES: usize = 8_192;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EdgeMetric {
    pub vertices: [usize; 2],
    pub boundary: bool,
    pub source_length_estimate: f64,
    pub flat_length: f64,
    /// Flat/source - 1, positive when the flat pattern is longer.
    pub relative_strain: f64,
    /// Absolute coarse/fine quadrature difference, not a certified error bound.
    pub quadrature_difference: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TriangleMetric {
    pub vertices: [usize; 3],
    pub source_area_estimate: f64,
    pub flat_area: f64,
    pub relative_strain: f64,
    pub quadrature_difference: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct MetricAudit {
    pub edges: Vec<EdgeMetric>,
    pub triangles: Vec<TriangleMetric>,
    pub source_area_estimate: f64,
    pub flat_area: f64,
    pub relative_area_change: f64,
    pub max_edge_stretch: f64,
    pub max_edge_compression: f64,
    pub rms_edge_strain: f64,
    pub max_abs_boundary_strain: f64,
    pub max_abs_triangle_area_strain: f64,
    pub max_relative_length_quadrature_difference: f64,
    pub max_relative_area_quadrature_difference: f64,
}

fn check(stop: &dyn Fn() -> bool) -> R<()> {
    if stop() {
        Err("曲面展開の歪み評価を停止しました。".into())
    } else {
        Ok(())
    }
}

fn sub(a: Point2, b: Point2) -> Point2 {
    [a[0] - b[0], a[1] - b[1]]
}

fn norm(a: Point2) -> f64 {
    a[0].hypot(a[1])
}

fn norm3(a: Point3) -> f64 {
    a[0].hypot(a[1]).hypot(a[2])
}

fn difference_of_products(a: f64, b: f64, c: f64, d: f64) -> f64 {
    let cd = c * d;
    a.mul_add(b, -cd) + (-c).mul_add(d, cd)
}

fn cross(a: Point3, b: Point3) -> Point3 {
    [
        difference_of_products(a[1], b[2], a[2], b[1]),
        difference_of_products(a[2], b[0], a[0], b[2]),
        difference_of_products(a[0], b[1], a[1], b[0]),
    ]
}

fn orient(a: Point2, b: Point2, c: Point2) -> f64 {
    let ab = sub(b, a);
    let ac = sub(c, a);
    difference_of_products(ab[0], ac[1], ab[1], ac[0])
}

fn lerp(a: Point2, b: Point2, t: f64) -> Point2 {
    std::array::from_fn(|k| (b[k] - a[k]).mul_add(t, a[k]))
}

fn finite_positive(x: f64) -> R<f64> {
    if x.is_finite() && x > 0. {
        Ok(x)
    } else {
        Err("展開領域に縮退または無効な長さ・面積があります。".into())
    }
}

fn density(surface: &Surface, uv: Point2) -> R<f64> {
    let s = surface.evaluate(uv[0], uv[1])?;
    let a = norm3(cross(s.du, s.dv));
    let scale = norm3(s.du) * norm3(s.dv);
    if !scale.is_finite() || scale == 0. || a <= scale * 1e-12 {
        return Err("曲面展開の積分点にUV特異点があります。".into());
    }
    finite_positive(a)
}

/// Three-point Gauss-Legendre integration of the metric along a UV segment.
/// In particular, cylinder circumference is not underestimated by a chord.
fn edge_integral(surface: &Surface, a: Point2, b: Point2) -> R<f64> {
    let d = sub(b, a);
    let q = (3_f64 / 5.).sqrt() * 0.5;
    let mut sum = 0.;
    for (t, weight) in [(0.5 - q, 5. / 18.), (0.5, 4. / 9.), (0.5 + q, 5. / 18.)] {
        let [u, v] = lerp(a, b, t);
        let s = surface.evaluate(u, v)?;
        let tangent = std::array::from_fn(|k| s.du[k].mul_add(d[0], s.dv[k] * d[1]));
        sum += weight * norm3(tangent);
    }
    finite_positive(sum)
}

fn edge_refined(surface: &Surface, a: Point2, b: Point2) -> R<(f64, f64)> {
    let coarse = edge_integral(surface, a, b)?;
    let m = lerp(a, b, 0.5);
    let fine = finite_positive(edge_integral(surface, a, m)? + edge_integral(surface, m, b)?)?;
    Ok((fine, (fine - coarse).abs()))
}

/// Degree-two barycentric quadrature, exact for a linear Jacobian density.
fn area_integral(surface: &Surface, [a, b, c]: [Point2; 3]) -> R<f64> {
    let mut sum = 0.;
    for w in [[2. / 3., 1. / 6.], [1. / 6., 2. / 3.], [1. / 6., 1. / 6.]] {
        let p = std::array::from_fn(|k| {
            (b[k] - a[k]).mul_add(w[0], (c[k] - a[k]).mul_add(w[1], a[k]))
        });
        sum += density(surface, p)?;
    }
    finite_positive(orient(a, b, c) * sum / 6.)
}

fn area_refined(surface: &Surface, [a, b, c]: [Point2; 3]) -> R<(f64, f64)> {
    let coarse = area_integral(surface, [a, b, c])?;
    let ab = lerp(a, b, 0.5);
    let bc = lerp(b, c, 0.5);
    let ca = lerp(c, a, 0.5);
    let mut fine = 0.;
    for triangle in [[a, ab, ca], [ab, b, bc], [ca, bc, c], [ab, bc, ca]] {
        fine += area_integral(surface, triangle)?;
    }
    Ok((finite_positive(fine)?, (fine - coarse).abs()))
}

/// Audit matching source UV and physical-size flat vertices with identical
/// triangle connectivity. Seams must already be cut (distinct vertex IDs).
///
/// Returns intrinsic length/area estimates, including per-element signed
/// strain and a coarse/fine quadrature difference. The quadrature difference
/// is not a guaranteed error bound; refine the source chart if it is large.
/// This verifies local metric changes, not global pattern injectivity or
/// arbitrary trim/atlas topology. Both UV and flat triangles must be
/// consistently counterclockwise. The caller owns seam and overlap checks.
pub fn audit_surface_metric(
    surface: &Surface,
    source_uv: &[Point2],
    flat: &[Point2],
    triangles: &[[usize; 3]],
    stop: &dyn Fn() -> bool,
) -> R<MetricAudit> {
    check(stop)?;
    if source_uv.len() != flat.len()
        || source_uv.len() > MAX_VERTICES
        || triangles.is_empty()
        || triangles.len() > MAX_TRIANGLES
        || source_uv.iter().flatten().any(|x| !(0.0..=1.0).contains(x))
        || flat.iter().flatten().any(|x| !x.is_finite())
    {
        return Err("展開歪みの入力配列、UVまたはサイズ上限が無効です。".into());
    }
    // Unique edges in deterministic order; retain the direction of their first
    // use to catch inconsistent connectivity instead of double-counting it.
    let mut edge_uses = BTreeMap::<[usize; 2], (usize, bool)>::new();
    let mut unique_triangles = BTreeSet::new();
    let mut triangle_metrics = Vec::with_capacity(triangles.len());
    let mut source_area = 0.;
    let mut flat_area = 0.;
    let mut max_area_strain: f64 = 0.;
    let mut max_area_quadrature: f64 = 0.;
    for &ids in triangles {
        check(stop)?;
        if ids.iter().any(|&i| i >= source_uv.len()) {
            return Err("展開歪みの三角形インデックスが範囲外です。".into());
        }
        let mut key = ids;
        key.sort_unstable();
        if key[0] == key[1] || key[1] == key[2] || !unique_triangles.insert(key) {
            return Err("重複または縮退した展開三角形です。".into());
        }
        let [a, b, c] = ids;
        let uv = ids.map(|i| source_uv[i]);
        finite_positive(orient(uv[0], uv[1], uv[2]))?;
        let area = finite_positive(orient(flat[a], flat[b], flat[c]) * 0.5)?;
        let (source, difference) = area_refined(surface, uv)?;
        let strain = area / source - 1.;
        source_area += source;
        flat_area += area;
        max_area_strain = max_area_strain.max(strain.abs());
        max_area_quadrature = max_area_quadrature.max(difference / source);
        triangle_metrics.push(TriangleMetric {
            vertices: ids,
            source_area_estimate: source,
            flat_area: area,
            relative_strain: strain,
            quadrature_difference: difference,
        });
        for (i, j) in [(a, b), (b, c), (c, a)] {
            let ascending = i < j;
            let key = [i.min(j), i.max(j)];
            let usage = edge_uses.entry(key).or_insert((0, ascending));
            if usage.0 >= 2 || (usage.0 == 1 && usage.1 == ascending) {
                return Err("展開三角形の共有辺の向きまたは接続が無効です。".into());
            }
            usage.0 += 1;
        }
    }
    let mut edges = Vec::with_capacity(edge_uses.len());
    let mut max_stretch: f64 = 0.;
    let mut max_compression: f64 = 0.;
    let mut squared = 0.;
    let mut max_boundary: f64 = 0.;
    let mut max_edge_quadrature: f64 = 0.;
    for (ids, (count, _)) in edge_uses {
        check(stop)?;
        let [a, b] = ids;
        let (source, difference) = edge_refined(surface, source_uv[a], source_uv[b])?;
        let length = finite_positive(norm(sub(flat[a], flat[b])))?;
        let strain = length / source - 1.;
        let boundary = count == 1;
        max_stretch = max_stretch.max(strain);
        max_compression = max_compression.max(-strain);
        squared += strain * strain;
        max_edge_quadrature = max_edge_quadrature.max(difference / source);
        if boundary {
            max_boundary = max_boundary.max(strain.abs());
        }
        edges.push(EdgeMetric {
            vertices: ids,
            boundary,
            source_length_estimate: source,
            flat_length: length,
            relative_strain: strain,
            quadrature_difference: difference,
        });
    }
    let result = MetricAudit {
        source_area_estimate: source_area,
        flat_area,
        relative_area_change: flat_area / source_area - 1.,
        max_edge_stretch: max_stretch,
        max_edge_compression: max_compression,
        rms_edge_strain: (squared / edges.len() as f64).sqrt(),
        max_abs_boundary_strain: max_boundary,
        max_abs_triangle_area_strain: max_area_strain,
        max_relative_length_quadrature_difference: max_edge_quadrature,
        max_relative_area_quadrature_difference: max_area_quadrature,
        triangles: triangle_metrics,
        edges,
    };
    if ![
        result.source_area_estimate,
        result.flat_area,
        result.relative_area_change,
        result.max_edge_stretch,
        result.max_edge_compression,
        result.rms_edge_strain,
        result.max_abs_boundary_strain,
        result.max_abs_triangle_area_strain,
        result.max_relative_length_quadrature_difference,
        result.max_relative_area_quadrature_difference,
    ]
    .iter()
    .all(|x| x.is_finite())
    {
        return Err("展開歪みの集計が有限値になりません。".into());
    }
    check(stop)?;
    Ok(result)
}
