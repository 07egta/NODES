//! Node-local mass-property output contract for #1046.
//!
//! This consumes existing numerical kernels; it does not register graph ports or
//! change the legacy scalar nodes. Surface and volume centroids are distinct.
use crate::data_tree::validate_topology;
use crate::engine::cancelled;
use crate::kernel_bridge as kb;
use crate::model::{DataType, Mesh, NodeKind as K, Tree, Value};
use crate::multi_port::{OutputPort, PortId};

/// Keep the legacy primary and XYZ projection identifiers reserved.
pub const MEASURE_PORT: PortId = 4;
pub const CENTROID_PORT: PortId = 5;

fn label(kind: K) -> Option<&'static str> {
    match kind {
        K::MeshArea
        | K::MeshCenter
        | K::CurveArea
        | K::CurveAreaCentroid
        | K::SurfaceArea
        | K::BrepArea
        | K::ExactArea => Some("Area"),
        K::MeshVolume | K::MeshVolumeCentroid | K::BrepVolume | K::ExactVolume => Some("Volume"),
        _ => None,
    }
}

/// Component order, independent of the legacy single-output node's type.
pub fn ports(kind: K) -> Vec<OutputPort> {
    let Some(label) = label(kind) else {
        return Vec::new();
    };
    vec![
        OutputPort {
            id: MEASURE_PORT,
            label,
            kind: DataType::Number,
        },
        OutputPort {
            id: CENTROID_PORT,
            label: "Centroid",
            kind: DataType::Point,
        },
    ]
}

type Pair = (f64, [f64; 3]);

fn mesh_volume(mesh: &Mesh, stop: kb::Stop<'_>) -> Result<Pair, String> {
    // The existing indexed topology audit rejects open, degenerate, or
    // inconsistently wound shells. Keep the signed result, including reversal.
    let volume = crate::mesh_fabrication::signed_volume(mesh, stop)?;
    cancelled(stop)?;
    // Use the existing mass-properties implementation for the centroid. Its
    // local origin is a referenced vertex rather than an unused vertex.
    let geometry = solidcraft_geom::Mesh {
        positions: mesh
            .vertices
            .iter()
            .map(|p| solidcraft_geom::Vec3::new(p[0], p[1], p[2]))
            .collect(),
        triangles: mesh.triangles.clone(),
        ..Default::default()
    };
    let mass = geometry.mass_properties();
    cancelled(stop)?;
    let mass = mass.ok_or("体積重心を求められません。")?;
    // The two existing kernels use different summation strategies. Never
    // publish a plausible-looking centroid when their volumes disagree.
    if (volume.abs() - mass.volume).abs() > 1e-8 * volume.abs().max(mass.volume) {
        return Err("体積と重心の求積結果が一致しません。".into());
    }
    Ok((volume, kb::p3(mass.centroid)))
}

fn native_area(b: &kb::BrepValue, stop: kb::Stop<'_>) -> Result<Pair, String> {
    // Do not substitute the legacy ExactCentroid (volume for a closed body),
    // nor silently use the viewport mesh for an unsupported curved surface.
    let area = b.body().certified_planar_area(stop);
    cancelled(stop)?;
    let Some(area) = area else {
        let mass = crate::kernel_ops::quadrature(b, stop)?
            .map_err(|why| format!("この B-rep の面積重心は認定できません（{why}）。"))?;
        return Ok((mass.area, kb::p3(mass.area_centroid)));
    };
    let center = b.body().certified_planar_area_centroid(stop);
    cancelled(stop)?;
    let center = center.ok_or("この B-rep の面積重心は認定できません。")?;
    Ok((area, kb::p3(center)))
}

fn native_volume(b: &kb::BrepValue, stop: kb::Stop<'_>) -> Result<Pair, String> {
    // The raw mass API keeps the signed volume. The legacy ExactVolume and
    // kernel_ops::mass_properties intentionally take abs(); leave them alone.
    if b.body().is_mesh() || !b.is_closed() || !b.native_is_closed() {
        return Err("体積には閉じた厳密 B-rep が必要です。".into());
    }
    if !crate::kernel_ops::polyhedron(b, stop)?
        && let Ok(mass) = crate::kernel_ops::quadrature(b, stop)?
        && let Some(centroid) = mass.volume_centroid
    {
        return Ok((mass.volume, kb::p3(centroid)));
    }
    let mass = kb::kernel("体積と重心", stop, || {
        solidcraft_kernel::measure_mass(b.body())
    })?;
    // The underlying kernel substitutes the bounding-box center when the
    // signed first-moment divisor is too small. Do not publish that fallback.
    if mass.volume.abs() <= 1e-12 {
        return Err("体積がほぼ 0 です。".into());
    }
    Ok((mass.volume, kb::p3(mass.centroid)))
}

fn measure(kind: K, value: &Value, stop: kb::Stop<'_>) -> Result<Pair, String> {
    cancelled(stop)?;
    let pair = match (kind, value) {
        (K::MeshArea | K::MeshCenter, Value::Mesh(mesh)) => {
            crate::mesh_fabrication::area_center(mesh, stop)?
        }
        (K::MeshVolume | K::MeshVolumeCentroid, Value::Mesh(mesh)) => mesh_volume(mesh, stop)?,
        (K::ExactArea, Value::Brep(b)) => native_area(b, stop)?,
        (K::ExactVolume, Value::Brep(b)) => native_volume(b, stop)?,
        (K::CurveArea | K::CurveAreaCentroid, Value::Curve(curve)) => {
            // The existing planar profile/patch path checks closure and
            // planarity; certification rejects invalid or unsupported trims.
            let patch = crate::kernel_ops::planar_patch(curve, stop)?;
            native_area(&patch, stop)?
        }
        (K::SurfaceArea, Value::Surface(surface)) => {
            let geometry = surface.geometry();
            if !matches!(
                geometry.exact_form()?,
                crate::surface_kernel::ExactSurface::Plane { .. }
            ) {
                return Err("この曲面の面積重心は未対応です。".into());
            }
            // For an affine plane patch the parameter midpoint is its area
            // centroid, and the existing area method is analytic.
            (geometry.area(32, stop)?, geometry.evaluate(0.5, 0.5)?.point)
        }
        (K::BrepArea | K::BrepVolume, Value::Solid(solid)) => {
            // ClosedSolid is the legacy axis-aligned box type. Its exact
            // planar face triangles have the same surface and volume center.
            let (_, center) = crate::mesh_fabrication::area_center(solid.preview(), stop)?;
            let size = if kind == K::BrepArea {
                solid.area()
            } else {
                solid.volume()
            };
            (size, center)
        }
        _ => return Err("求積ノードの入力形状が一致しません。".into()),
    };
    cancelled(stop)?;
    let (size, center) = pair;
    if !size.is_finite()
        || size == 0.
        || (label(kind) == Some("Area") && size < 0.)
        || center.iter().any(|x| !x.is_finite())
    {
        return Err("有限で退化していない求積結果が必要です。".into());
    }
    Ok(pair)
}

/// One geometry input after input transforms; one value on each output for
/// every valid input item. Preserve sparse/empty paths and item order.
/// Errors are atomic because the present grouped contract cannot express a
/// per-item null. No fabricated zero centroid or partially shifted lane.
pub fn solve(kind: K, input: &Tree, stop: kb::Stop<'_>) -> Result<Vec<(OutputPort, Tree)>, String> {
    cancelled(stop)?;
    let descriptors = ports(kind);
    if descriptors.is_empty() {
        return Err("求積の複数出力に未対応のノードです。".into());
    }
    validate_topology(input)?;
    let mut measures = Tree::default();
    let mut centroids = Tree::default();
    for (path, values) in &input.branches {
        cancelled(stop)?;
        let mut sizes = Vec::with_capacity(values.len());
        let mut centers = Vec::with_capacity(values.len());
        for value in values {
            let (size, center) = measure(kind, value, stop)?;
            sizes.push(Value::Number(size));
            centers.push(Value::Point(center));
        }
        measures.branches.insert(path.clone(), sizes);
        centroids.branches.insert(path.clone(), centers);
    }
    validate_topology(&measures)?;
    validate_topology(&centroids)?;
    cancelled(stop)?;
    Ok(descriptors.into_iter().zip([measures, centroids]).collect())
}
