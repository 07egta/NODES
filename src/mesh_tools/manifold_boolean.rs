//! Strict f64 triangle-mesh booleans using manifold-rust.
//! A canonical empty result (no vertices or triangles) can be used as an
//! operand of a later Boolean.
use crate::engine::{cancelled, validate_mesh};
use crate::model::{MAX_TRIANGLES, MAX_VERTICES, Mesh};
use manifold_rust::manifold::Manifold;
use manifold_rust::types::{BooleanEngine, Error, MeshGLP, OpType};

const MAX_OPERAND_TRIANGLES: usize = 8192;

pub(crate) fn apply(
    left: &Mesh,
    right: &Mesh,
    operation: f64,
    cancel: &dyn Fn() -> bool,
) -> Result<Mesh, String> {
    let op = match operation {
        0.0 => OpType::Add,
        1.0 => OpType::Subtract,
        2.0 => OpType::Intersect,
        _ => return Err("演算は 0（和）、1（差）、2（積）から選んでください。".into()),
    };
    cancelled(cancel)?;
    if left.triangles.len().saturating_add(right.triangles.len()) > MAX_OPERAND_TRIANGLES
        || left.vertices.len().saturating_add(right.vertices.len()) > 3 * MAX_OPERAND_TRIANGLES
    {
        return Err("メッシュを簡略化して、合計の三角形を8,192以下にしてください。".into());
    }
    let left_empty = left.vertices.is_empty() && left.triangles.is_empty();
    let right_empty = right.vertices.is_empty() && right.triangles.is_empty();
    let (result, origin) = if left_empty || right_empty {
        if left_empty && right_empty {
            return Ok(Mesh::default());
        }
        // Validate the other operand even if the identity returns empty.
        // A point-only mesh is not a canonical empty solid.
        let (other, name) = if left_empty {
            (right, "B")
        } else {
            (left, "A")
        };
        let origin = *other
            .vertices
            .first()
            .ok_or_else(|| format!("入力{name}のメッシュが空です。"))?;
        let other = import(other, origin, name, cancel)?;
        if matches!(op, OpType::Intersect) || left_empty && matches!(op, OpType::Subtract) {
            cancelled(cancel)?;
            return Ok(Mesh::default());
        }
        // Keep the existing native mesh decoder, even for a set identity.
        (other, origin)
    } else {
        let origin = *left.vertices.first().ok_or("入力Aのメッシュが空です。")?;
        let left = import(left, origin, "A", cancel)?;
        let right = import(right, origin, "B", cancel)?;
        cancelled(cancel)?;
        // Strict mode validates each closed operand before computing a result.
        (
            left.boolean_with_engine(&right, op, BooleanEngine::Exact),
            origin,
        )
    };
    cancelled(cancel)?;
    if result.status() != Error::NoError {
        return Err(format!(
            "メッシュのブーリアンに失敗しました（{:?}）。",
            result.status()
        ));
    }
    let result = without_degenerate_parts(result);
    cancelled(cancel)?;
    if result.status() != Error::NoError {
        return Err(format!(
            "メッシュのブーリアンに失敗しました（{:?}）。",
            result.status()
        ));
    }
    if result.num_vert() > MAX_VERTICES || result.num_tri() > MAX_TRIANGLES {
        return Err("ブーリアン結果の頂点数または三角形数が上限を超えました。".into());
    }
    if result.num_tri() == 0 {
        return Ok(Mesh::default());
    }

    let output = result.get_mesh_glp::<f64, u32>(-1);
    let (positions, position_remainder) = output.vert_properties.as_chunks::<3>();
    let (faces, face_remainder) = output.tri_verts.as_chunks::<3>();
    if output.num_prop != 3
        || !position_remainder.is_empty()
        || !face_remainder.is_empty()
        || !output.merge_from_vert.is_empty()
        || !output.merge_to_vert.is_empty()
    {
        return Err("メッシュブーリアンの結果を読み取れませんでした。".into());
    }
    let vertices = positions
        .iter()
        .map(|&[x, y, z]| [x + origin[0], y + origin[1], z + origin[2]])
        .collect();
    let mut mesh = Mesh {
        vertices,
        triangles: faces.to_vec(),
    };
    heal::heal_small_triangles(&mut mesh, cancel)?;
    cancelled(cancel)?;
    Ok(mesh)
}

/// The exact engine can leave near-collinear sliver triangles where cut
/// edges meet existing ones, and a zero-thickness sheet where two operands only
/// share a face. Neither is part of the solid: the slivers fail the zero-area
/// check of every mesh output, and a sheet is not a closed solid at all.
/// Collapse slivers at the result's own tolerance, then drop each connected
/// part thinner than that tolerance. Cavity shells (negative volume) stay.
fn without_degenerate_parts(result: Manifold) -> Manifold {
    if result.num_tri() == 0 {
        return result;
    }
    let result = result.simplify(0.0);
    let parts = result.decompose();
    let count = parts.len();
    let solid: Vec<Manifold> = parts
        .into_iter()
        .filter(|part| part.volume().abs() > part.get_tolerance() * part.surface_area())
        .collect();
    if solid.len() == count {
        result
    } else {
        Manifold::compose(&solid)
    }
}

fn import(
    mesh: &Mesh,
    origin: [f64; 3],
    name: &str,
    cancel: &dyn Fn() -> bool,
) -> Result<Manifold, String> {
    if mesh.triangles.is_empty() {
        return Err(format!("入力{name}のメッシュに面がありません。"));
    }
    validate_mesh(mesh, cancel)?;
    let geometry = MeshGLP::<f64, u32> {
        num_prop: 3,
        vert_properties: mesh
            .vertices
            .iter()
            .flat_map(|p| [p[0] - origin[0], p[1] - origin[1], p[2] - origin[2]])
            .collect(),
        tri_verts: mesh.triangles.iter().copied().flatten().collect(),
        ..MeshGLP::default()
    };
    let solid = Manifold::from_mesh_glp(&geometry);
    cancelled(cancel)?;
    let volume = solid.volume();
    if solid.status() != Error::NoError || !volume.is_finite() || volume <= 0.0 {
        return Err(format!(
            "入力{name}は面の向きがそろった閉メッシュにしてください（{:?}）。",
            solid.status()
        ));
    }
    Ok(solid)
}

#[path = "manifold_boolean_heal.rs"]
mod heal;

#[cfg(test)]
#[path = "manifold_boolean_fuzz.rs"]
mod fuzz;

#[cfg(test)]
mod tests {
    use super::*;

    fn tetrahedron(x: f64) -> Mesh {
        Mesh {
            vertices: vec![[x, 0., 0.], [x + 1., 0., 0.], [x, 1., 0.], [x, 0., 1.]],
            triangles: vec![[0, 2, 1], [0, 1, 3], [0, 3, 2], [1, 2, 3]],
        }
    }

    #[test]
    fn empty_intersection_composes_with_later_boolean_operations() {
        let (a, disjoint) = (tetrahedron(0.), tetrahedron(4.));
        let stop = &|| false;
        let empty = apply(&a, &disjoint, 2., stop).unwrap();
        assert_eq!(empty, Mesh::default());

        for (left, right, op) in [(&empty, &a, 0.), (&a, &empty, 0.), (&a, &empty, 1.)] {
            let unchanged = apply(left, right, op, stop).unwrap();
            assert_eq!(unchanged.triangles.len(), a.triangles.len());
            assert_eq!(unchanged.vertices.len(), a.vertices.len());
            assert!(a.vertices.iter().all(|p| unchanged.vertices.contains(p)));
            for face in unchanged.triangles {
                let mapped = face.map(|i| {
                    a.vertices
                        .iter()
                        .position(|p| *p == unchanged.vertices[i as usize])
                        .unwrap() as u32
                });
                assert!(a.triangles.iter().any(|t| {
                    mapped == *t || mapped == [t[1], t[2], t[0]] || mapped == [t[2], t[0], t[1]]
                }));
            }
        }
        assert_eq!(apply(&empty, &a, 1., stop), Ok(empty.clone()));
        assert_eq!(apply(&empty, &a, 2., stop), Ok(empty.clone()));
        assert_eq!(apply(&a, &empty, 2., stop), Ok(empty.clone()));
        for op in [0., 1., 2.] {
            assert_eq!(apply(&empty, &empty, op, stop), Ok(empty.clone()));
        }
    }

    #[test]
    fn face_contact_intersection_is_empty_instead_of_a_flat_sheet() {
        let a = crate::engine::box_mesh(2., 2., 2.);
        let shifted = |m: &Mesh, t: [f64; 3]| Mesh {
            vertices: m
                .vertices
                .iter()
                .map(|p| [p[0] + t[0], p[1] + t[1], p[2] + t[2]])
                .collect(),
            triangles: m.triangles.clone(),
        };
        let stop = &|| false;
        for b in [
            shifted(&a, [2., 0., 0.]),
            shifted(&crate::engine::box_mesh(2., 3., 1.), [2., 0.5, 0.5]),
        ] {
            // Before: four triangles of zero volume, a sheet on the shared face.
            assert_eq!(apply(&a, &b, 2., stop), Ok(Mesh::default()));
            let union = apply(&a, &b, 0., stop).unwrap();
            fuzz::closed_oriented(&union).unwrap();
            let expected = fuzz::signed_volume(&a) + fuzz::signed_volume(&b);
            assert!((fuzz::signed_volume(&union) - expected).abs() < 1e-12);
            let cut = apply(&a, &b, 1., stop).unwrap();
            fuzz::closed_oriented(&cut).unwrap();
            assert!((fuzz::signed_volume(&cut) - 8.).abs() < 1e-12);
        }
    }

    #[test]
    fn empty_operand_does_not_hide_other_invalid_input_or_cancellation() {
        let empty = Mesh::default();
        let valid = tetrahedron(0.);
        let mut open = valid.clone();
        open.triangles.pop();
        let mut mismatched = valid.clone();
        mismatched.triangles[0].swap(1, 2);
        let points = Mesh {
            vertices: vec![[0.; 3]],
            triangles: Vec::new(),
        };
        let no_vertices = Mesh {
            vertices: Vec::new(),
            triangles: vec![[0, 1, 2]],
        };
        let too_large = Mesh {
            vertices: valid.vertices.clone(),
            triangles: vec![[0, 2, 1]; MAX_OPERAND_TRIANGLES + 1],
        };
        for bad in [open, mismatched, points, no_vertices] {
            for op in [0., 1., 2.] {
                assert!(apply(&bad, &empty, op, &|| false).is_err());
                assert!(apply(&empty, &bad, op, &|| false).is_err());
            }
        }
        assert!(
            apply(&empty, &too_large, 0., &|| false)
                .unwrap_err()
                .contains("8,192")
        );
        assert!(apply(&empty, &valid, 0., &|| true).is_err());
        assert!(apply(&empty, &empty, 0., &|| true).is_err());
        assert!(apply(&empty, &empty, 3., &|| false).is_err());
    }
}
