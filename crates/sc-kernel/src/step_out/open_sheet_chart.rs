//! Positive affine U reparameterization for certified narrow unshared open strips.
//! No trim geometry, support poles, weights, or edge uses are changed.

use super::face_edges;
use crate::step_in::geom::{CurveGeo, curve};
use crate::step_in::p21::{Exchange, Param};
use std::collections::BTreeSet;

/// A writer-local chart change; decline anything outside the fully checked
/// subset, including multiple faces, pcurves and unknown references.
pub(super) fn normalize_narrow_open_strip(ex: &mut Exchange) -> Option<()> {
    let (sid, next) = certificate(ex)?;
    let record = ex.entities.get_mut(&sid)?.records.iter_mut().find(|r| r.name == "B_SPLINE_SURFACE_WITH_KNOTS")?;
    *record.params.get_mut(2)? = Param::List(next.into_iter().map(Param::Real).collect());
    Some(())
}

fn certificate(ex: &Exchange) -> Option<(u64, Vec<f64>)> {
    if ex.entities.len() > 1024
        || !ex.duplicates.is_empty()
        || ex.entities.values().any(|e| ["PCURVE", "SURFACE_CURVE", "SEAM_CURVE", "COMPOSITE_CURVE_ON_SURFACE"].iter().any(|n| e.has(n)))
    {
        return None;
    }
    let mut shells = ex.entities.values().filter(|e| matches!(e.name(), "OPEN_SHELL" | "CLOSED_SHELL"));
    let shell = shells.next()?;
    if shell.name() != "OPEN_SHELL" || shells.next().is_some() {
        return None;
    }
    let [face_id] = shell.params().get(1)?.as_list()? else {
        return None;
    };
    let face_id = face_id.as_ref_id()?;
    let face = ex.get(face_id)?;
    if face.is_complex() || !matches!(face.name(), "ADVANCED_FACE" | "FACE_SURFACE") {
        return None;
    }
    face.params().get(3)?.as_bool()?;
    let [bound_id] = face.params().get(1)?.as_list()? else {
        return None;
    };
    let bound = ex.get(bound_id.as_ref_id()?)?;
    if bound.is_complex() || !matches!(bound.name(), "FACE_OUTER_BOUND" | "FACE_BOUND") {
        return None;
    }
    let edge_loop = simple_entity(ex, bound.params().get(1)?.as_ref_id()?, "EDGE_LOOP")?;
    let uses = edge_loop.params().get(1)?.as_list()?;
    if uses.len() != 4 || uses.iter().any(|usage| usage.as_ref_id().and_then(|id| simple_entity(ex, id, "ORIENTED_EDGE")).is_none()) {
        return None;
    }
    let loops = face_edges(ex, face)?;
    let [outer] = loops.as_slice() else {
        return None;
    };
    let [(e0, b0), (e1, b1), (e2, b2), (e3, b3)] = outer.as_slice() else {
        return None;
    };
    let ids = [*e0, *e1, *e2, *e3];
    if ids.into_iter().collect::<BTreeSet<_>>().len() != 4 {
        return None;
    }
    let mut vertex_ids = [(0, 0); 4];
    let mut wire = [[0.; 3]; 4];
    let cx = crate::step_in::Ctx { ex, len: 1., ang: 1., tol: 1e-6, snap: 1e-6 };
    for (i, (id, forward)) in [(*e0, *b0), (*e1, *b1), (*e2, *b2), (*e3, *b3)].into_iter().enumerate() {
        let edge = ex.get(id)?;
        if edge.is_complex() || edge.name() != "EDGE_CURVE" {
            return None;
        }
        let params = edge.params();
        let sv = params.get(1)?.as_ref_id()?;
        let tv = params.get(2)?.as_ref_id()?;
        let curve_id = params.get(3)?.as_ref_id()?;
        let line = simple_entity(ex, curve_id, "LINE")?;
        strict_point(ex, line.params().get(1)?.as_ref_id()?)?;
        let vector = simple_entity(ex, line.params().get(2)?.as_ref_id()?, "VECTOR")?;
        if vector.params().get(2)?.as_f64()? <= 0. {
            return None;
        }
        let direction = simple_entity(ex, vector.params().get(1)?.as_ref_id()?, "DIRECTION")?;
        let [a, b, c] = direction.params().get(1)?.as_list()? else {
            return None;
        };
        if [a, b, c].iter().any(|v| v.as_f64().is_none()) {
            return None;
        }
        let CurveGeo::Line { p, d } = curve(&cx, curve_id, 0).ok()? else {
            return None;
        };
        let from = strict_vertex(ex, sv)?;
        let to = strict_vertex(ex, tv)?;
        let o = [p.x, p.y, p.z];
        let v = [d.x, d.y, d.z];
        let magnitude = from.into_iter().chain(to).chain(o).fold(1.0_f64, |m, t| m.max(t.abs()));
        let eps = 512. * f64::EPSILON * magnitude;
        let delta = sub(to, from);
        let projection = delta.into_iter().zip(v).map(|(x, y)| x * y).sum::<f64>();
        if !projection.is_finite()
            || projection.abs() <= 1e4 * eps
            || (projection > 0.) != params.get(4)?.as_bool()?
            || [from, to].into_iter().any(|point| length(cross(sub(point, o), v)) > eps)
        {
            return None;
        }
        vertex_ids[i] = if forward { (sv, tv) } else { (tv, sv) };
        wire[i] = if forward { from } else { to };
    }
    if (0..4).any(|i| vertex_ids[i].1 != vertex_ids[(i + 1) % 4].0) || vertex_ids.into_iter().map(|p| p.0).collect::<BTreeSet<_>>().len() != 4 {
        return None;
    }

    let sid = face.params().get(2)?.as_ref_id()?;
    if !only_face_reference(ex, face_id, sid) {
        return None;
    }
    let s = ex.get(sid)?;
    if !s.is_complex() {
        return None;
    }
    let b = s.record("B_SPLINE_SURFACE")?;
    if b.first()?.as_i64() != Some(1) || b.get(1)?.as_i64() != Some(1) || b.get(4..7)?.iter().any(|p| p.as_bool() == Some(true)) {
        return None;
    }
    let net = b.get(2)?.as_list()?;
    if !(3..=32).contains(&net.len()) {
        return None;
    }
    let grid: Vec<[P; 2]> = net
        .iter()
        .map(|row| {
            let [a, b] = row.as_list()? else {
                return None;
            };
            let point = |id: &Param| {
                let e = ex.get(id.as_ref_id()?)?;
                if e.is_complex() || e.name() != "CARTESIAN_POINT" {
                    return None;
                }
                let [x, y, z] = e.params().get(1)?.as_list()? else {
                    return None;
                };
                Some([x.as_f64()?, y.as_f64()?, z.as_f64()?])
            };
            Some([point(a)?, point(b)?])
        })
        .collect::<Option<_>>()?;
    if grid.first() == grid.last() || grid.iter().any(|row| row[0] == row[1]) {
        return None;
    }
    if let Some(w) = s.record("RATIONAL_B_SPLINE_SURFACE") {
        let weights = w.first()?.as_list()?;
        if weights.len() != grid.len() || weights.iter().any(|r| !matches!(r.as_list(),Some([a,b]) if a.as_f64()==Some(1.) && b.as_f64()==Some(1.))) {
            return None;
        }
    }
    let record = s.record("B_SPLINE_SURFACE_WITH_KNOTS")?;
    let um = record.first()?.as_list()?;
    let [vm0, vm1] = record.get(1)?.as_list()? else {
        return None;
    };
    let u = record.get(2)?.as_list()?.iter().map(Param::as_f64).collect::<Option<Vec<_>>>()?;
    let [v0, v1] = record.get(3)?.as_list()? else {
        return None;
    };
    if u.len() != grid.len()
        || um.len() != grid.len()
        || um.iter().enumerate().any(|(i, m)| m.as_i64() != Some(if i == 0 || i + 1 == um.len() { 2 } else { 1 }))
        || vm0.as_i64() != Some(2)
        || vm1.as_i64() != Some(2)
        || v0.as_f64()? >= v1.as_f64()?
    {
        return None;
    }
    let mut interval = None;
    for (i, poles) in grid.windows(2).enumerate() {
        if let Some([lo, hi]) = affine_cell_rectangle([poles[0][0], poles[1][0], poles[0][1], poles[1][1]], wire) {
            let a = u[i];
            let width = u[i + 1] - a;
            if interval.replace([a + width * lo[0], a + width * hi[0]]).is_some() {
                return None;
            }
        }
    }
    Some((sid, scaled_unique_knots(&u, interval?)?))
}

fn simple_entity<'a>(ex: &'a Exchange, id: u64, name: &str) -> Option<&'a crate::step_in::p21::Entity> {
    let e = ex.get(id)?;
    (!e.is_complex() && e.name() == name).then_some(e)
}
fn strict_point(ex: &Exchange, id: u64) -> Option<P> {
    let p = simple_entity(ex, id, "CARTESIAN_POINT")?;
    let [x, y, z] = p.params().get(1)?.as_list()? else {
        return None;
    };
    Some([x.as_f64()?, y.as_f64()?, z.as_f64()?])
}
fn strict_vertex(ex: &Exchange, id: u64) -> Option<P> {
    strict_point(ex, simple_entity(ex, id, "VERTEX_POINT")?.params().get(1)?.as_ref_id()?)
}

fn only_face_reference(ex: &Exchange, face: u64, sid: u64) -> bool {
    let mut found = false;
    for (&id, e) in &ex.entities {
        for record in &e.records {
            for (i, p) in record.params.iter().enumerate() {
                if matches!(p,Param::Ref(r) if *r==sid) && id == face && i == 2 && matches!(record.name.as_str(), "ADVANCED_FACE" | "FACE_SURFACE") {
                    if found {
                        return false;
                    }
                    found = true;
                    continue;
                }
                let mut pending = vec![p];
                while let Some(p) = pending.pop() {
                    match p {
                        Param::Ref(r) if *r == sid => return false,
                        Param::List(ps) | Param::Typed(_, ps) => pending.extend(ps),
                        _ => {}
                    }
                }
            }
        }
    }
    found
}

type P = [f64; 3];

fn sub(a: P, b: P) -> P {
    std::array::from_fn(|i| a[i] - b[i])
}
fn add(a: P, b: P) -> P {
    std::array::from_fn(|i| a[i] + b[i])
}
fn scale(a: P, t: f64) -> P {
    a.map(|x| x * t)
}
fn cross(a: P, b: P) -> P {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}
fn length(a: P) -> f64 {
    a[0].hypot(a[1]).hypot(a[2])
}

fn affine_cell_rectangle(poles: [P; 4], wire: [P; 4]) -> Option<[[f64; 2]; 2]> {
    let [o, px, py, pxy] = poles;
    if poles.into_iter().chain(wire).flatten().any(|x| !x.is_finite() || x.abs() > 1e6) {
        return None;
    }
    let x = sub(px, o);
    let y = sub(py, o);
    let n = cross(x, y);
    let scale_mm = poles.into_iter().flatten().fold(1.0_f64, |s, v| s.max(v.abs()));
    let rounding = 512. * f64::EPSILON * scale_mm;
    if length(sub(pxy, add(o, add(x, y)))) > rounding || length(n) <= 1e-7 * length(x) * length(y) || length(x).min(length(y)) <= 1e4 * rounding {
        return None;
    }
    let axis = (0..3).max_by(|&a, &b| n[a].abs().total_cmp(&n[b].abs()))?;
    let mut uv = [[0.; 2]; 4];
    let mut min = [f64::INFINITY; 2];
    let mut max = [f64::NEG_INFINITY; 2];
    for (p, pair) in wire.into_iter().zip(&mut uv) {
        let d = sub(p, o);
        let u = cross(d, y)[axis] / n[axis];
        let v = cross(x, d)[axis] / n[axis];
        if !(1e-8 < u && u < 1. - 1e-8 && 1e-8 < v && v < 1. - 1e-8) || length(sub(p, add(o, add(scale(x, u), scale(y, v))))) > rounding {
            return None;
        }
        *pair = [u, v];
        for i in 0..2 {
            min[i] = min[i].min(pair[i]);
            max[i] = max[i].max(pair[i]);
        }
    }
    if (0..2).any(|i| max[i] - min[i] <= 1e-7) {
        return None;
    }
    let mut visited = 0_u8;
    let mut ids = [0_u8; 4];
    for (p, id) in uv.into_iter().zip(&mut ids) {
        for i in 0..2 {
            if (p[i] - max[i]).abs() <= 1e-9 {
                *id |= 1 << i;
            } else if (p[i] - min[i]).abs() > 1e-9 {
                return None;
            }
        }
        visited |= 1 << *id;
    }
    if visited != 0b1111 || (0..4).any(|i| (ids[i] ^ ids[(i + 1) % 4]).count_ones() != 1) {
        return None;
    }
    for (p, id) in wire.into_iter().zip(ids) {
        let uv = [if id & 1 != 0 { max[0] } else { min[0] }, if id & 2 != 0 { max[1] } else { min[1] }];
        if length(sub(p, add(o, add(scale(x, uv[0]), scale(y, uv[1]))))) > rounding {
            return None;
        }
    }
    Some([min, max])
}

fn scaled_unique_knots(source: &[f64], trim: [f64; 2]) -> Option<Vec<f64>> {
    let [lo, hi] = trim;
    let width = hi - lo;
    if !(2..=32).contains(&source.len())
        || source.windows(2).any(|knots| knots[0].partial_cmp(&knots[1]) != Some(std::cmp::Ordering::Less))
        || !lo.is_finite()
        || !hi.is_finite()
        || lo <= source[0]
        || hi >= *source.last()?
        || !(0. < width && width < 1e-3 * (source.last()? - source[0]))
    {
        return None;
    }
    let next: Vec<_> = source.iter().map(|u| (u - lo) / width).collect();
    (next.iter().all(|x| x.is_finite() && x.abs() < 1e8) && next.windows(2).all(|p| p[0] < p[1])).then_some(next)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::step_in::p21::{self, Entity, Record};

    const SOURCE: &str = include_str!("../step_in/test-linear-extrusion-narrow-knot.step");
    fn body() -> crate::Body {
        let parsed = crate::step_import(SOURCE).unwrap();
        assert!(parsed.warnings.is_empty() && parsed.bodies.len() == 1 && !parsed.bodies[0].closed);
        parsed.bodies.into_iter().next().unwrap().body
    }
    fn u_values(ex: &Exchange) -> Vec<f64> {
        let mut bases = ex.entities.values().filter_map(|entity| entity.record("B_SPLINE_SURFACE_WITH_KNOTS"));
        let cells = bases.next().unwrap().get(2).unwrap().as_list().unwrap().iter().map(|p| p.as_f64().unwrap()).collect::<Vec<_>>();
        assert!(bases.next().is_none());
        cells
    }

    #[test]
    fn open_step_chart_export_reparameterizes_only_the_certified_support() {
        let m = body();
        let baseline_text = crate::step::truck_step(&[&m], "before chart").unwrap();
        let before = p21::parse(&baseline_text).unwrap();
        let (_, planned) = certificate(&before).expect("exact one-face open strip should qualify");
        assert!(planned.first().unwrap() < &-1000. && planned.last().unwrap() > &1000.);
        let mut updated = before.clone();
        normalize_narrow_open_strip(&mut updated).unwrap();
        let mut changed = Vec::new();
        for (&id, item) in &before.entities {
            let other = updated.get(id).unwrap();
            if item != other {
                changed.push(id);
                let mut copy = other.clone();
                let basis = copy.records.iter_mut().find(|r| r.name == "B_SPLINE_SURFACE_WITH_KNOTS").unwrap();
                basis.params[2] = item.record("B_SPLINE_SURFACE_WITH_KNOTS").unwrap()[2].clone();
                assert_eq!(&copy, item);
            }
        }
        assert_eq!(changed.len(), 1);
        assert_eq!(before.entities.len(), updated.entities.len());
        let written = crate::step_export(&[&m], "chart support").unwrap();
        let actual = u_values(&p21::parse(&written).unwrap());
        assert_eq!(actual.len(), planned.len());
        assert!(actual.iter().zip(planned).all(|(a, b)| (a - b).abs() < 1e-8), "export did not publish the certified affine chart");
        let reopened = crate::step_import(&written).unwrap();
        assert!(reopened.warnings.is_empty() && reopened.bodies.len() == 1 && !reopened.bodies[0].closed);
        assert_eq!(reopened.bodies[0].body.face_count(), 1);
        if let Some(path) = std::env::var_os("NODES_OPEN_SHEET_CHART_RECEIPT") {
            std::fs::write(path, written).unwrap();
        }
    }

    #[test]
    fn open_step_chart_declines_other_references_pcurves_and_nonuniform_weights() {
        let m = body();
        let src = crate::step::truck_step(&[&m], "no normalize").unwrap();
        let base = p21::parse(&src).unwrap();
        let (sid, _) = certificate(&base).unwrap();
        let new = base.entities.keys().max().unwrap() + 1;
        for name in ["UNRECOGNIZED_ASSOCIATION", "PCURVE"] {
            let mut ex = base.clone();
            let params = if name == "PCURVE" {
                vec![Param::Str("explicit UV".into())]
            } else {
                vec![Param::Typed("ASSOCIATED_SURFACE".into(), vec![Param::List(vec![Param::Ref(sid)])])]
            };
            ex.entities.insert(new, Entity { records: vec![Record { name: name.into(), params }] });
            let expected = ex.entities.clone();
            assert!(normalize_narrow_open_strip(&mut ex).is_none());
            assert_eq!(ex.entities, expected);
        }
        for (authentic, wrong_kind) in [("VECTOR", "POINT_ON_CURVE"), ("VERTEX_POINT", "POINT_ON_SURFACE")] {
            let mut candidate = base.clone();
            let entity = candidate.entities.values_mut().find(|e| e.name() == authentic).unwrap();
            entity.records[0].name = wrong_kind.into();
            let before = candidate.entities.clone();
            assert!(normalize_narrow_open_strip(&mut candidate).is_none());
            assert_eq!(candidate.entities, before);
        }
        let mut ex = base.clone();
        let rec = ex.entities.get_mut(&sid).unwrap().records.iter_mut().find(|r| r.name == "RATIONAL_B_SPLINE_SURFACE").unwrap();
        let Param::List(outer) = &mut rec.params[0] else {
            panic!("expected rational weights");
        };
        let Param::List(first) = &mut outer[0] else {
            panic!("expected first row");
        };
        first[0] = Param::Real(0.5);
        let expected = ex.entities.clone();
        assert!(normalize_narrow_open_strip(&mut ex).is_none());
        assert_eq!(ex.entities, expected);
    }
}
