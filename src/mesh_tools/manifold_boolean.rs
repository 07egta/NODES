//! Strict f64 triangle-mesh booleans using manifold-rust.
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
    let origin = *left.vertices.first().ok_or("入力Aのメッシュが空です。")?;
    let left = import(left, origin, "A", cancel)?;
    let right = import(right, origin, "B", cancel)?;
    cancelled(cancel)?;
    // Strict mode admits closed, consistently oriented meshes. An invalid
    // operand receives an error above instead of being reinterpreted as soup.
    let result = left.boolean_with_engine(&right, op, BooleanEngine::Exact);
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
    if output.num_prop != 3
        || !output.vert_properties.len().is_multiple_of(3)
        || !output.tri_verts.len().is_multiple_of(3)
        || !output.merge_from_vert.is_empty()
        || !output.merge_to_vert.is_empty()
    {
        return Err("メッシュブーリアンの結果を読み取れませんでした。".into());
    }
    let vertices = output
        .vert_properties
        .chunks_exact(3)
        .map(|p| [p[0] + origin[0], p[1] + origin[1], p[2] + origin[2]])
        .collect();
    let triangles = output
        .tri_verts
        .chunks_exact(3)
        .map(|tri| [tri[0], tri[1], tri[2]])
        .collect();
    cancelled(cancel)?;
    Ok(Mesh {
        vertices,
        triangles,
    })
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
