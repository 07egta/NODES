//! Conservative NODES adapter: do not implement another sewing kernel.
//! Portable snapshots are checked structures, not a geometric validity certificate.
use super::{BrepValue, R, Stop, brep, edit_tolerance, kernel, sk, stopped, tol};
use sk::history::FaceOrigin;
use solidcraft_geom::brep::{Brep, Curve, EdgeUse, Face, Shell};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HealState {
    pub native_closed: bool,
    pub preview_watertight: bool,
    pub vertices: usize,
    pub edges: usize,
    pub faces: usize,
    pub boundary: usize,
    pub orientation_conflicts: usize,
    pub irregular: usize,
}

impl HealState {
    fn numbers(&self) -> [f64; 8] {
        [
            u8::from(self.native_closed) as f64,
            u8::from(self.preview_watertight) as f64,
            self.vertices as f64,
            self.edges as f64,
            self.faces as f64,
            self.boundary as f64,
            self.orientation_conflicts as f64,
            self.irregular as f64,
        ]
    }

    fn summary(&self) -> String {
        format!(
            "頂点 {}、稜線 {}、面 {}、開いた稜線 {}、向き不整合 {}、その他の辺異常 {}、位相閉殻 {}、表示水密 {}",
            self.vertices,
            self.edges,
            self.faces,
            self.boundary,
            self.orientation_conflicts,
            self.irregular,
            self.native_closed,
            self.preview_watertight,
        )
    }
}

#[derive(Clone, Debug)]
pub struct HealReport {
    pub before: HealState,
    pub after: HealState,
    /// Maximum displacement of corresponding vertices and straight-curve endpoints.
    /// Unchanged non-linear curves and their vertices are required to match exactly.
    pub max_boundary_displacement: f64,
    /// Input face indices (kernel face order), not persistent identifiers.
    pub changed_faces: Vec<usize>,
}

impl HealReport {
    /// Stable layout for the numeric report node. Face indices follow the fixed header.
    pub fn numbers(&self) -> Vec<f64> {
        let mut out = vec![u8::from(!self.changed_faces.is_empty()) as f64];
        out.extend(self.before.numbers());
        out.extend(self.after.numbers());
        out.push(self.max_boundary_displacement);
        out.push(self.changed_faces.len() as f64);
        out.extend(self.changed_faces.iter().map(|&i| i as f64));
        out
    }
}

fn distance(a: [f64; 3], b: [f64; 3]) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1]).hypot(a[2] - b[2])
}

fn pair_distance(a: [[f64; 3]; 2], b: [[f64; 3]; 2]) -> f64 {
    distance(a[0], b[0])
        .max(distance(a[1], b[1]))
        .min(distance(a[0], b[1]).max(distance(a[1], b[0])))
}

fn incidence(shell: &Shell) -> Vec<[usize; 2]> {
    let mut uses = vec![[0, 0]; shell.edges.len()];
    for edge in shell.faces.iter().flat_map(|f| f.loops.iter().flatten()) {
        // The checked portable adapter already applies face orientation to the wire.
        uses[edge.edge as usize][edge.forward as usize] += 1;
    }
    uses
}

fn state(topology: &Brep, b: &BrepValue, tolerance: f64) -> HealState {
    let mut out = HealState {
        native_closed: b.native_is_closed(),
        preview_watertight: b.mesh_is_watertight(),
        vertices: 0,
        edges: 0,
        faces: 0,
        boundary: 0,
        orientation_conflicts: 0,
        irregular: 0,
    };
    for shell in &topology.shells {
        out.vertices += shell.vertices.len();
        out.edges += shell.edges.len();
        out.faces += shell.faces.len();
        for (edge, [reverse, forward]) in shell.edges.iter().zip(incidence(shell)) {
            match reverse + forward {
                1 => out.boundary += 1,
                2 if reverse != forward => out.orientation_conflicts += 1,
                2 => {}
                _ => out.irregular += 1,
            }
            if let Curve::Line { start, end } = &edge.curve {
                let points = edge.vertices.map(|v| shell.vertices[v as usize]);
                if edge.vertices[0] == edge.vertices[1]
                    || pair_distance(points, [*start, *end]) > tolerance
                {
                    out.irregular += 1;
                }
            }
        }
    }
    out
}

fn snapshot(b: &BrepValue, stop: Stop) -> R<Brep> {
    let (topology, _) = kernel(
        "修復前後の厳密位相・トリム検証",
        stop,
        || b.body().inspection_topology(),
    )?;
    Ok(topology)
}

fn directed_points(shell: &Shell, edge_use: &EdgeUse) -> [[f64; 3]; 2] {
    let edge = &shell.edges[edge_use.edge as usize];
    let mut points = edge.vertices.map(|v| shell.vertices[v as usize]);
    if !edge_use.forward {
        points.reverse();
    }
    points
}

/// Compare one matched face's unchanged carrier and ordered boundaries. Lines have a
/// conservative pointwise bound from corresponding endpoints. Curved edges are admitted
/// only when the exact portable curve and both endpoint positions remain unchanged.
/// Refuse unsupported reparameterization rather than claim a sampled Hausdorff certificate.
fn face_delta(
    a: &Shell,
    fa: &Face,
    a_uses: &[[usize; 2]],
    b: &Shell,
    fb: &Face,
    b_uses: &[[usize; 2]],
    tolerance: f64,
) -> R<(f64, bool)> {
    if fa.surface != fb.surface || fa.loops.len() != fb.loops.len() {
        return Err("面の支持曲面またはトリムループ数が変化しました。".into());
    }
    let flipped = fa.forward != fb.forward;
    let mut changed = flipped;
    let mut maximum: f64 = 0.;
    for (wa, wb) in fa.loops.iter().zip(&fb.loops) {
        if wa.len() != wb.len() {
            return Err("トリムの稜線数が変化しました。".into());
        }
        for (i, ea) in wa.iter().enumerate() {
            let eb = &wb[if flipped { wb.len() - 1 - i } else { i }];
            let pa = directed_points(a, ea);
            let mut pb = directed_points(b, eb);
            if flipped {
                pb.reverse();
            }
            let mut delta = distance(pa[0], pb[0]).max(distance(pa[1], pb[1]));
            let ca = &a.edges[ea.edge as usize].curve;
            let cb = &b.edges[eb.edge as usize].curve;
            match (ca, cb) {
                (Curve::Line { start: a, end: b }, Curve::Line { start: c, end: d }) => {
                    delta = delta.max(pair_distance([*a, *b], [*c, *d]));
                }
                _ if ca == cb && delta == 0. => {}
                _ => return Err("曲線境界の変位を厳密に確認できません。".into()),
            }
            if !delta.is_finite() || delta > tolerance {
                return Err(format!(
                    "境界変位 {delta} mm が許容差 {tolerance} mm を超えます。"
                ));
            }
            maximum = maximum.max(delta);
            let ua = a_uses[ea.edge as usize];
            let ub = b_uses[eb.edge as usize];
            changed |= delta > 0. || ca != cb || ua[0] + ua[1] != ub[0] + ub[1];
        }
    }
    Ok((maximum, changed))
}

/// Preview a conservative repair without mutating the source. Never increase tolerance
/// automatically, close a missing face, or fall back to a mesh. A successful open result
/// is a partial repair, not a valid solid. Reports can be used without adopting the result.
pub fn preview_brep_heal(b: &BrepValue, tolerance: f64, stop: Stop) -> R<(BrepValue, HealReport)> {
    stopped(stop)?;
    if b.body().is_mesh() {
        return Err("メッシュではなく厳密 B-rep を接続してください。".into());
    }
    if b.face_count() > 512 {
        return Err("修復する面は512面以下にしてください。".into());
    }
    let tolerance = edit_tolerance(tolerance, tol::ABS)?;
    let original = snapshot(b, stop)?;
    let before = state(&original, b, tolerance);
    let reject = |reason: &str| {
        format!(
            "修復（溶接）を採用しません: {reason} 修復前: {}。元の形状は変更していません。",
            before.summary()
        )
    };
    if before.native_closed
        && before.boundary == 0
        && before.orientation_conflicts == 0
        && before.irregular == 0
    {
        // Closed edge incidence is necessary, not a solid validity certificate.
        // Run the same existing kernel check as for a newly closed candidate.
        let issues = kernel("修復不要な閉殻の検証", stop, || {
            Ok(b.body().validity())
        })?;
        if !issues.is_empty() {
            return Err(reject(&format!(
                "閉殻の既存カーネル検証で異常: {}",
                issues.join("; ")
            )));
        }
        stopped(stop)?;
        return Ok((
            b.clone(),
            HealReport {
                after: before.clone(),
                before,
                max_boundary_displacement: 0.,
                changed_faces: Vec::new(),
            },
        ));
    }

    // The current stitch kernel can merge independent shells and uses quadratic searches.
    // Do not run it over unrelated closed/cavity shells or very large boundary sets.
    if original.shells.len() != 1 || before.edges > 4096 {
        return Err(reject("複数シェルまたは4096稜線を超える修復は未対応です。"));
    }
    if before.native_closed || before.irregular != 0 {
        return Err(reject(
            "閉殻の異常、非多様体、未使用辺または直線端点不整合の自動修復は未対応です。",
        ));
    }

    let explain = |error: String| {
        if error == super::kb::STOPPED {
            error
        } else {
            reject(&error)
        }
    };
    let body = kernel("開いた稜線の溶接", stop, || {
        sk::stitch(&[b.body()], tolerance)
    })
    .map_err(explain)?;
    let candidate = brep(body, stop).map_err(explain)?;
    let repaired = snapshot(&candidate, stop).map_err(explain)?;
    let after = state(&repaired, &candidate, tolerance);
    let reject_candidate = |reason: &str| reject(&format!("{reason} 候補: {}。", after.summary()));
    if repaired.shells.len() != 1
        || after.faces != before.faces
        || after.vertices > before.vertices
        || after.edges > before.edges
        || after.boundary > before.boundary
        || after.orientation_conflicts > before.orientation_conflicts
        || after.irregular != 0
        || (after.boundary == 0 && !after.native_closed)
        || (before.preview_watertight && !after.preview_watertight)
    {
        return Err(reject_candidate(
            "位相または表示水密性が悪化、あるいは閉殻を確認できません。",
        ));
    }
    if after.boundary == before.boundary
        && after.orientation_conflicts == before.orientation_conflicts
    {
        return Err(reject_candidate(
            "指定許容差内で改善できる開いた稜線・向き不整合がありません。欠損面の生成は行いません。",
        ));
    }

    let a = &original.shells[0];
    let c = &repaired.shells[0];
    let a_uses = incidence(a);
    let c_uses = incidence(c);
    let history = candidate
        .body()
        .history()
        .filter(|h| h.operands == 1 && h.faces.len() == c.faces.len())
        .ok_or_else(|| reject_candidate("面の変更履歴がありません。"))?;
    let mut seen = vec![false; a.faces.len()];
    let mut changed_faces = Vec::new();
    let mut maximum: f64 = 0.;
    for (face, provenance) in c.faces.iter().zip(&history.faces) {
        stopped(stop)?;
        let [
            FaceOrigin::Face {
                operand: 0,
                face: index,
            },
        ] = provenance.origins.as_slice()
        else {
            return Err(reject_candidate("元の面との一対一対応を確認できません。"));
        };
        let Some(source) = a.faces.get(*index) else {
            return Err(reject_candidate("元の面番号が無効です。"));
        };
        if std::mem::replace(&mut seen[*index], true) {
            return Err(reject_candidate("元の面が重複しています。"));
        }
        let (delta, changed) = face_delta(a, source, &a_uses, c, face, &c_uses, tolerance)
            .map_err(|e| reject_candidate(&format!("面 {index}: {e}")))?;
        maximum = maximum.max(delta);
        if changed {
            changed_faces.push(*index);
        }
    }
    if seen.iter().any(|&v| !v) || changed_faces.is_empty() {
        return Err(reject_candidate("変更箇所を特定できません。"));
    }
    if after.native_closed {
        let issues = kernel("修復後の閉殻検証", stop, || {
            Ok(candidate.body().validity())
        })
        .map_err(explain)?;
        if !issues.is_empty() {
            return Err(reject_candidate(&format!(
                "閉殻の既存カーネル検証で異常: {}",
                issues.join("; ")
            )));
        }
    }
    changed_faces.sort_unstable();
    stopped(stop)?;
    Ok((
        candidate,
        HealReport {
            before,
            after,
            max_boundary_displacement: maximum,
            changed_faces,
        },
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use solidcraft_geom::brep::{Edge, Surface};

    fn triangle(dy: f64) -> Shell {
        let vertices = vec![[0., dy, 0.], [1., dy, 0.], [0., 1., 0.]];
        Shell {
            edges: (0..3)
                .map(|i| Edge {
                    vertices: [i, (i + 1) % 3],
                    curve: Curve::Line {
                        start: vertices[i as usize],
                        end: vertices[((i + 1) % 3) as usize],
                    },
                })
                .collect(),
            vertices,
            faces: vec![Face {
                loops: vec![
                    (0..3)
                        .map(|edge| EdgeUse {
                            edge,
                            forward: true,
                        })
                        .collect(),
                ],
                surface: Surface::Plane {
                    origin: [0.; 3],
                    u_axis: [1., 0., 0.],
                    v_axis: [0., 1., 0.],
                },
                forward: true,
            }],
        }
    }

    #[test]
    fn checks_actual_linear_boundary_displacement() {
        let a = triangle(0.);
        let close = triangle(0.00005);
        let far = triangle(0.0005);
        let uses = incidence(&a);
        let compare = |b: &Shell| {
            face_delta(
                &a,
                &a.faces[0],
                &uses,
                b,
                &b.faces[0],
                &incidence(b),
                0.0001,
            )
        };
        let (delta, changed) = compare(&close).unwrap();
        assert!(changed);
        assert!((delta - 0.00005).abs() < 1e-12);
        assert!(compare(&far).is_err());
    }

    #[test]
    fn rejects_changed_trim_or_carrier_and_non_linear_refit() {
        let a = triangle(0.);
        let uses = incidence(&a);
        let compare =
            |b: &Shell| face_delta(&a, &a.faces[0], &uses, b, &b.faces[0], &incidence(b), 0.001);
        let mut b = a.clone();
        let loop_copy = b.faces[0].loops[0].clone();
        b.faces[0].loops.push(loop_copy);
        assert!(compare(&b).is_err());
        let mut b = a.clone();
        b.faces[0].surface = Surface::Plane {
            origin: [0., 0., 0.1],
            u_axis: [1., 0., 0.],
            v_axis: [0., 1., 0.],
        };
        assert!(compare(&b).is_err());
        let mut b = a.clone();
        b.edges[0].curve = Curve::Polyline {
            points: vec![[0.; 3], [0.5, 0.01, 0.], [1., 0., 0.]],
        };
        assert!(compare(&b).is_err());
    }
}
