//! Compact indexed-triangle incidence. Coordinates and geometric validity are
//! deliberately outside this index. All rows are sorted by original face ID.

/// Independent low-level limits. App nodes still enforce the existing model caps.
pub const MAX_INDEX_TRIANGLES: usize = 10_000_000;
pub const MAX_INDEX_VERTICES: usize = 30_000_000;

#[derive(Debug)]
pub struct Incidence {
    offsets: Vec<u32>,
    faces: Vec<u32>,
}

fn check_stop(stop: &dyn Fn() -> bool) -> Result<(), String> {
    if stop() {
        Err("メッシュ位相照会を中止しました。".into())
    } else {
        Ok(())
    }
}

fn zeroed(n: usize) -> Result<Vec<u32>, String> {
    let mut result = Vec::new();
    result
        .try_reserve_exact(n)
        .map_err(|_| "メッシュ隣接表のメモリを確保できません。".to_string())?;
    result.resize(n, 0);
    Ok(result)
}

impl Incidence {
    /// Build by count/prefix/fill in O(vertices + triangles).
    /// Reuse offsets as write cursors, then restore row boundaries in place.
    /// The retained index is four bytes per offset and triangle corner.
    pub fn build(
        vertex_count: usize,
        triangles: &[[u32; 3]],
        stop: &dyn Fn() -> bool,
    ) -> Result<Self, String> {
        check_stop(stop)?;
        if vertex_count > MAX_INDEX_VERTICES || triangles.len() > MAX_INDEX_TRIANGLES {
            return Err("メッシュ隣接表が上限を超えています。".into());
        }
        let mut offsets = zeroed(vertex_count + 1)?;
        for (face, t) in triangles.iter().enumerate() {
            if face.is_multiple_of(512) {
                check_stop(stop)?;
            }
            if t[0] == t[1] || t[1] == t[2] || t[2] == t[0] {
                return Err("同じ頂点番号を繰り返す面は位相を照会できません。".into());
            }
            for &v in t {
                if v as usize >= vertex_count {
                    return Err("面の頂点番号が範囲外です。".into());
                }
                // The admitted corner count is at most 30 million.
                offsets[v as usize + 1] += 1;
            }
        }
        for i in 1..offsets.len() {
            if i.is_multiple_of(4096) {
                check_stop(stop)?;
            }
            offsets[i] += offsets[i - 1];
        }
        check_stop(stop)?;
        let mut faces = zeroed(triangles.len() * 3)?;
        for (face, t) in triangles.iter().enumerate() {
            if face.is_multiple_of(512) {
                check_stop(stop)?;
            }
            for &v in t {
                let cursor = &mut offsets[v as usize];
                faces[*cursor as usize] = face as u32;
                *cursor += 1;
            }
        }
        // Cursor for vertex v now equals the original end of row v.
        // Shift in bounded chunks to keep cancellation responsive.
        let mut end = vertex_count;
        while end != 0 {
            check_stop(stop)?;
            let start = end.saturating_sub(4096);
            offsets.copy_within(start..end, start + 1);
            end = start;
        }
        offsets[0] = 0;
        check_stop(stop)?;
        Ok(Self { offsets, faces })
    }

    /// Sorted incident faces; isolated or out-of-range vertices return no faces.
    pub fn vertex_faces(&self, vertex: u32) -> &[u32] {
        let v = vertex as usize;
        if v >= self.offsets.len() - 1 {
            return &[];
        }
        &self.faces[self.offsets[v] as usize..self.offsets[v + 1] as usize]
    }

    /// Visit all faces of an undirected edge in ascending original face order.
    /// Intersect vertex rows; no second edge table, even for non-manifold edges.
    pub fn visit_edge_faces(
        &self,
        a: u32,
        b: u32,
        stop: &dyn Fn() -> bool,
        mut visit: impl FnMut(u32) -> Result<(), String>,
    ) -> Result<(), String> {
        check_stop(stop)?;
        if a == b {
            return Err("辺には異なる2つの頂点番号が必要です。".into());
        }
        let a = self.vertex_faces(a);
        let b = self.vertex_faces(b);
        let (small, large) = if a.len() <= b.len() { (a, b) } else { (b, a) };
        if small.is_empty() {
            return Ok(());
        }
        // Merge similarly sized rows in linear time; binary searches avoid
        // walking a huge non-manifold star when the other row is short.
        if large.len() / small.len() <= 8 {
            let mut j = 0;
            let mut steps = 0usize;
            for &face in small {
                while j < large.len() && large[j] < face {
                    j += 1;
                    steps += 1;
                    if steps.is_multiple_of(512) {
                        check_stop(stop)?;
                    }
                }
                steps += 1;
                if steps.is_multiple_of(512) {
                    check_stop(stop)?;
                }
                if j == large.len() {
                    break;
                }
                if large[j] == face {
                    visit(face)?;
                }
            }
        } else {
            for (i, &face) in small.iter().enumerate() {
                if i.is_multiple_of(512) {
                    check_stop(stop)?;
                }
                if large.binary_search(&face).is_ok() {
                    visit(face)?;
                }
            }
        }
        check_stop(stop)
    }

    /// Bytes reserved by the two index buffers (not allocator metadata).
    pub fn allocated_bytes(&self) -> usize {
        (self.offsets.capacity() + self.faces.capacity()) * size_of::<u32>()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_and_edges_match_reference_for_generated_mesh() {
        let mut state = 31u32;
        let mut tris = Vec::new();
        for _ in 0..1000 {
            let mut t = [0; 3];
            for v in &mut t {
                state = state.wrapping_mul(1664525).wrapping_add(1013904223);
                *v = (state >> 16) % 61;
            }
            if t[0] != t[1] && t[1] != t[2] && t[2] != t[0] {
                tris.push(t);
            }
        }
        // Identical and reversed duplicate faces are distinct face IDs.
        tris.extend([[0, 1, 2], [2, 1, 0], [0, 1, 3]]);
        let index = Incidence::build(64, &tris, &|| false).unwrap();
        for a in 0..64u32 {
            let expected: Vec<_> = tris
                .iter()
                .enumerate()
                .filter(|(_, t)| t.contains(&a))
                .map(|(f, _)| f as u32)
                .collect();
            assert_eq!(index.vertex_faces(a), expected);
            for b in 0..64u32 {
                if a == b {
                    continue;
                }
                let expected: Vec<_> = tris
                    .iter()
                    .enumerate()
                    .filter(|(_, t)| t.contains(&a) && t.contains(&b))
                    .map(|(f, _)| f as u32)
                    .collect();
                let mut actual = Vec::new();
                index
                    .visit_edge_faces(a, b, &|| false, |f| {
                        actual.push(f);
                        Ok(())
                    })
                    .unwrap();
                assert_eq!(actual, expected);
            }
        }
        assert!(index.vertex_faces(64).is_empty());
    }

    #[test]
    fn skewed_degree_empty_invalid_and_cancel() {
        let mut tris: Vec<_> = (2..1024).map(|v| [0, 1, v]).collect();
        tris.push([1, 1024, 1025]);
        let index = Incidence::build(1027, &tris, &|| false).unwrap();
        let mut found = Vec::new();
        index
            .visit_edge_faces(0, 1023, &|| false, |f| {
                found.push(f);
                Ok(())
            })
            .unwrap();
        assert_eq!(found, [1021]);
        assert!(index.vertex_faces(1026).is_empty());
        assert!(Incidence::build(0, &[], &|| false).is_ok());
        assert!(Incidence::build(2, &[[0, 1, 2]], &|| false).is_err());
        assert!(Incidence::build(2, &[[0, 1, 0]], &|| false).is_err());
        assert!(Incidence::build(MAX_INDEX_VERTICES + 1, &[], &|| false).is_err());
        assert!(Incidence::build(3, &[[0, 1, 2]], &|| true).is_err());
        assert!(index.visit_edge_faces(0, 1, &|| true, |_| Ok(())).is_err());
    }
}
