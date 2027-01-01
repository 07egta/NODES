//! SolidCraft の `sketch.inspect` の返事から、選んだ面の輪郭を折れ線で読み取る。

use crate::{
    region::Face,
    shape::{Pt, area, distance},
};
use serde_json::Value;
use std::f64::consts::TAU;

/// 円弧・スプラインを折れ線にする刻み（1 周または 1 区間あたり）。
const TURN_STEPS: f64 = 240.;
const SPAN_STEPS: usize = 32;
/// 端がつながっているとみなす距離 (mm)。
const JOIN: f64 = 1e-3;

/// 投影した輪郭のうち、いちばん大きい外周とその穴。
pub fn outline(sketch: &Value) -> Result<Face, String> {
    let profiles = sketch["profiles"].as_array().map_or(&[][..], Vec::as_slice);
    let mut best: Option<(f64, Face, f64)> = None;
    for profile in profiles {
        let outer = ring(sketch, &profile["curves"])?;
        let size = area(&outer).abs();
        if best.as_ref().is_some_and(|b| b.0 >= size) {
            continue;
        }
        let holes = profile["holes"].as_array().map_or(&[][..], Vec::as_slice);
        let holes = holes
            .iter()
            .map(|h| ring(sketch, h))
            .collect::<Result<_, _>>()?;
        let stated = profile["area_mm2"].as_f64().unwrap_or(f64::NAN);
        best = Some((size, Face { outer, holes }, stated));
    }
    let (_, face, stated) = best.ok_or("選んだ面の輪郭を読み取れませんでした。")?;
    // 読み違えた輪郭で切らないよう、SolidCraft が答えた面積と照合する。
    if (face.area() - stated).abs() > 0.005 * stated.abs() + 0.01 {
        return Err(
            "選んだ面の輪郭が複雑で、正しく読み取れませんでした。別の面を選んでください。".into(),
        );
    }
    Ok(face)
}

fn ring(sketch: &Value, ids: &Value) -> Result<Vec<Pt>, String> {
    let curves = sketch["curves"].as_array().map_or(&[][..], Vec::as_slice);
    let ids = ids.as_array().map_or(&[][..], Vec::as_slice);
    let mut parts = ids
        .iter()
        .map(|id| {
            let curve = curves.iter().find(|c| c["id"] == *id);
            curve
                .ok_or("面の輪郭の線が見つかりません。")
                .map_err(String::from)
                .and_then(polyline)
        })
        .collect::<Result<Vec<_>, _>>()?;
    let Some(mut out) = (!parts.is_empty()).then(|| parts.remove(0)) else {
        return Err("面の輪郭が空です。".into());
    };
    // 最初の線は向きが逆のこともあるので、次の線につながる側を終わりにする。
    if let Some(next) = parts.first()
        && let (Some(a), Some(b), Some(c), Some(d)) =
            (out.first(), out.last(), next.first(), next.last())
        && distance(*b, *c).min(distance(*b, *d)) > distance(*a, *c).min(distance(*a, *d))
    {
        out.reverse();
    }
    for mut part in parts {
        let (Some(end), Some(first), Some(last)) = (out.last(), part.first(), part.last()) else {
            return Err("面の輪郭が空です。".into());
        };
        if distance(*end, *first) > distance(*end, *last) {
            part.reverse();
        }
        if distance(*end, part[0]) > JOIN {
            return Err("面の輪郭がつながっていません。".into());
        }
        out.extend(part.drain(1..));
    }
    if out.len() > 1 && distance(out[0], out[out.len() - 1]) <= JOIN {
        out.pop();
    }
    (out.len() > 2)
        .then_some(out)
        .ok_or_else(|| "面の輪郭が閉じていません。".into())
}

fn polyline(curve: &Value) -> Result<Vec<Pt>, String> {
    let bad = || "面の輪郭に、読み取れない線があります。別の面を選んでください。".to_string();
    let arc = |center: Pt, radius: f64, from: f64, sweep: f64| {
        let steps = (sweep.abs() / TAU * TURN_STEPS).ceil().max(2.) as usize;
        (0..=steps)
            .map(|k| from + sweep * k as f64 / steps as f64)
            .map(|t| [center[0] + radius * t.cos(), center[1] + radius * t.sin()])
            .collect::<Vec<Pt>>()
    };
    match curve["type"].as_str() {
        Some("line") => Ok(vec![
            point(&curve["start_at"]).ok_or_else(bad)?,
            point(&curve["end_at"]).ok_or_else(bad)?,
        ]),
        Some("circle") => {
            let center = point(&curve["center_at"]).ok_or_else(bad)?;
            Ok(arc(
                center,
                curve["radius"].as_f64().ok_or_else(bad)?,
                0.,
                TAU,
            ))
        }
        Some("arc") => {
            let center = point(&curve["center_at"]).ok_or_else(bad)?;
            let start = point(&curve["start_at"]).ok_or_else(bad)?;
            let end = point(&curve["end_at"]).ok_or_else(bad)?;
            let angle = |p: Pt| (p[1] - center[1]).atan2(p[0] - center[0]);
            let sweep = (angle(end) - angle(start)).rem_euclid(TAU);
            let mut out = arc(center, distance(center, start), angle(start), sweep);
            out[0] = start;
            if let Some(last) = out.last_mut() {
                *last = end;
            }
            Ok(out)
        }
        Some("spline") if curve["control"] == true => spline(curve).ok_or_else(bad),
        _ => Err(bad()),
    }
}

fn point(value: &Value) -> Option<Pt> {
    Some([value[0].as_f64()?, value[1].as_f64()?])
}

/// 制御点で表された（重み付き）B スプラインを折れ線にする。
fn spline(curve: &Value) -> Option<Vec<Pt>> {
    let numbers =
        |v: &Value| -> Option<Vec<f64>> { v.as_array()?.iter().map(Value::as_f64).collect() };
    let degree = usize::try_from(curve["degree"].as_u64()?).ok()?;
    let knots = numbers(&curve["knots"])?;
    let control: Vec<Pt> = curve["points_at"]
        .as_array()?
        .iter()
        .map(point)
        .collect::<Option<_>>()?;
    let weights = numbers(&curve["weights"]).unwrap_or_else(|| vec![1.; control.len()]);
    let n = control.len();
    let ordered = knots.windows(2).all(|w| w[0] <= w[1]);
    if !(1..=16).contains(&degree)
        || n <= degree
        || knots.len() != n + degree + 1
        || weights.len() != n
        || !ordered
    {
        return None;
    }
    let mut out = Vec::new();
    for span in degree..n {
        let (a, b) = (knots[span], knots[span + 1]);
        if b <= a {
            continue;
        }
        let first = usize::from(!out.is_empty());
        for k in first..=SPAN_STEPS {
            let t = a + (b - a) * k as f64 / SPAN_STEPS as f64;
            // de Boor の漸化式（同次座標）。
            let mut d: Vec<[f64; 3]> = (0..=degree)
                .map(|j| {
                    let (p, w) = (control[j + span - degree], weights[j + span - degree]);
                    [p[0] * w, p[1] * w, w]
                })
                .collect();
            for r in 1..=degree {
                for j in (r..=degree).rev() {
                    let (lo, hi) = (knots[j + span - degree], knots[j + 1 + span - r]);
                    let s = if hi > lo { (t - lo) / (hi - lo) } else { 0. };
                    let (a, b) = (d[j - 1], d[j]);
                    d[j] = [0, 1, 2].map(|i| a[i] * (1. - s) + b[i] * s);
                }
            }
            let [x, y, w] = d[degree];
            (w.abs() > 1e-12).then(|| out.push([x / w, y / w]))?;
        }
    }
    (out.len() > 1).then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// SolidCraft 0.68 の `sketch.inspect` の返事を縮めたもの。
    fn sample() -> Value {
        let h = std::f64::consts::FRAC_1_SQRT_2;
        json!({
            "curves": [
                {"id": "l1", "type": "line", "start_at": [0, 40], "end_at": [0, 0]},
                {"id": "l2", "type": "line", "start_at": [0, 0], "end_at": [60, 0]},
                {"id": "l3", "type": "line", "start_at": [20, 40], "end_at": [0, 40]},
                {"id": "a1", "type": "arc", "start_at": [40, 40], "end_at": [20, 40], "center_at": [30, 40], "radius": 10},
                {"id": "l4", "type": "line", "start_at": [60, 40], "end_at": [40, 40]},
                {"id": "l5", "type": "line", "start_at": [60, 40], "end_at": [60, 0]},
                {"id": "s1", "type": "spline", "control": true, "degree": 2, "periodic": false,
                 "knots": [0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 4], "weights": [1, h, 1, h, 1, h, 1, h, 1],
                 "points_at": [[45, 15], [45, 9], [30, 9], [15, 9], [15, 15], [15, 21], [30, 21], [45, 21], [45, 15]]},
            ],
            "profiles": [
                {"index": 1, "area_mm2": 282.7433388230814, "curves": ["s1"], "holes": []},
                {"index": 0, "area_mm2": 2274.3362938564082, "curves": ["l1", "l2", "l5", "l4", "a1", "l3"], "holes": [["s1"]]},
            ],
        })
    }

    #[test]
    fn reads_lines_arcs_and_a_rational_spline() {
        let face = outline(&sample()).unwrap();
        assert_eq!(face.holes.len(), 1);
        assert!((face.area() - 2274.336).abs() < 0.5, "{}", face.area());
        for p in &face.holes[0] {
            let e = ((p[0] - 30.) / 15.).powi(2) + ((p[1] - 15.) / 6.).powi(2);
            assert!((e - 1.).abs() < 1e-9);
        }
    }

    #[test]
    fn refuses_an_outline_it_cannot_read() {
        let mut other = sample();
        other["curves"][6]["type"] = json!("helix");
        assert!(outline(&other).is_err());
        let mut wrong = sample();
        wrong["profiles"][1]["area_mm2"] = json!(2000);
        assert!(outline(&wrong).unwrap_err().contains("面の輪郭"));
        assert!(outline(&json!({})).is_err());
    }
}
