//! Public API regression for the triangle BVH, exercised by the root CI test suite.
use solidcraft_geom::{Aabb3, Mesh, MeshIndex, Vec3};

fn tiles() -> Mesh {
    let mut mesh = Mesh::default();
    for y in 0..16 {
        for x in 0..16 {
            let a = Vec3::new(f64::from(x) * 2.0, f64::from(y) * 2.0, 0.0);
            let id = mesh.positions.len() as u32;
            mesh.positions.extend([a, a + Vec3::X, a + Vec3::Y]);
            mesh.triangles.push([id, id + 1, id + 2]);
        }
    }
    mesh
}

#[test]
fn indexed_triangle_queries_survive_vertex_edits() {
    let mut mesh = tiles();
    let mut index = MeshIndex::new(&mesh);
    let ray = Vec3::new(0.0, 0.0, -1.0);
    for step in 0..3 {
        if step > 0 {
            for p in &mut mesh.positions {
                p.z += 2.0;
            }
            assert!(index.refit(&mesh));
        }
        let z = f64::from(step) * 2.0;
        for y in 0..16 {
            for x in 0..16 {
                let id = (y * 16 + x) as usize;
                let p = Vec3::new(
                    f64::from(x) * 2.0 + 0.25,
                    f64::from(y) * 2.0 + 0.25,
                    z + 5.0,
                );
                assert_eq!(index.raycast(&mesh, p, ray), Some((5.0, id)));
                assert_eq!(index.nearest_triangle(&mesh, p), Some((5.0, id)));
                let region = Aabb3 {
                    min: p - Vec3::new(0.125, 0.125, 5.0),
                    max: p + Vec3::new(0.125, 0.125, 1.0),
                };
                assert_eq!(index.triangles_in_bounds(&mesh, &region), vec![id]);
            }
        }
        assert!(index.triangle_index_bytes() > 0);
    }
}

#[test]
fn refit_preserves_equal_hit_ties_and_region_membership() {
    let mut mesh = tiles();
    mesh.triangles.push(mesh.triangles[0]);
    let mut index = MeshIndex::new(&mesh);
    let p = Vec3::new(0.25, 0.25, 1.0);
    assert_eq!(index.nearest_triangle(&mesh, p), Some((1.0, 0)));
    assert_eq!(index.raycast(&mesh, p, -Vec3::Z), Some((1.0, 0)));
    let region = Aabb3 {
        min: Vec3::ZERO,
        max: Vec3::new(1.0, 1.0, 0.0),
    };
    assert_eq!(index.triangles_in_bounds(&mesh, &region), vec![0, 256]);
    mesh.positions[0].x = f64::NAN;
    assert!(!index.refit(&mesh));
    assert!(index.triangles_in_bounds(&mesh, &region).is_empty());
    mesh.positions[0] = Vec3::ZERO;
    assert!(!index.refit(&mesh));
    assert_eq!(index.triangles_in_bounds(&mesh, &region), vec![0, 256]);
}
