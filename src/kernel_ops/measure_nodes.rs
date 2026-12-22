//! Measuring nodes: analytic formulas first, then quadrature on the trimmed faces, and only
//! then the tessellated measurement, which is always reported as approximate.
use super::{P3, mass_properties};
use crate::kernel_bridge::{self as kb, BrepValue, R, Stop, p3, stopped};
use crate::model::Value;
use solidcraft_kernel::QuadratureMass;
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

/// Quadrature must agree with the independent tessellated measurement this closely; a larger
/// gap means a face was read wrongly.
const AGREEMENT: f64 = 5e-3;
const MAX_NOTES: usize = 65_536;

type Key = [u64; 3];

fn notes() -> &'static Mutex<HashMap<Key, String>> {
    static NOTES: OnceLock<Mutex<HashMap<Key, String>>> = OnceLock::new();
    NOTES.get_or_init(Default::default)
}

fn key(value: &Value) -> Option<Key> {
    match value {
        Value::Number(n) => Some([n.to_bits(), 0, 0]),
        Value::Point(p) => Some(p.map(f64::to_bits)),
        _ => None,
    }
}

/// Why a value published by a measuring node is approximate. `None` for exact values.
pub fn measurement_note(value: &Value) -> Option<String> {
    let key = key(value)?;
    notes().lock().ok()?.get(&key).cloned()
}

fn remember(value: &Value, approximate: Option<&str>) {
    let (Some(key), Ok(mut notes)) = (key(value), notes().lock()) else {
        return;
    };
    match approximate {
        None => {
            notes.remove(&key);
        }
        Some(reason) => {
            if notes.len() >= MAX_NOTES {
                notes.clear();
            }
            notes.insert(
                key,
                format!("分割による近似値です（厳密な求積ができません: {reason}）。"),
            );
        }
    }
}

fn number(value: f64, approximate: Option<&str>) -> f64 {
    remember(&Value::Number(value), approximate);
    value
}

fn point(value: P3, approximate: Option<&str>) -> P3 {
    remember(&Value::Point(value), approximate);
    value
}

fn agrees(a: f64, b: f64) -> bool {
    (a - b).abs() <= AGREEMENT * b.abs()
}

/// Trimmed-face quadrature, checked against the tessellated measurement. The outer error is
/// a failure of the node; the inner one is why the value is not available exactly.
pub(crate) fn quadrature(b: &BrepValue, stop: Stop) -> R<Result<QuadratureMass, String>> {
    if b.body().is_mesh() {
        return Ok(Err("メッシュです".into()));
    }
    let result = b.body().quadrature_mass(stop);
    stopped(stop)?;
    let mass = match result {
        Ok(mass) => mass,
        Err(reason) => return Ok(Err(reason.into())),
    };
    let measured = mass_properties(b, stop)?;
    let closed = b.is_closed() && b.native_is_closed();
    if !agrees(mass.area, measured.area) || (closed && !agrees(mass.volume.abs(), measured.volume))
    {
        return Ok(Err("求積結果が分割測定と一致しません".into()));
    }
    Ok(Ok(mass))
}

/// A closed body with certified planar faces only. Its edges are straight, so the tessellated
/// volume and centroid are already exact and are kept as they are, bit for bit.
pub(crate) fn polyhedron(b: &BrepValue, stop: Stop) -> R<bool> {
    let flat = !b.body().is_mesh()
        && b.native_is_closed()
        && b.body().certified_planar_area(stop).is_some();
    stopped(stop)?;
    Ok(flat)
}

/// Surface area for the ExactArea node.
pub fn exact_area(b: &BrepValue, stop: Stop) -> R<f64> {
    stopped(stop)?;
    if !b.body().is_mesh()
        && let Some(area) = b.body().certified_area(stop)
    {
        stopped(stop)?;
        if area.is_finite() && area >= 0.0 {
            return Ok(number(area, None));
        }
    }
    match quadrature(b, stop)? {
        Ok(mass) => Ok(number(mass.area, None)),
        Err(reason) => Ok(number(mass_properties(b, stop)?.area, Some(&reason))),
    }
}

/// Volume of a closed body for the ExactVolume node.
pub fn exact_volume(b: &BrepValue, stop: Stop) -> R<f64> {
    let measured = b
        .volume()
        .ok_or("開いた B-rep には体積がありません。「穴をふさぐ」で閉じてください。")?;
    stopped(stop)?;
    if !b.body().is_mesh() && solidcraft_kernel::certified_volume(b.body()).is_some() {
        return Ok(number(measured, None));
    }
    if !b.native_is_closed() {
        return Ok(number(measured, Some("面のつながりが閉じていません")));
    }
    if polyhedron(b, stop)? {
        return Ok(number(measured, None));
    }
    match quadrature(b, stop)? {
        Ok(mass) => Ok(number(mass.volume.abs(), None)),
        Err(reason) => Ok(number(measured, Some(&reason))),
    }
}

/// Centroid for the ExactCentroid node: the volume centroid of a closed body, the area
/// centroid of an open one.
pub fn exact_centroid(b: &BrepValue, stop: Stop) -> R<P3> {
    stopped(stop)?;
    if b.is_closed() {
        if polyhedron(b, stop)? {
            return Ok(point(mass_properties(b, stop)?.centroid, None));
        }
        let result = quadrature(b, stop)?;
        return match result {
            Ok(QuadratureMass {
                volume_centroid: Some(c),
                ..
            }) if b.native_is_closed() => Ok(point(p3(c), None)),
            other => {
                let reason = other
                    .err()
                    .unwrap_or_else(|| "体積重心が定まりません".into());
                Ok(point(mass_properties(b, stop)?.centroid, Some(&reason)))
            }
        };
    }
    if b.native_is_closed() {
        kb::stopped(stop)?;
        return Err(
            "B-rep の位相は閉じていますが、表示用メッシュは閉じていません。体積重心は求められません。"
                .into(),
        );
    }
    let centroid = b.body().certified_planar_area_centroid(stop);
    stopped(stop)?;
    if let Some(c) = centroid {
        return Ok(point(p3(c), None));
    }
    match quadrature(b, stop)? {
        Ok(mass) => Ok(point(p3(mass.area_centroid), None)),
        Err(reason) => Err(format!(
            "この開いた B-rep の面積重心は求められません（{reason}）。「穴をふさぐ」で閉じてください。"
        )),
    }
}
