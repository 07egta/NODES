use nodes::kernel_bridge::{boundary_edges, display_mesh, tol, weld};
use solidcraft_geom::Vec3;
use solidcraft_geom::brep::{Brep, Curve, Edge, EdgeUse, Face, Frame, Shell, Surface, VERSION};
use solidcraft_kernel::from_portable_brep;
use std::collections::{BTreeMap, BTreeSet};
use std::f64::consts::{FRAC_PI_3, TAU};

const R: f64 = 10.0;

fn frame(z: f64) -> Frame {
    Frame {
        origin: [0., 0., z],
        x_axis: [1., 0., 0.],
        y_axis: [0., 1., 0.],
    }
}

fn point(theta: f64, z: f64) -> [f64; 3] {
    [R * theta.cos(), R * theta.sin(), z]
}

fn trim(
    shell: &mut Shell,
    [u0, u1]: [f64; 2],
    [z0, z1]: [f64; 2],
    hole: bool,
    start: usize,
) -> Vec<EdgeUse> {
    let v = shell.vertices.len() as u32;
    let e = shell.edges.len() as u32;
    let p = [point(u0, z0), point(u1, z0), point(u1, z1), point(u0, z1)];
    shell.vertices.extend(p);
    shell.edges.extend([
        Edge {
            vertices: [v, v + 1],
            curve: Curve::CircleArc {
                frame: frame(z0),
                radius: R,
                angle: [u0, u1],
            },
        },
        Edge {
            vertices: [v + 1, v + 2],
            curve: Curve::Line {
                start: p[1],
                end: p[2],
            },
        },
        Edge {
            vertices: [v + 3, v + 2],
            curve: Curve::CircleArc {
                frame: frame(z1),
                radius: R,
                angle: [u0, u1],
            },
        },
        Edge {
            vertices: [v + 3, v],
            curve: Curve::Line {
                start: p[3],
                end: p[0],
            },
        },
    ]);
    let mut uses: Vec<_> = (0..4)
        .map(|i| EdgeUse {
            edge: e + i,
            forward: i != 2,
        })
        .collect();
    if hole {
        uses.reverse();
        for edge_use in &mut uses {
            edge_use.forward = !edge_use.forward;
        }
    }
    uses.rotate_left(start % 4);
    uses
}

fn wall(start: usize, swap_holes: bool) -> Brep {
    let mut shell = Shell {
        vertices: Vec::new(),
        edges: Vec::new(),
        faces: Vec::new(),
    };
    let outer = trim(&mut shell, [-FRAC_PI_3, FRAC_PI_3], [0., 10.], false, start);
    let seam = trim(&mut shell, [-0.2, 0.2], [3., 7.], true, start + 1);
    let side = trim(&mut shell, [0.55, 0.75], [1., 2.], true, start + 2);
    let loops = if swap_holes {
        vec![outer, side, seam]
    } else {
        vec![outer, seam, side]
    };
    shell.faces.push(Face {
        loops,
        surface: Surface::Cylinder {
            frame: frame(0.),
            radius: R,
            angle: [0., TAU],
            height: [0., 10.],
        },
        forward: true,
    });
    Brep {
        version: VERSION,
        shells: vec![shell],
    }
}

fn boundary_components(edges: Vec<(u32, u32)>) -> usize {
    let mut next = BTreeMap::new();
    let mut predecessors = BTreeSet::new();
    for (a, b) in edges {
        assert!(
            next.insert(a, b).is_none(),
            "boundary has multiple outgoing edges"
        );
        assert!(
            predecessors.insert(b),
            "boundary has multiple incoming edges"
        );
    }
    assert_eq!(next.keys().copied().collect::<BTreeSet<_>>(), predecessors);
    let mut components = 0;
    while let Some((&start, _)) = next.first_key_value() {
        let mut at = start;
        loop {
            at = next
                .remove(&at)
                .expect("boundary must close on its starting vertex");
            if at == start {
                break;
            }
        }
        components += 1;
    }
    components
}

#[test]
fn native_preview_preserves_two_trim_windows_across_the_periodic_seam() {
    for (start, swap) in [(0, false), (1, true), (3, false)] {
        let body = from_portable_brep(wall(start, swap)).unwrap();
        let preview = display_mesh(&body, &|| false).unwrap();
        let mesh = solidcraft_geom::Mesh {
            positions: preview
                .vertices
                .iter()
                .map(|&[x, y, z]| Vec3::new(x, y, z))
                .collect(),
            triangles: preview.triangles.clone(),
            ..Default::default()
        };
        for (angle, z, hit) in [
            (0.0_f64, 5., false),
            (0.64, 1.5, false),
            (0.31, 5., true),
            (0., 8., true),
            (1.2, 5., false),
        ] {
            let ray = Vec3::new(angle.cos(), angle.sin(), 0.);
            let got = mesh.raycast(Vec3::new(0., 0., z), ray);
            assert_eq!(
                got.is_some(),
                hit,
                "app preview must not fill a trim window (start={start}, ray={angle}/{z})"
            );
            if let Some((at, _)) = got {
                assert!((at - R).abs() < 0.08, "loop start={start}, hit={at}");
            }
        }
        assert!(
            (mesh.measure().area - (200.0 * std::f64::consts::PI / 3.0 - 18.0)).abs() < 0.08,
            "preview area must exclude both windows"
        );
        assert!(!preview.triangles.is_empty());
        assert_eq!(
            boundary_components(boundary_edges(&preview)),
            3,
            "loop start={start}"
        );
        for triangle in &preview.triangles {
            let [a, b, c] = triangle.map(|index| {
                let [x, y, z] = preview.vertices[index as usize];
                Vec3::new(x, y, z)
            });
            let outward = Vec3::new(a.x + b.x + c.x, a.y + b.y + c.y, 0.);
            assert!((b - a).cross(c - a).dot(outward) > 0., "inverted triangle");
        }
    }
}

fn assert_reference_preview(body: &solidcraft_kernel::Body) -> nodes::model::Mesh {
    let reference = body.tessellate(tol::body_chord(body)).unwrap();
    let points: Vec<[f64; 3]> = reference
        .positions
        .iter()
        .map(|p| [p.x, p.y, p.z])
        .collect();
    let (vertices, indices) = weld(&points, tol::weld(body.size()));
    let faces: Vec<_> = reference
        .triangles
        .iter()
        .map(|t| t.map(|v| indices[v as usize]))
        .filter(|[a, b, c]| a != b && a != c && b != c)
        .collect();
    let preview = display_mesh(body, &|| false).unwrap();
    assert_eq!(preview.vertices, vertices);
    assert_eq!(preview.triangles, faces);
    preview
}

#[test]
fn preview_keeps_reference_triangles_for_ordinary_closed_cylinders() {
    let body = solidcraft_kernel::cylinder(Vec3::ZERO, Vec3::Z, R, 10.).unwrap();
    let _ = assert_reference_preview(&body);
}

#[test]
fn preview_keeps_reference_route_for_one_window_on_a_single_periodic_sheet() {
    let mut source = wall(0, false);
    // Keep the outer contour and the seam-crossing window only, no dangling topology.
    let shell = &mut source.shells[0];
    shell.faces[0].loops.truncate(2);
    shell.vertices.truncate(8);
    shell.edges.truncate(8);
    let body = from_portable_brep(source).unwrap();
    let before = assert_reference_preview(&body);
    assert_eq!(boundary_components(boundary_edges(&before)), 2);
    let mesh = solidcraft_geom::Mesh {
        positions: before
            .vertices
            .iter()
            .map(|&[x, y, z]| Vec3::new(x, y, z))
            .collect(),
        triangles: before.triangles,
        ..Default::default()
    };
    let wanted = 200.0 * std::f64::consts::PI / 3.0 - 16.0;
    assert!((mesh.measure().area - wanted).abs() < 0.12);
    assert!(mesh.raycast(Vec3::new(0., 0., 5.), Vec3::X).is_none());
    assert!(mesh.raycast(Vec3::new(0., 0., 8.), Vec3::X).is_some());
}

#[test]
fn real_obj_export_keeps_both_windows_of_native_cylindrical_brep() {
    use nodes::kernel_bridge::BrepValue;
    use nodes::model::{Tree, Value};
    use std::sync::Arc;

    let body = from_portable_brep(wall(0, false)).unwrap();
    let value = BrepValue::new(body, &|| false).unwrap();
    let tree = Tree::single(Value::Brep(Arc::new(value)));
    let serial = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!(
        "nodes-cylinder-obj-{}-{serial}",
        std::process::id()
    ));
    std::fs::create_dir(&dir).unwrap();
    let file = dir.join("曲面の窓.obj");
    let report = nodes::persistence::export_obj(&file, &[tree]).unwrap();
    let actual = std::fs::read(&file).unwrap();
    let reopened = nodes::import::parse_obj(&actual, &|| false).unwrap();
    std::fs::remove_dir_all(dir).unwrap();

    assert_eq!(report.mesh_count, 1);
    assert_eq!(report.skipped_values, 0);
    assert_eq!(report.degenerate_triangles, 0);
    assert!(
        !report.is_closed(),
        "the trimmed surface is deliberately an open sheet"
    );
    assert_eq!(report.triangles, reopened.triangles.len());
    assert_eq!(boundary_components(boundary_edges(&reopened)), 3);
    let geometry = solidcraft_geom::Mesh {
        positions: reopened
            .vertices
            .iter()
            .map(|&[x, y, z]| Vec3::new(x, y, z))
            .collect(),
        triangles: reopened.triangles,
        ..Default::default()
    };
    for (angle, z, expected) in [
        (0.0_f64, 5., false),
        (0.64, 1.5, false),
        (0.31, 5., true),
        (0., 8., true),
    ] {
        let direction = Vec3::new(angle.cos(), angle.sin(), 0.);
        let intersection = geometry.raycast(Vec3::new(0., 0., z), direction);
        assert_eq!(intersection.is_some(), expected, "OBJ ray {angle}/{z}");
        if let Some((r, _)) = intersection {
            assert!((r - R).abs() < 0.08);
        }
    }
    assert!((geometry.measure().area - (200. * std::f64::consts::PI / 3. - 18.)).abs() < 0.08);
}

#[test]
fn rotated_and_translated_cylindrical_preview_keeps_both_windows() {
    use solidcraft_kernel::transform_matrix;

    let body = from_portable_brep(wall(0, false)).unwrap();
    // Exact cyclic axes (determinant +1), then translation. Column-major.
    // World point is (256 + local z, -128 + local x, 32 + local y).
    let placed = transform_matrix(
        &body,
        [
            [0., 1., 0., 0.],
            [0., 0., 1., 0.],
            [1., 0., 0., 0.],
            [256., -128., 32., 1.],
        ],
    )
    .unwrap();
    assert_eq!(placed.face_count(), 1);
    let preview = display_mesh(&placed, &|| false).unwrap();
    assert_eq!(boundary_components(boundary_edges(&preview)), 3);
    let mesh = solidcraft_geom::Mesh {
        positions: preview
            .vertices
            .iter()
            .map(|&[x, y, z]| Vec3::new(x, y, z))
            .collect(),
        triangles: preview.triangles,
        ..Default::default()
    };
    assert!((mesh.measure().area - (200. * std::f64::consts::PI / 3. - 18.)).abs() < 0.08);
    for (angle, z, hit) in [
        (0.0_f64, 5., false),
        (0.64, 1.5, false),
        (0.31, 5., true),
        (0., 8., true),
        (1.2, 5., false),
    ] {
        let direction = Vec3::new(0., angle.cos(), angle.sin());
        let at = mesh.raycast(Vec3::new(256. + z, -128., 32.), direction);
        assert_eq!(at.is_some(), hit, "transformed ray {angle}/{z}");
        if let Some((at, _)) = at {
            assert!((at - R).abs() < 0.08);
        }
    }
    for t in mesh.triangles {
        let [a, b, c] = t.map(|i| mesh.positions[i as usize]);
        let normal = (b - a).cross(c - a);
        let mid = (a + b + c) / 3.;
        assert!(
            normal.dot(Vec3::new(0., mid.y + 128., mid.z - 32.)) > 0.0,
            "transformed triangles must face out"
        );
    }
}

#[test]
fn binary_stl_rounds_rigid_cylinder_without_closing_its_windows() {
    use nodes::kernel_bridge::BrepValue;
    use nodes::model::{Tree, Value};
    use std::sync::Arc;

    let body = from_portable_brep(wall(0, false)).unwrap();
    let placed = solidcraft_kernel::transform_matrix(
        &body,
        [
            [0., 1., 0., 0.],
            [0., 0., 1., 0.],
            [1., 0., 0., 0.],
            [256., -128., 32., 1.],
        ],
    )
    .unwrap();
    let value = BrepValue::new(placed, &|| false).unwrap();
    let original = value.preview().clone();
    let tree = Tree::single(Value::Brep(Arc::new(value)));
    let serial = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!(
        "nodes-rigid-cylinder-stl-{}-{serial}",
        std::process::id()
    ));
    std::fs::create_dir(&dir).unwrap();
    let file = dir.join("回転した円筒面.stl");
    let report = nodes::persistence::export_stl(&file, &[tree]).unwrap();
    let actual = std::fs::read(&file).unwrap();
    let reopened = nodes::import::parse_stl(&actual, &|| false).unwrap();
    std::fs::remove_dir_all(dir).unwrap();

    assert_eq!(report.skipped_values, 0);
    assert_eq!(report.degenerate_triangles, 0);
    assert!(!report.is_closed(), "the STL still encodes an open sheet");
    assert!(actual.starts_with(b"NODES binary STL"));
    assert_eq!(actual.len(), 84 + original.triangles.len() * 50);
    assert_eq!(
        u32::from_le_bytes(actual[80..84].try_into().unwrap()) as usize,
        original.triangles.len()
    );
    let vector_at = |facet: &[u8], offset: usize| -> [f32; 3] {
        std::array::from_fn(|axis| {
            let i = offset + 4 * axis;
            f32::from_le_bytes(facet[i..i + 4].try_into().unwrap())
        })
    };
    let as_vec = |[x, y, z]: [f32; 3]| Vec3::new(f64::from(x), f64::from(y), f64::from(z));
    let mut worst_component = 0.0_f64;
    for (bytes, t) in actual[84..]
        .as_chunks::<50>()
        .0
        .iter()
        .zip(&original.triangles)
    {
        let normal = as_vec(vector_at(bytes, 0));
        let stored = [
            vector_at(bytes, 12),
            vector_at(bytes, 24),
            vector_at(bytes, 36),
        ];
        let expected = t.map(|index| original.vertices[index as usize]);
        for (xyz, source) in stored.into_iter().zip(expected) {
            for (out, model) in xyz.into_iter().zip(source) {
                assert_eq!(out.to_bits(), (model as f32).to_bits());
                worst_component = worst_component.max((f64::from(out) - model).abs());
            }
        }
        let [a, b, c] = stored.map(as_vec);
        let cross = (b - a)
            .cross(c - a)
            .normalized()
            .expect("stored finite nonzero facet");
        assert!((normal.len() - 1.0).abs() < 1e-6 && normal.dot(cross) > 1.0 - 1e-6);
        let mid = (a + b + c) / 3.0;
        assert!(normal.dot(Vec3::new(0., mid.y + 128., mid.z - 32.)) > 0.0);
    }
    assert!(worst_component <= 2.0_f64.powi(-16));
    eprintln!("rigid cylinder max encoded coordinate error (mm): {worst_component:.9}");

    assert_eq!(report.triangles, reopened.triangles.len());
    assert!(report.open_edges > 0);
    assert_eq!(boundary_components(boundary_edges(&reopened)), 3);
    let mesh = solidcraft_geom::Mesh {
        positions: reopened
            .vertices
            .iter()
            .map(|&[x, y, z]| Vec3::new(x, y, z))
            .collect(),
        triangles: reopened.triangles,
        ..Default::default()
    };
    for (angle, z, hit) in [
        (0.0_f64, 5., false),
        (0.64, 1.5, false),
        (0.31, 5., true),
        (0., 8., true),
    ] {
        let dir = Vec3::new(0., angle.cos(), angle.sin());
        let actual = mesh.raycast(Vec3::new(256. + z, -128., 32.), dir);
        assert_eq!(actual.is_some(), hit, "transformed STL ray {angle}/{z}");
        if let Some((r, _)) = actual {
            assert!((r - R).abs() < 0.08);
        }
    }
    assert!((mesh.measure().area - (200. * std::f64::consts::PI / 3. - 18.)).abs() < 0.08);
}

#[test]
fn adjacent_cylinder_faces_keep_trim_windows_and_join_the_shared_arc() {
    let a = FRAC_PI_3;
    let mut portable = wall(0, false);
    let shell = &mut portable.shells[0];
    assert_eq!(shell.edges[2].vertices, [3, 2]);
    let [lo, hi] = [point(-a, 13.), point(a, 13.)];
    let top_lo = shell.vertices.len() as u32;
    let top_hi = top_lo + 1;
    shell.vertices.extend([lo, hi]);
    let e = shell.edges.len() as u32;
    shell.edges.extend([
        Edge {
            vertices: [2, top_hi],
            curve: Curve::Line {
                start: point(a, 10.),
                end: hi,
            },
        },
        Edge {
            vertices: [top_lo, top_hi],
            curve: Curve::CircleArc {
                frame: frame(13.),
                radius: R,
                angle: [-a, a],
            },
        },
        Edge {
            vertices: [top_lo, 3],
            curve: Curve::Line {
                start: lo,
                end: point(-a, 10.),
            },
        },
    ]);
    shell.faces.push(Face {
        loops: vec![vec![
            EdgeUse {
                edge: 2,
                forward: true,
            },
            EdgeUse {
                edge: e,
                forward: true,
            },
            EdgeUse {
                edge: e + 1,
                forward: false,
            },
            EdgeUse {
                edge: e + 2,
                forward: true,
            },
        ]],
        surface: Surface::Cylinder {
            frame: frame(0.),
            radius: R,
            angle: [0., TAU],
            height: [0., 13.],
        },
        forward: true,
    });
    let mut alternate = portable.clone();
    alternate.shells[0].faces.reverse();
    for (order, input) in [portable.clone(), alternate, portable]
        .into_iter()
        .enumerate()
    {
        let body = from_portable_brep(input).unwrap();
        let placed = order == 2;
        let body = if placed {
            solidcraft_kernel::transform_matrix(
                &body,
                [
                    [0., 1., 0., 0.],
                    [0., 0., 1., 0.],
                    [1., 0., 0., 0.],
                    [256., -128., 32., 1.],
                ],
            )
            .unwrap()
        } else {
            body
        };
        assert_eq!(body.face_count(), 2);
        let preview = display_mesh(&body, &|| false).unwrap();
        let positions: Vec<Vec3> = preview
            .vertices
            .iter()
            .map(|&[x, y, z]| {
                if placed {
                    // Restore local coordinates without changing triangle or edge indices.
                    Vec3::new(y + 128., z - 32., x - 256.)
                } else {
                    Vec3::new(x, y, z)
                }
            })
            .collect();
        let mesh = solidcraft_geom::Mesh {
            positions,
            triangles: preview.triangles.clone(),
            ..Default::default()
        };
        let rays = [(0.0_f64, 5.), (0.64, 1.5), (0., 9.5), (0., 11.5)];
        let hits = rays.map(|(angle, z)| {
            mesh.raycast(
                Vec3::new(0., 0., z),
                Vec3::new(angle.cos(), angle.sin(), 0.),
            )
            .is_some()
        });
        let mut shared = BTreeMap::<(u32, u32), (usize, usize)>::new();
        for triangle in &mesh.triangles {
            for (i, j) in [(0, 1), (1, 2), (2, 0)] {
                let (a, b) = (triangle[i], triangle[j]);
                if [a, b]
                    .iter()
                    .all(|&v| (mesh.positions[v as usize].z - 10.).abs() < 1e-7)
                {
                    let counts = shared.entry((a.min(b), a.max(b))).or_default();
                    if a < b {
                        counts.0 += 1;
                    } else {
                        counts.1 += 1;
                    }
                }
            }
        }
        let bad: Vec<_> = shared.iter().filter(|(_, uses)| **uses != (1, 1)).collect();
        eprintln!(
            "adjacent cylinder preview hits={hits:?} order={order} shared_segments={} bad_join={bad:?}",
            shared.len()
        );
        assert_eq!(
            hits,
            [false, false, true, true],
            "two holes and material on both sides of the shared arc"
        );
        assert!(
            !shared.is_empty() && bad.is_empty(),
            "shared arc must be two-sided along every segment"
        );
        assert_eq!(boundary_components(boundary_edges(&preview)), 3);
    }
}

#[test]
fn detached_cylindrical_sheets_keep_reference_route_and_do_not_bridge_gap() {
    let mut base = wall(0, false);
    let mut upper = Shell {
        vertices: vec![],
        edges: vec![],
        faces: vec![],
    };
    let boundary = trim(&mut upper, [-FRAC_PI_3, FRAC_PI_3], [12., 15.], false, 0);
    upper.faces.push(Face {
        loops: vec![boundary],
        surface: Surface::Cylinder {
            frame: frame(0.),
            radius: R,
            angle: [0., TAU],
            height: [0., 15.],
        },
        forward: true,
    });
    base.shells.push(upper);
    let native = from_portable_brep(base).unwrap();
    assert_eq!((native.shell_count(), native.face_count()), (2, 2));

    let preview = assert_reference_preview(&native);
    let mesh = solidcraft_geom::Mesh {
        positions: preview
            .vertices
            .iter()
            .map(|&[x, y, z]| Vec3::new(x, y, z))
            .collect(),
        triangles: preview.triangles,
        ..Default::default()
    };
    for (height, expected) in [(8., true), (11., false), (13., true)] {
        let hit = mesh.raycast(Vec3::new(0., 0., height), Vec3::new(1., 0., 0.));
        assert_eq!(hit.is_some(), expected, "detached sheets: z={height}");
        if let Some((radius, _)) = hit {
            assert!((radius - R).abs() < 0.08);
        }
    }
}
