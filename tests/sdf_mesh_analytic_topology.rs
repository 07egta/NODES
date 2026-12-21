//! Independent analytic fixtures for the public CPU SDF extractor.
//! No production SDF, meshing, voxel, or preview implementation is changed.
use nodes::{implicit::mesh_field, model::Mesh};
use std::collections::{BTreeMap, BTreeSet};
use std::f64::consts::PI;
use std::io::Write;
use std::time::Instant;

type Point = [f64; 3];

fn sub(a: Point, b: Point) -> Point {
    std::array::from_fn(|i| a[i] - b[i])
}

fn dot(a: Point, b: Point) -> f64 {
    a.into_iter().zip(b).map(|(x, y)| x * y).sum()
}

fn cross(a: Point, b: Point) -> Point {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn norm(a: Point) -> f64 {
    a[0].hypot(a[1]).hypot(a[2])
}

fn centroid(a: Point, b: Point, c: Point) -> Point {
    std::array::from_fn(|i| (a[i] + b[i] + c[i]) / 3.0)
}

fn topology(mesh: &Mesh, expected_euler: isize) {
    assert!(!mesh.triangles.is_empty());
    assert!(mesh.vertices.iter().flatten().all(|x| x.is_finite()));
    let mut edges = BTreeMap::<(usize, usize), (usize, i32)>::new();
    let mut faces = BTreeSet::new();
    let mut links = vec![Vec::<(usize, usize)>::new(); mesh.vertices.len()];
    for tri in &mesh.triangles {
        let [a, b, c] = tri.map(|i| i as usize);
        assert!(a != b && b != c && c != a);
        assert!([a, b, c].iter().all(|&i| i < mesh.vertices.len()));
        let [pa, pb, pc] = [a, b, c].map(|i| mesh.vertices[i]);
        assert!(norm(cross(sub(pb, pa), sub(pc, pa))) > 0.0);
        let mut canonical = [a, b, c];
        canonical.sort_unstable();
        assert!(faces.insert(canonical), "duplicate face");
        for (i, j) in [(a, b), (b, c), (c, a)] {
            let entry = edges.entry((i.min(j), i.max(j))).or_default();
            entry.0 += 1;
            entry.1 += if i < j { 1 } else { -1 };
        }
        links[a].push((b, c));
        links[b].push((c, a));
        links[c].push((a, b));
    }
    assert!(
        edges
            .values()
            .all(|&(count, winding)| count == 2 && winding == 0),
        "open, non-manifold or inconsistently oriented edge"
    );
    assert_eq!(
        mesh.vertices.len() as isize - edges.len() as isize + mesh.triangles.len() as isize,
        expected_euler
    );

    // A closed two-manifold vertex has exactly one circular link.
    // Edge incidence alone would miss two fans touching at a single vertex.
    for link in &links {
        assert!(!link.is_empty(), "isolated vertex");
        let mut neighbors = BTreeMap::<usize, Vec<usize>>::new();
        for &(a, b) in link {
            neighbors.entry(a).or_default().push(b);
            neighbors.entry(b).or_default().push(a);
        }
        assert!(neighbors.values().all(|n| n.len() == 2 && n[0] != n[1]));
        let mut visited = BTreeSet::new();
        let mut stack = vec![link[0].0];
        while let Some(v) = stack.pop() {
            if visited.insert(v) {
                stack.extend(neighbors[&v].iter().copied());
            }
        }
        assert_eq!(visited.len(), neighbors.len(), "disconnected vertex link");
    }

    let mut visited = BTreeSet::new();
    let mut stack = vec![0];
    while let Some(v) = stack.pop() {
        if visited.insert(v) {
            stack.extend(links[v].iter().flat_map(|&(a, b)| [a, b]));
        }
    }
    assert_eq!(visited.len(), mesh.vertices.len(), "disconnected surface");
}

fn sphere(p: Point) -> f64 {
    // Extract f(p) = 0.22 from a radius-0.95 sphere by passing f - 0.22.
    norm(sub(p, [0.17, -0.11, 0.08])) - 0.95 - 0.22
}

fn sphere_gradient(p: Point) -> Point {
    sub(p, [0.17, -0.11, 0.08])
}

fn torus(p: Point) -> f64 {
    (p[0].hypot(p[1]) - 1.3).hypot(p[2]) - 0.5
}

fn torus_gradient(p: Point) -> Point {
    let scale = 1.0 - 1.3 / p[0].hypot(p[1]);
    [scale * p[0], scale * p[1], p[2]]
}

fn check_resolution(
    name: &str,
    field: fn(Point) -> f64,
    gradient: fn(Point) -> Point,
    exact_volume: f64,
    euler: isize,
) {
    let extent = 2.3;
    let mut previous_error = f64::INFINITY;
    let mut previous_faces = 0;
    for resolution in [16, 32, 64] {
        let start = Instant::now();
        let mesh = mesh_field(extent, resolution, |p| Ok(field(p)), &|| false).unwrap();
        let elapsed_ms = start.elapsed().as_secs_f64() * 1000.0;
        topology(&mesh, euler);

        let mut max_vertex = 0.0_f64;
        let mut sum_squared = 0.0;
        for &p in &mesh.vertices {
            let error = field(p).abs();
            max_vertex = max_vertex.max(error);
            sum_squared += error * error;
        }
        let rms_vertex = (sum_squared / mesh.vertices.len() as f64).sqrt();
        let mut max_centroid = 0.0_f64;
        let mut min_cosine = 1.0_f64;
        let mut volume = 0.0;
        for tri in &mesh.triangles {
            let [a, b, c] = tri.map(|i| mesh.vertices[i as usize]);
            let p = centroid(a, b, c);
            max_centroid = max_centroid.max(field(p).abs());
            let n = cross(sub(b, a), sub(c, a));
            let g = gradient(p);
            let cosine = dot(n, g) / (norm(n) * norm(g));
            assert!(cosine.is_finite() && cosine > 0.0, "{name}: inward normal");
            min_cosine = min_cosine.min(cosine);
            volume += dot(a, cross(b, c)) / 6.0;
        }
        let relative_volume_error = (volume - exact_volume).abs() / exact_volume;
        let error = max_vertex.max(max_centroid);
        // Direct stdout keeps these six informational measurements in CI's
        // all-target test log even when libtest captures println! output.
        writeln!(
            std::io::stdout().lock(),
            "sdf_mesh {name} res={resolution} vertices={} faces={} max_vertex={max_vertex:.9} rms_vertex={rms_vertex:.9} max_centroid={max_centroid:.9} min_normal_cosine={min_cosine:.6} relative_volume_error={relative_volume_error:.6} extraction_ms={elapsed_ms:.3}",
            mesh.vertices.len(),
            mesh.triangles.len(),
        )
        .unwrap();

        let pitch = 2.0 * extent / resolution as f64;
        // Conservative per-fixture regression bounds, not Hausdorff bounds.
        assert!(error <= 2.0 * pitch * pitch, "{name}: error {error}");
        assert!(error < 0.4 * previous_error, "{name}: convergence");
        assert!(mesh.triangles.len() > previous_faces);
        assert!(relative_volume_error < 0.09 && volume > 0.0);
        assert!(min_cosine > 0.7);
        previous_error = error;
        previous_faces = mesh.triangles.len();
    }
}

#[test]
fn shifted_sphere_iso_offset_accuracy_and_outward_normals() {
    check_resolution(
        "shifted_sphere",
        sphere,
        sphere_gradient,
        4.0 * PI * 1.17_f64.powi(3) / 3.0,
        2,
    );
}

#[test]
fn torus_preserves_the_handle_and_inner_outward_normals() {
    check_resolution(
        "torus",
        torus,
        torus_gradient,
        2.0 * PI * PI * 1.3 * 0.5_f64.powi(2),
        0,
    );
}

#[test]
fn clipped_plane_has_closed_caps_and_outward_planar_normals() {
    let extent = 2.3;
    let resolution = 32;
    let level = 0.23;
    let pitch = 2.0 * extent / resolution as f64;
    let mesh = mesh_field(extent, resolution, |p| Ok(p[0] - level), &|| false).unwrap();
    topology(&mesh, 2);
    let mut count = [0; 6];
    for &p in &mesh.vertices {
        assert!(p.iter().all(|v| v.abs() <= extent + 1e-9));
        assert!(p[0] <= level + 1e-9);
    }
    for tri in &mesh.triangles {
        let [a, b, c] = tri.map(|i| mesh.vertices[i as usize]);
        let p = centroid(a, b, c);
        let normal = cross(sub(b, a), sub(c, a));
        for axis in 0..3 {
            for (side, sign) in [-1.0_f64, 1.0].into_iter().enumerate() {
                let face = if axis == 0 && side == 1 {
                    level
                } else {
                    sign * extent
                };
                // Test only away from clipping edges, where the exact
                // planar normal is unambiguous.
                let interior = (0..3).filter(|&i| i != axis).all(|i| {
                    p[i] > -extent + 2.0 * pitch
                        && p[i]
                            < if i == 0 {
                                level - 2.0 * pitch
                            } else {
                                extent - 2.0 * pitch
                            }
                });
                if (p[axis] - face).abs() < 1e-8 && interior {
                    assert!(sign * normal[axis] / norm(normal) > 0.999_999);
                    count[2 * axis + side] += 1;
                }
            }
        }
    }
    assert!(count.into_iter().all(|n| n > 0), "missing planar cap");
}

#[test]
fn subgrid_sphere_documents_sampling_limit() {
    // Grid points lie at half steps; at 16 cells no point is inside this
    // sphere. At 64 cells negative samples exist and a closed mesh emerges.
    let field = |p| Ok(norm(p) - 0.05);
    assert!(mesh_field(1.0, 16, field, &|| false).is_err());
    let mesh = mesh_field(1.0, 64, field, &|| false).unwrap();
    topology(&mesh, 2);
}
