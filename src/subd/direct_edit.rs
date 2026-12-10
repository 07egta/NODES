//! Topology-changing control-cage edits, independent of subdivision evaluation.
use super::*;

type Edge = (u32, u32);
type Uses = BTreeMap<Edge, Vec<(usize, bool)>>;
const MAX_EDIT_CORNERS: usize = 480_000;

fn sub(a: P3, b: P3) -> P3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn area_vector(vertices: &[P3], face: &[u32]) -> P3 {
    let origin = vertices[face[0] as usize];
    face[1..].windows(2).fold([0.; 3], |sum, pair| {
        add(
            sum,
            cross(
                sub(vertices[pair[0] as usize], origin),
                sub(vertices[pair[1] as usize], origin),
            ),
        )
    })
}

/// A conservative edit-local check, not a global surface intersection test.
/// An oriented manifold has one or two uses per edge, and a single path or
/// cycle in every used vertex link. Open boundaries are allowed.
fn validate(vertices: &[P3], faces: &[Vec<u32>], stop: Stop) -> R<Uses> {
    kb_stop(stop)?;
    if vertices.len() > MAX_CAGE_VERTICES || faces.is_empty() {
        return Err("ケージの点数または面数が無効です。".into());
    }
    if vertices.iter().any(|p| {
        p.iter()
            .any(|x| !x.is_finite() || x.abs() > kb::limits::MAX_COORDINATE)
    }) {
        return Err("ケージの座標が無効です。".into());
    }
    let mut uses = Uses::new();
    let mut links = vec![Vec::<Edge>::new(); vertices.len()];
    let mut unique_faces = BTreeSet::new();
    let mut corners = 0usize;
    for (fi, f) in faces.iter().enumerate() {
        kb_stop(stop)?;
        corners = corners.saturating_add(f.len());
        if f.len() < 3 || corners > MAX_EDIT_CORNERS {
            return Err(format!("面 {fi}: 面の点数または編集上限が無効です。"));
        }
        let mut sorted = f.clone();
        sorted.sort_unstable();
        if sorted.iter().any(|&v| v as usize >= vertices.len())
            || sorted.windows(2).any(|w| w[0] == w[1])
            || !unique_faces.insert(sorted)
        {
            return Err(format!("面 {fi}: 点の参照または重複面が無効です。"));
        }
        let origin = vertices[f[0] as usize];
        let extent = f
            .iter()
            .map(|&v| norm(sub(vertices[v as usize], origin)))
            .fold(0., f64::max);
        if norm(area_vector(vertices, f)) <= extent * extent * 1e-12 {
            return Err(format!("面 {fi}: 面がつぶれています。"));
        }
        for i in 0..f.len() {
            let a = f[i];
            let b = f[(i + 1) % f.len()];
            let prev = f[(i + f.len() - 1) % f.len()];
            if vertices[a as usize] == vertices[b as usize] {
                return Err(format!("辺 {a}-{b}: 長さがゼロです。"));
            }
            let adjacent = uses.entry(key(a, b)).or_default();
            let forward = a < b;
            if adjacent.len() == 2 || adjacent.first().is_some_and(|&(_, dir)| dir == forward) {
                return Err(format!("辺 {a}-{b}: 非多様体または面方向の不整合です。"));
            }
            adjacent.push((fi, forward));
            links[a as usize].push((prev, b));
        }
    }
    for (v, pairs) in links.iter().enumerate() {
        kb_stop(stop)?;
        if pairs.is_empty() {
            // Keep unrelated unused control IDs; the edit never creates them.
            continue;
        }
        let mut graph = BTreeMap::<u32, Vec<u32>>::new();
        for &(a, b) in pairs {
            graph.entry(a).or_default().push(b);
            graph.entry(b).or_default().push(a);
        }
        let ends = graph.values().filter(|ns| ns.len() == 1).count();
        if (ends != 0 && ends != 2) || graph.values().any(|ns| ns.len() > 2) {
            return Err(format!("点 {v}: 非多様体の頂点です。"));
        }
        let mut seen = BTreeSet::new();
        let mut pending = graph.keys().next().copied().into_iter().collect::<Vec<_>>();
        while let Some(n) = pending.pop() {
            if seen.insert(n) {
                pending.extend(graph[&n].iter().copied());
            }
        }
        if seen.len() != graph.len() {
            return Err(format!("点 {v}: 面の接続が分離しています。"));
        }
    }
    Ok(uses)
}

fn check_tags(cage: &Cage, uses: &Uses) -> R<()> {
    if cage.creases.iter().any(|e| !uses.contains_key(e))
        || cage.semi_sharp.iter().any(|(e, w)| {
            !uses.contains_key(e)
                || cage.creases.contains(e)
                || !w.is_finite()
                || *w <= 0.
                || *w > MAX_SHARPNESS
        })
    {
        return Err("ケージの折り目が実在する辺を参照していないか、強さが無効です。".into());
    }
    Ok(())
}

fn boundary(uses: &Uses) -> BTreeSet<u32> {
    uses.iter()
        .filter(|(_, fs)| fs.len() == 1)
        .flat_map(|(&(a, b), _)| [a, b])
        .collect()
}

fn finish(
    vertices: Vec<P3>,
    faces: Vec<Vec<u32>>,
    hard: BTreeSet<Edge>,
    semi: BTreeMap<Edge, f64>,
    stop: Stop,
) -> R<Cage> {
    let uses = validate(&vertices, &faces, stop)?;
    if hard
        .iter()
        .chain(semi.keys())
        .any(|e| !uses.contains_key(e))
    {
        return Err("編集後の折り目が辺を参照していません。".into());
    }
    Cage::build(vertices, faces, hard, semi, None, stop)
}

impl Cage {
    fn direct_uses(&self, stop: Stop) -> R<Uses> {
        if self.ts.is_some() {
            return Err("この編集は通常の SubD・格子ケージ専用です。".into());
        }
        let uses = validate(&self.vertices, &self.faces, stop)?;
        check_tags(self, &uses)?;
        Ok(uses)
    }

    /// Insert a complete midpoint cut across the quad ring containing a numbered
    /// edge. No T-junctions: stop only at a real boundary or at ring closure.
    /// Grid cages become general Catmull-Clark cages, as with creases.
    pub fn insert_edge_ring(&self, seed: usize, stop: Stop) -> R<Cage> {
        let uses = self.direct_uses(stop)?;
        let start = uses.keys().nth(seed).copied().ok_or("辺番号が無効です。")?;
        let mut ring = BTreeSet::new();
        let mut cuts = BTreeMap::<usize, usize>::new();
        let mut pending = vec![start];
        while let Some(e) = pending.pop() {
            kb_stop(stop)?;
            if !ring.insert(e) {
                continue;
            }
            for &(fi, _) in &uses[&e] {
                let f = &self.faces[fi];
                if f.len() != 4 {
                    return Err(format!("面 {fi}: 四角形以外の面を横断できません。"));
                }
                let k = (0..4)
                    .find(|&i| key(f[i], f[(i + 1) % 4]) == e)
                    .ok_or("辺と面の参照が不整合です。")?;
                if let Some(&prior) = cuts.get(&fi) {
                    if k != prior && k != (prior + 2) % 4 {
                        return Err("辺リングが同じ面を別方向から横断します。".into());
                    }
                } else {
                    cuts.insert(fi, k);
                }
                pending.push(key(f[(k + 2) % 4], f[(k + 3) % 4]));
            }
        }
        if self.vertices.len().saturating_add(ring.len()) > MAX_CAGE_VERTICES
            || self.refined_face_count().saturating_add(4 * cuts.len()) > MAX_EDIT_CORNERS
        {
            return Err("辺リング挿入が編集上限を超えます。".into());
        }
        let mut vertices = self.vertices.clone();
        let mut mids = BTreeMap::new();
        let mut hard = self.creases.clone();
        let mut semi = self.semi_sharp.clone();
        for &(a, b) in &ring {
            kb_stop(stop)?;
            let m = vertices.len() as u32;
            let p = vertices[a as usize];
            let q = vertices[b as usize];
            vertices.push(add(p, scale(sub(q, p), 0.5)));
            mids.insert((a, b), m);
            if hard.remove(&(a, b)) {
                hard.extend([key(a, m), key(m, b)]);
            }
            if let Some(w) = semi.remove(&(a, b)) {
                semi.extend([(key(a, m), w), (key(m, b), w)]);
            }
        }
        let mut faces = self.faces.clone();
        for (fi, k) in cuts {
            kb_stop(stop)?;
            let f = &self.faces[fi];
            let [a, b, c, d] = [f[k], f[(k + 1) % 4], f[(k + 2) % 4], f[(k + 3) % 4]];
            let m = mids[&key(a, b)];
            let n = mids[&key(c, d)];
            faces[fi] = vec![a, m, n, d];
            faces.push(vec![m, b, c, n]);
        }
        finish(vertices, faces, hard, semi, stop)
    }

    /// Extrude one edge-connected face region as a single cap, in its
    /// area-weighted normal direction. No walls on shared interior edges.
    /// The old rim stays in place; only interior controls move in place.
    pub fn extrude_region(&self, selection: &[usize], distance: f64, stop: Stop) -> R<Cage> {
        if !distance.is_finite() || distance == 0. || distance.abs() > kb::limits::MAX_COORDINATE {
            return Err("領域の押し出し距離は有限の非ゼロ値にしてください。".into());
        }
        let uses = self.direct_uses(stop)?;
        let selected: BTreeSet<_> = selection.iter().copied().collect();
        if selected.is_empty() || selected.iter().any(|&f| f >= self.faces.len()) {
            return Err("押し出す面の選択が無効です。".into());
        }

        let mut seen = BTreeSet::new();
        let mut pending = selected.first().copied().into_iter().collect::<Vec<_>>();
        let mut selected_edges = BTreeSet::new();
        let mut selected_vertices = BTreeSet::new();
        let mut rim = Vec::<Edge>::new();
        let mut normal = [0.; 3];
        while let Some(fi) = pending.pop() {
            kb_stop(stop)?;
            if !seen.insert(fi) {
                continue;
            }
            let face = &self.faces[fi];
            normal = add(normal, area_vector(&self.vertices, face));
            for (&a, &b) in face.iter().zip(face.iter().cycle().skip(1)) {
                selected_vertices.insert(a);
                let e = key(a, b);
                selected_edges.insert(e);
                let mut internal = false;
                for &(other, _) in &uses[&e] {
                    if other != fi && selected.contains(&other) {
                        internal = true;
                        pending.push(other);
                    }
                }
                if !internal {
                    rim.push((a, b));
                }
            }
        }
        if seen != selected || rim.is_empty() {
            return Err("連結した境界のある面領域を選んでください。".into());
        }

        // Every rim vertex must have exactly one incoming and one outgoing rim edge.
        // This rejects pinched regions (including touching hole loops).
        let mut incoming = BTreeSet::new();
        let mut outgoing = BTreeSet::new();
        for &(a, b) in &rim {
            if !outgoing.insert(a) || !incoming.insert(b) {
                return Err("面領域の境界が頂点で分岐しています。".into());
            }
        }
        if incoming != outgoing {
            return Err("面領域の境界が閉じていません。".into());
        }
        if self.vertices.len().saturating_add(incoming.len()) > MAX_CAGE_VERTICES
            || self.refined_face_count().saturating_add(4 * rim.len()) > MAX_EDIT_CORNERS
        {
            return Err("領域の押し出しが編集上限を超えます。".into());
        }

        let len = norm(normal);
        if len == 0. || !len.is_finite() {
            return Err("領域の共通法線を決められません。".into());
        }
        let unit = scale(normal, 1. / len);
        for &fi in &selected {
            kb_stop(stop)?;
            let n = area_vector(&self.vertices, &self.faces[fi]);
            if n.iter().zip(unit).map(|(a, b)| a * b).sum::<f64>() <= norm(n) * 1e-12 {
                return Err(format!("面 {fi}: 共通押し出し方向が面と整合しません。"));
            }
        }
        let delta = scale(unit, distance);
        let mut vertices = self.vertices.clone();
        let mut cap = BTreeMap::new();
        for v in selected_vertices {
            kb_stop(stop)?;
            let moved = add(vertices[v as usize], delta);
            if moved == vertices[v as usize] {
                return Err("押し出し距離が座標の分解能より小さいです。".into());
            }
            let target = if incoming.contains(&v) {
                let id = vertices.len() as u32;
                vertices.push(moved);
                id
            } else {
                vertices[v as usize] = moved;
                v
            };
            cap.insert(v, target);
        }
        let mut faces = self.faces.clone();
        for &fi in &selected {
            faces[fi] = self.faces[fi].iter().map(|v| cap[v]).collect();
        }
        for (a, b) in rim {
            faces.push(vec![a, b, cap[&b], cap[&a]]);
        }

        // Keep every tag on a surviving original edge. Copy tags on selected
        // cap edges to their new endpoints; do not tag newly created wall edges.
        let mut surviving = BTreeSet::new();
        for f in &faces {
            kb_stop(stop)?;
            surviving.extend(
                f.iter()
                    .zip(f.iter().cycle().skip(1))
                    .map(|(&a, &b)| key(a, b)),
            );
        }
        let destinations = |e: Edge| {
            let mut targets = Vec::new();
            if surviving.contains(&e) {
                targets.push(e);
            }
            if selected_edges.contains(&e) {
                targets.push(key(cap[&e.0], cap[&e.1]));
            }
            targets
        };
        let hard = self.creases.iter().flat_map(|&e| destinations(e)).collect();
        let semi = self
            .semi_sharp
            .iter()
            .flat_map(|(&e, &w)| destinations(e).into_iter().map(move |t| (t, w)))
            .collect();
        finish(vertices, faces, hard, semi, stop)
    }

    /// Move only selected non-boundary controls, keeping the representation
    /// and all existing crease tags. Reject a collapsed candidate before build.
    pub fn move_interior(&self, selection: &[usize], d: P3, stop: Stop) -> R<Cage> {
        let uses = self.direct_uses(stop)?;
        if d.iter()
            .any(|x| !x.is_finite() || x.abs() > kb::limits::MAX_COORDINATE)
            || selection.iter().any(|&v| v >= self.vertices.len())
        {
            return Err("移動量または点番号が無効です。".into());
        }
        let pins = boundary(&uses);
        let targets: BTreeSet<_> = selection
            .iter()
            .copied()
            .filter(|v| !pins.contains(&(*v as u32)))
            .collect();
        if targets.is_empty() {
            return Err("境界以外の点を選んでください。".into());
        }
        let mut vertices = self.vertices.clone();
        for v in targets {
            kb_stop(stop)?;
            vertices[v] = add(vertices[v], d);
        }
        validate(&vertices, &self.faces, stop)?;
        self.with_vertices(vertices, stop)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sheet(nx: u32, ny: u32) -> Cage {
        let vertices = (0..=ny)
            .flat_map(|y| (0..=nx).map(move |x| [f64::from(x), f64::from(y), 0.]))
            .collect();
        let faces = (0..ny)
            .flat_map(|y| {
                (0..nx).map(move |x| {
                    let a = y * (nx + 1) + x;
                    vec![a, a + 1, a + nx + 2, a + nx + 1]
                })
            })
            .collect();
        Cage::from_stored(vertices, faces, BTreeSet::new(), BTreeMap::new(), &|| false).unwrap()
    }

    fn edge_id(c: &Cage, a: u32, b: u32) -> usize {
        c.edges().iter().position(|e| *e == key(a, b)).unwrap()
    }

    #[test]
    fn open_ring_preserves_rim_and_split_crease_weights() {
        let c = sheet(2, 1);
        let c = c
            .semi_sharp_crease(&[edge_id(&c, 0, 3)], 2.5, &|| false)
            .unwrap();
        let next = c.insert_edge_ring(edge_id(&c, 0, 3), &|| false).unwrap();
        assert_eq!((next.vertices.len(), next.faces.len()), (9, 4));
        assert_eq!(&next.vertices[..6], c.vertices());
        assert_eq!(next.vertices[6], [0., 0.5, 0.]);
        assert_eq!(next.semi_sharp[&key(0, 6)], 2.5);
        assert_eq!(next.semi_sharp[&key(3, 6)], 2.5);
        assert!(!next.semi_sharp.contains_key(&key(0, 3)));
        assert!(next.faces.iter().all(|f| f.len() == 4));
        let uses = validate(&next.vertices, &next.faces, &|| false).unwrap();
        assert_eq!(uses.values().filter(|fs| fs.len() == 1).count(), 8);
    }

    #[test]
    fn closed_ring_has_no_boundary_and_replays() {
        let c = Cage::box_cage(4., 4., 4., &|| false).unwrap();
        let c = c.crease(&[edge_id(&c, 0, 4)], &|| false).unwrap();
        let op = EditOp::InsertRing {
            topology: c.brush_topology_key(),
            seed: edge_id(&c, 0, 4),
        };
        let next = c
            .apply_edits(&edits_text(std::slice::from_ref(&op)), &|| false)
            .unwrap();
        assert_eq!((next.vertices.len(), next.faces.len()), (12, 10));
        assert_eq!(next.creases.len(), 2);
        let uses = validate(&next.vertices, &next.faces, &|| false).unwrap();
        assert!(uses.values().all(|fs| fs.len() == 2));
        assert!(next.edit(&op, &|| false).is_err());
        assert!(c.edit(&op, &|| true).is_err());
    }

    #[test]
    fn region_has_no_internal_wall_and_keeps_rim() {
        let c = sheet(2, 1);
        let c = c.crease(&[edge_id(&c, 1, 4)], &|| false).unwrap();
        let next = c.extrude_region(&[1, 0, 1], 2., &|| false).unwrap();
        assert_eq!((next.vertices.len(), next.faces.len()), (12, 8));
        assert_eq!(&next.vertices[..6], c.vertices());
        assert!(next.vertices[6..].iter().all(|p| p[2] == 2.));
        assert_eq!(next.creases, BTreeSet::from([key(7, 10)]));
        let uses = validate(&next.vertices, &next.faces, &|| false).unwrap();
        assert_eq!(uses.values().filter(|fs| fs.len() == 1).count(), 6);
        assert_eq!(next, c.extrude_region(&[0, 1], 2., &|| false).unwrap());
    }

    #[test]
    fn region_closed_box_and_invalid_requests() {
        let c = Cage::box_cage(4., 4., 4., &|| false).unwrap();
        let next = c.extrude_region(&[1, 2], 1., &|| false).unwrap();
        assert_eq!((next.vertices.len(), next.faces.len()), (14, 12));
        let uses = validate(&next.vertices, &next.faces, &|| false).unwrap();
        assert!(uses.values().all(|fs| fs.len() == 2));
        assert!(c.extrude_region(&[0, 1], 1., &|| false).is_err());
        assert!(
            c.extrude_region(&[0, 1, 2, 3, 4, 5], 1., &|| false)
                .is_err()
        );
        assert!(c.extrude_region(&[99], 1., &|| false).is_err());
        assert!(c.extrude_region(&[1], 0., &|| false).is_err());
        assert!(c.extrude_region(&[1], f64::NAN, &|| false).is_err());
    }

    #[test]
    fn boundary_locked_move_keeps_every_rim_control() {
        let c = sheet(2, 2);
        let next = c
            .move_interior(&[0, 4, 4, 8], [0., 0., 1.], &|| false)
            .unwrap();
        assert_eq!(next.vertices[4], [1., 1., 1.]);
        for i in [0, 1, 2, 3, 5, 6, 7, 8] {
            assert_eq!(next.vertices[i], c.vertices[i]);
        }
        assert_eq!(next.faces, c.faces);
        assert!(c.move_interior(&[0, 1], [0., 0., 1.], &|| false).is_err());
        assert!(c.move_interior(&[4], [-1., -1., 0.], &|| false).is_err());
    }

    #[test]
    fn validator_rejects_bow_tie_duplicate_winding_and_three_uses() {
        let p = vec![
            [0., 0., 0.],
            [1., 0., 0.],
            [0., 1., 0.],
            [-1., 0., 0.],
            [0., -1., 0.],
            [0., 0., 1.],
        ];
        for faces in [
            vec![vec![0, 1, 2], vec![0, 3, 4]],
            vec![vec![0, 1, 2], vec![2, 1, 0]],
            vec![vec![0, 1, 2], vec![0, 1, 5]],
            vec![vec![0, 1, 2], vec![1, 0, 5], vec![0, 1, 4]],
        ] {
            assert!(validate(&p, &faces, &|| false).is_err());
        }
    }

    #[test]
    fn ring_rejects_nonquad_and_boundary_aware_edit_roundtrip() {
        let c = Cage::from_stored(
            vec![[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]],
            vec![vec![0, 1, 2]],
            BTreeSet::new(),
            BTreeMap::new(),
            &|| false,
        )
        .unwrap();
        assert!(c.insert_edge_ring(0, &|| false).is_err());
        let c = sheet(2, 2);
        let ops = vec![EditOp::MoveInterior {
            topology: c.brush_topology_key(),
            verts: vec![4],
            d: [0., 0., 0.25],
        }];
        assert_eq!(parse_edits(&edits_text(&ops)).unwrap(), ops);
        let moved = c.apply_edits(&edits_text(&ops), &|| false).unwrap();
        let extrusion = EditOp::ExtrudeRegion {
            topology: moved.brush_topology_key(),
            faces: vec![0],
            d: 0.5,
        };
        let ops = [ops[0].clone(), extrusion];
        assert!(c.apply_edits(&edits_text(&ops), &|| false).is_ok());
    }
}
