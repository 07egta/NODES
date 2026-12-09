use serde::Serialize;
use solidcraft_geom::{Aabb3, Mesh, Vec3};

use crate::Result;
use crate::body::Body;
use crate::topo::{TopoCounts, merged_topology};

mod exact_volume;

/// Measured properties of a body.
#[derive(Clone, Debug, Serialize)]
pub struct BodyMeasure {
    pub volume: f64,
    pub area: f64,
    pub centroid: Vec3,
    pub bbox: Aabb3,
    /// Raw kernel topology counts (closed curves and surfaces may be split in pieces).
    pub faces: usize,
    pub edges: usize,
    pub vertices: usize,
    pub shells: usize,
    /// Counts after merging split pieces of the same analytic surface/curve (comparable with
    /// systems that use periodic faces and edges).
    pub merged: TopoCounts,
}

type FaceSums = (f64, f64, Vec3, Vec3);

/// Per-face sums: area, 6 × signed volume and 24 × first moments (divergence theorem), taken
/// about `o` (the moments relative to it), and the sum of the area vectors (zero over a closed
/// surface). Over a closed surface the volume does not depend on `o`; over one that leaves a
/// gap, the gap is closed by a cone to `o`, so `o` near the body keeps that cone small.
fn face_sums(m: &Mesh, nf: usize, o: Vec3, local_origins: &[Vec3]) -> Vec<FaceSums> {
    let mut out = vec![(0.0, 0.0, Vec3::ZERO, Vec3::ZERO); nf];
    for (t, f) in m.triangles.iter().zip(&m.tri_face) {
        let (Some([a, b, c]), Some(slot)) = (m.tri(t), out.get_mut(*f as usize)) else { continue };
        let n = (b - a).cross(c - a) * 0.5;
        let o = local_origins.get(*f as usize).copied().unwrap_or(o);
        let (a, b, c) = (a - o, b - o, c - o);
        let d = a.dot(b.cross(c));
        slot.0 += n.len();
        slot.1 += d;
        slot.2 += (a + b + c) * d;
        slot.3 += n;
    }
    out
}

/// The fine tessellation can omit faces even for a topologically closed shell.
/// Reuse its existing per-face areas and normals instead of making another mesh pass.
fn closed_shell_meshes_usable<'a>(face_counts: &[usize], mut diagnostics: impl ExactSizeIterator<Item = &'a FaceSums>) -> bool {
    for &count in face_counts {
        if count > diagnostics.len() {
            return false;
        }
        let (mut area, mut gap) = (0.0, Vec3::ZERO);
        for f in diagnostics.by_ref().take(count) {
            if !(f.0 > 0.0 && f.0.is_finite() && f.3.is_finite()) {
                return false;
            }
            area += f.0;
            gap += f.3;
        }
        if !(area.is_finite() && area > 0.0 && gap.len() <= 0.01 * area) {
            return false;
        }
    }
    diagnostics.len() == 0
}

/// Trust the finest tessellation that agrees with the next coarser one.
fn pick_face<'a>(fine: &'a FaceSums, medium: &'a FaceSums, coarse: &'a FaceSums) -> &'a FaceSums {
    let close = |x: f64, y: f64| (x - y).abs() <= 0.01 * x.abs().max(y.abs()) + 1e-9;
    if close(fine.0, medium.0) {
        fine
    } else if close(medium.0, coarse.0) {
        medium
    } else {
        fine
    }
}

/// The chosen faces can use different tessellations, so a closed fine mesh alone does not
/// guarantee that their normals balance. Reject a substantial gap in the selected faces,
/// then repeat only their quadrature about the legacy shared origin (no re-tessellation).
fn checked_quadratures(meshes: [&Mesh; 3], nf: usize, origin: Vec3, counts: &[usize], local_origins: &mut Vec<Vec3>) -> [Vec<FaceSums>; 3] {
    let [fine, medium, coarse] = meshes.map(|mesh| face_sums(mesh, nf, origin, local_origins));
    if local_origins.is_empty() || closed_shell_meshes_usable(counts, fine.iter().zip(&medium).zip(&coarse).map(|((f, m), c)| pick_face(f, m, c))) {
        return [fine, medium, coarse];
    }
    drop((fine, medium, coarse));
    local_origins.clear();
    meshes.map(|mesh| face_sums(mesh, nf, origin, local_origins))
}

/// Use a common local origin for all faces of each closed shell. The tessellator's
/// face IDs follow the flattened solid shell/face order.
fn shell_face_origins(mesh: &Mesh, face_counts: &[usize], nf: usize) -> Option<Vec<Vec3>> {
    let groups: Vec<usize> = face_counts.iter().enumerate().flat_map(|(shell, &count)| std::iter::repeat_n(shell, count)).collect();
    if groups.len() != nf {
        return None;
    }
    let mut boxes = vec![Aabb3::EMPTY; face_counts.len()];
    for (tri, &face) in mesh.triangles.iter().zip(&mesh.tri_face) {
        let shell = *groups.get(face as usize)?;
        for point in mesh.tri(tri)? {
            boxes[shell].add(point);
        }
    }
    if boxes.iter().any(Aabb3::is_empty) {
        return None;
    }
    Some(groups.into_iter().map(|shell| boxes[shell].center()).collect())
}

/// Neumaier summation preserves the remainder when adding signed shell moments
/// of very different magnitudes or opposite orientations.
fn add_compensated(sum: &mut f64, error: &mut f64, value: f64) {
    let next = *sum + value;
    *error += if sum.abs() >= value.abs() { (*sum - next) + value } else { (value - next) + *sum };
    *sum = next;
}

/// Smallest radius of curvature along the mesh's edge polylines (straight edges ignored).
fn min_edge_radius(m: &Mesh) -> Option<f64> {
    let mut best: Option<f64> = None;
    for e in &m.edges {
        for w in e.windows(3) {
            let (Some(&a), Some(&b), Some(&c)) = (w.first(), w.get(1), w.get(2)) else { continue };
            let (ab, bc, ca) = (b - a, c - b, a - c);
            let cross = ab.cross(bc).len();
            if !(cross > 1e-12 * ab.len() * bc.len()) {
                continue;
            }
            let r = ab.len() * bc.len() * ca.len() / (2.0 * cross);
            if r.is_finite() && r > 0.0 && best.is_none_or(|x| r < x) {
                best = Some(r);
            }
        }
    }
    best
}

/// Volume, area, centre and box of a body, as [`measure`] works them out, without the topology
/// counts (and the tessellation they take).
#[derive(Clone, Copy, Debug, Serialize)]
pub struct MassMeasure {
    pub volume: f64,
    pub area: f64,
    pub centroid: Vec3,
    pub bbox: Aabb3,
}

/// Measure a body from a fine tessellation (chord tolerance 5e-5 of the body size, finer for
/// small radii down to 5e-6). Faces whose fine tessellation disagrees with a coarse one (a
/// meshing failure) use the coarse result. When the carried rational boundary
/// certifies a closed axial prism, its enclosed volume supersedes the mesh estimate.
/// Area, centre, bounds and topology still come from the existing measurement.
pub fn measure(b: &Body) -> Result<BodyMeasure> {
    if let Some((pos, tris)) = b.triangle_mesh() {
        // Exact for a mesh body; topology counts are facets, sides and vertices.
        let m = b.tessellate(1.0)?;
        let mm = m.measure();
        let edges = b.mesh.as_ref().map(|m| m.edge_count()).unwrap_or(0);
        let merged =
            TopoCounts { faces: tris.len(), edges, vertices: pos.len(), face_types: [("mesh".to_string(), tris.len())].into_iter().collect() };
        return Ok(BodyMeasure {
            volume: mm.volume,
            area: mm.area,
            centroid: mm.centroid,
            bbox: m.bounds(),
            faces: tris.len(),
            edges,
            vertices: pos.len(),
            shells: 1,
            merged,
        });
    }
    let (m, topo) = mass(b, true)?;
    let topo = match topo {
        Some(t) => t,
        None => b.tessellate((b.size() * 1e-3).max(1e-3))?,
    };
    Ok(BodyMeasure {
        volume: m.volume,
        area: m.area,
        centroid: m.centroid,
        bbox: m.bbox,
        faces: b.face_count(),
        edges: b.edge_count(),
        vertices: b.vertex_count(),
        shells: b.shell_count(),
        merged: merged_topology(b, &topo)?,
    })
}

/// [`measure`]'s volume, area, centre and box alone: the same numbers, a tessellation fewer
/// (for callers that need no topology counts, such as an interference check).
pub fn measure_mass(b: &Body) -> Result<MassMeasure> {
    if b.triangle_mesh().is_some() {
        let m = measure(b)?;
        return Ok(MassMeasure { volume: m.volume, area: m.area, centroid: m.centroid, bbox: m.bbox });
    }
    Ok(mass(b, false)?.0)
}

/// The mass properties of a B-rep body from three tessellations: a coarse one (which sets how
/// fine the others go), then a fine and a medium one at once on desktop (one after the other
/// in the browser). With `topology`, also the coarse unrefined mesh the topology counts take,
/// made alongside them.
fn mass(b: &Body, topology: bool) -> Result<(MassMeasure, Option<Mesh>)> {
    let (mut measured, mesh) = uncertified_mass(b, topology)?;
    // Replace the signed volume only after the existing mass path succeeds.
    // Area, centroid and topology continue to use the same tessellation.
    if measured.volume.is_finite()
        && measured.volume > 0.
        && let Some(volume) = exact_volume::certified_volume(b)
    {
        measured.volume = volume;
    }
    Ok((measured, mesh))
}

/// Signed enclosed volume without estimating area or centroid when a native
/// proof already encloses the integral. Shapes outside the proof use the
/// legacy measurement; triangle meshes keep the same signed result.
pub fn measure_volume(b: &Body) -> Result<f64> {
    if b.triangle_mesh().is_some() {
        return Ok(measure_mass(b)?.volume);
    }
    if let Some(volume) = exact_volume::certified_volume(b) {
        return Ok(volume);
    }
    Ok(uncertified_mass(b, false)?.0.volume)
}

fn uncertified_mass(b: &Body, topology: bool) -> Result<(MassMeasure, Option<Mesh>)> {
    let size = b.size();
    if let Some(local) = separated_mass_scale(b, size)
        && let Ok(measured) = mass_at_size(b, topology, local, true)
    {
        return Ok(measured);
    }
    mass_at_size(b, topology, size, false)
}

/// For a compact shell, the gap to another shell is not a feature size.
/// Measure at the largest local shell span, not at the span of the assembly.
/// Keep the optimization bounded and opt out for open and degenerate shells.
fn separated_mass_scale(b: &Body, size: f64) -> Option<f64> {
    use truck_topology::shell::ShellCondition;
    let shells = b.solid.boundaries();
    if !(2..=16).contains(&shells.len()) || b.solid.face_iter().take(257).count() > 256 {
        return None;
    }
    let mut largest: f64 = 0.0;
    for shell in shells {
        if shell.shell_condition() != ShellCondition::Closed {
            return None;
        }
        let mut bounds = Aabb3::EMPTY;
        for vertex in shell.vertex_iter() {
            let p = vertex.point();
            let point = Vec3::new(p.x, p.y, p.z);
            if !point.is_finite() {
                return None;
            }
            bounds.add(point);
        }
        let span = bounds.diagonal();
        if bounds.is_empty() || !span.is_finite() || span <= 0.0 {
            return None;
        }
        largest = largest.max(span);
    }
    (size.is_finite() && size / largest >= 8.0).then_some(largest)
}

fn mass_at_size(b: &Body, topology: bool, size: f64, require_closed: bool) -> Result<(MassMeasure, Option<Mesh>)> {
    let coarse_tol = (size * 1e-3).max(1e-3);
    let coarse = b.tessellate_mass_at(coarse_tol, size)?;
    // Chord error relative to a radius sets the volume error: keep it near 3e-4 of the
    // smallest radius (thin tubes, small fillets).
    let tight = min_edge_radius(&coarse).map(|r| r * 3e-4).unwrap_or(f64::INFINITY);
    let fine_tol = (size * 5e-5).min(tight).max(size * 5e-6).max(1e-4);
    let mut jobs = vec![(fine_tol, true), ((fine_tol * 5.0).max(2e-4), true)];
    if topology {
        // Topology uses the original mesh; only mass changes its tolerance.
        jobs.push(((b.size() * 1e-3).max(1e-3), false));
    }
    // Independent tessellations of one body: each on its own thread, the calling thread's
    // profile counting their wall time once as tessellation. Not from inside a worker pool: a
    // pool thread blocked on threads of its own could leave their meshing (which runs on the
    // shared pool) without a worker.
    #[cfg(not(target_arch = "wasm32"))]
    let threads = if rayon::current_thread_index().is_none() { jobs.len() } else { 1 };
    #[cfg(target_arch = "wasm32")]
    let threads = 1;
    let made = crate::profile::timed(crate::profile::Kind::Tessellate, || {
        crate::par::map_on_threads(&jobs, threads, |&(tol, refine)| if refine { b.tessellate_mass_at(tol, size) } else { b.tessellate(tol) })
    });
    let mut made = made.into_iter().map(|m| m.unwrap_or_else(|| Err(crate::KernelError::Internal("tessellation failed".into()))));
    let missing = || crate::KernelError::Internal("tessellation missing".into());
    let fine = made.next().ok_or_else(missing)??;
    let medium = made.next().ok_or_else(missing)??;
    let topo = match made.next() {
        Some(m) => Some(m?),
        None => None,
    };
    let nf = b.face_count();
    // About the box's centre when the meshes leave only a crack: see `face_sums`. A body that is
    // open on purpose (a surface, or a cup whose lid is still a separate sheet) has no volume of
    // its own; it keeps the origin, so such bodies still compare with each other when the centre
    // of their boxes moves (a crowned lid rises, the open cup under it doesn't change).
    let fine_diagnostics = face_sums(&fine, nf, Vec3::ZERO, &[]);
    let (surface, gap) = fine_diagnostics.iter().fold((0.0, Vec3::ZERO), |s, f| (s.0 + f.0, s.1 + f.3));
    let o = Some(fine.bounds().center()).filter(|c| c.is_finite() && gap.len() <= 0.01 * surface).unwrap_or(Vec3::ZERO);
    let boundaries = b.solid.boundaries();
    let counts: Vec<_> =
        if boundaries.len() > 1 && boundaries.iter().all(|shell| shell.shell_condition() == truck_topology::shell::ShellCondition::Closed) {
            boundaries.iter().map(|shell| shell.face_iter().count()).collect()
        } else {
            Vec::new()
        };
    let mut local_origins = if !counts.is_empty() && closed_shell_meshes_usable(&counts, fine_diagnostics.iter()) {
        shell_face_origins(&fine, &counts, nf).unwrap_or_default()
    } else {
        Vec::new()
    };
    drop(fine_diagnostics);
    let [sf, sm, sc] = checked_quadratures([&fine, &medium, &coarse], nf, o, &counts, &mut local_origins);
    if require_closed && local_origins.is_empty() {
        return Err(crate::KernelError::Failed("measure: incomplete local shell tessellation".into()));
    }
    let (mut area, mut v6, mut mom) = (0.0, 0.0, Vec3::ZERO);
    let (mut volume_error, mut moment_error) = (0.0, Vec3::ZERO);
    for (face, ((f, m), c)) in sf.iter().zip(&sm).zip(&sc).enumerate() {
        let pick = pick_face(f, m, c);
        area += pick.0;
        if let Some(&shell_origin) = local_origins.get(face) {
            // Translate the first moment, not the volume. Inner shells retain
            // their negative sign, so cavities subtract from both properties.
            let translated = pick.2 + (shell_origin - o) * (4.0 * pick.1);
            add_compensated(&mut v6, &mut volume_error, pick.1);
            add_compensated(&mut mom.x, &mut moment_error.x, translated.x);
            add_compensated(&mut mom.y, &mut moment_error.y, translated.y);
            add_compensated(&mut mom.z, &mut moment_error.z, translated.z);
        } else {
            v6 += pick.1;
            mom += pick.2;
        }
    }
    if !local_origins.is_empty() {
        v6 += volume_error;
        mom += moment_error;
    }
    // The moments back about the origin. A gap the meshes leave (a crack where a trimmed face
    // meets a hole cut into it) is closed by a cone to the box's centre, which keeps it small
    // (a crack of 0.3 mm² moved a part ring's volume by 7 % about the origin 1000 mm away; about
    // the centre, by 0.1 %). Every body is measured by the same meshes this way, so a body and the
    // pieces a boolean cuts it into add up: a closed display plan measured instead would mesh
    // some faces more coarsely than the sums do and break that.
    let mom = o * (4.0 * v6) + mom;
    let volume = v6 / 6.0;
    let centroid = if v6.abs() > 1e-12 { mom / (4.0 * v6) } else { fine.bounds().center() };
    Ok((MassMeasure { volume, area, centroid, bbox: coarse.bounds().union(&fine.bounds()) }, topo))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{BoolOp, boolean, cylinder, torus};

    /// The mass properties alone are [`measure`]'s, to the bit, with the tessellations made at
    /// once; and on a curved intersection they are the textbook ones.
    #[test]
    fn mass_alone_is_the_full_measure() {
        let ring = torus(Vec3::ZERO, 10.0, 2.0).unwrap();
        let post = cylinder(Vec3::new(10.0, 0.0, -5.0), Vec3::Z, 1.5, 10.0).unwrap();
        let shared = boolean(&ring, &post, BoolOp::Intersect).unwrap().unwrap();
        for b in [&ring, &shared] {
            let (full, mass) = (measure(b).unwrap(), measure_mass(b).unwrap());
            assert_eq!(full.volume.to_bits(), mass.volume.to_bits());
            assert_eq!(full.area.to_bits(), mass.area.to_bits());
            assert_eq!(full.centroid, mass.centroid);
            assert_eq!((full.bbox.min, full.bbox.max), (mass.bbox.min, mass.bbox.max));
        }
        let want = 2.0 * std::f64::consts::PI.powi(2) * 10.0 * 4.0;
        let got = measure_mass(&ring).unwrap().volume;
        assert!((got - want).abs() < 1e-3 * want, "{got} against {want}");
        assert!(measure(&ring).unwrap().merged.faces > 0);
    }

    /// A 10 mm cube at `at`, each side in n × n squares of two triangles, one face per side;
    /// without its first `open` triangles.
    fn cube(at: Vec3, n: usize, open: usize) -> Mesh {
        let mut m = Mesh::default();
        let s = 10.0;
        for axis in 0..3 {
            for side in [0.0, 1.0] {
                for i in 0..n {
                    for j in 0..n {
                        let corner = |a: usize, b: usize| {
                            let mut c = [0.0; 3];
                            c[axis] = side * s;
                            c[(axis + 1) % 3] = a as f64 * s / n as f64;
                            c[(axis + 2) % 3] = b as f64 * s / n as f64;
                            at + Vec3::new(c[0], c[1], c[2])
                        };
                        let k = m.positions.len() as u32;
                        m.positions.extend([corner(i, j), corner(i + 1, j), corner(i + 1, j + 1), corner(i, j + 1)]);
                        m.triangles.extend(if side > 0.0 { [[k, k + 1, k + 2], [k, k + 2, k + 3]] } else { [[k, k + 2, k + 1], [k, k + 3, k + 2]] });
                        m.tri_face.extend([(2 * axis) as u32 + side as u32; 2]);
                    }
                }
            }
        }
        m.triangles.drain(..open);
        m.tri_face.drain(..open);
        m
    }

    /// The summed per-face sums of `m` about `o`, with the moments about the origin (as
    /// `measure` passes them on).
    fn sums(m: &Mesh, o: Vec3) -> (f64, f64, Vec3, Vec3) {
        let (area, v6, mom, normal) =
            face_sums(m, 6, o, &[]).iter().fold((0.0, 0.0, Vec3::ZERO, Vec3::ZERO), |s, f| (s.0 + f.0, s.1 + f.1, s.2 + f.2, s.3 + f.3));
        (area, v6, o * (4.0 * v6) + mom, normal)
    }

    /// A cube 1000 mm from the origin with one 0.5 mm² facet left out: about the box's centre
    /// the sums miss a cone of that facet to the centre (0.08 %), where about the origin they are
    /// 17 % over. Closed, it measures the same about either.
    #[test]
    fn a_mesh_left_open_is_measured_about_its_centre() {
        let at = Vec3::new(1000.0, 1000.0, 1000.0);
        let (closed, open) = (cube(at, 10, 0), cube(at, 10, 1));
        let centre = at + Vec3::new(5.0, 5.0, 5.0);
        for o in [Vec3::ZERO, centre] {
            let (area, v6, mom, normal) = sums(&closed, o);
            assert!((area - 600.0).abs() < 1e-9 && (v6 / 6.0 - 1000.0).abs() < 1e-6 && normal.len() < 1e-9);
            assert!((mom / (4.0 * v6) - centre).len() < 1e-6 * at.len(), "{o:?}");
        }
        let (_, v6_origin, _, normal) = sums(&open, Vec3::ZERO);
        assert!((normal.len() - 0.5).abs() < 1e-9);
        // The facet faces the origin: leaving it out adds its cone to the origin, 167 mm³.
        assert!((v6_origin / 6.0 - (1000.0 + 0.5 * 1000.0 / 3.0)).abs() < 1e-3, "{}", v6_origin / 6.0);
        let (_, v6, mom, _) = sums(&open, centre);
        assert!((v6 / 6.0 - (1000.0 - 0.5 * 5.0 / 3.0)).abs() < 1e-6, "{}", v6 / 6.0);
        assert!((mom / (4.0 * v6) - centre).len() < 0.01, "{:?}", mom / (4.0 * v6));
    }

    // A body's measured volume does not depend on where it sits: the same revolved ring of cones
    // and cylinders, moved far from the origin, measures what it measures at the origin.
    use crate::{revolve, transform};
    use solidcraft_geom::{Loop2, Plane, Region2, Vec2};
    use std::f64::consts::{PI, TAU};

    /// Ring cross-section in (radius, height): cones top and bottom, cylinders inside and out.
    const PROFILE: [(f64, f64); 6] = [(5.0, 0.0), (9.0, 0.0), (11.0, 2.0), (11.0, 6.0), (8.0, 8.0), (5.0, 8.0)];

    /// Pappus: 2π × the section's first moment about the axis.
    fn ring_volume() -> f64 {
        let mut moment6 = 0.0;
        for (i, &(x0, y0)) in PROFILE.iter().enumerate() {
            let (x1, y1) = PROFILE[(i + 1) % PROFILE.len()];
            moment6 += (x0 + x1) * (x0 * y1 - x1 * y0);
        }
        TAU * moment6 / 6.0
    }

    fn revolved(plane: &Plane, pts: &[Vec2]) -> Body {
        let region = Region2 { outer: Loop2::polygon(pts), holes: vec![] };
        revolve(plane, &[region], Vec2::ZERO, Vec2::Y, TAU).unwrap().pop().unwrap()
    }

    fn rel(a: f64, b: f64) -> f64 {
        (a - b).abs() / b.abs()
    }

    #[test]
    fn ring_volume_does_not_depend_on_placement() {
        let pts: Vec<Vec2> = PROFILE.iter().map(|&(r, z)| Vec2::new(r, z)).collect();
        let base = revolved(&Plane::XZ, &pts);
        let at_origin = measure(&base).unwrap();
        assert!(rel(at_origin.volume, ring_volume()) < 1e-4, "{} vs {}", at_origin.volume, ring_volume());
        for d in [100.0, 1000.0, 10000.0] {
            for axis in [Vec3::X, Vec3::Y, Vec3::Z, Vec3::new(1.0, 1.0, 1.0)] {
                let m = measure(&transform(&base, axis * d, Vec3::ZERO, Vec3::Z, 0.0).unwrap()).unwrap();
                assert!(rel(m.volume, at_origin.volume) < 1e-6, "moved {d} along {axis:?}: {} vs {}", m.volume, at_origin.volume);
                let off = m.centroid - at_origin.centroid - axis * d;
                assert!(off.len() < 1e-6 * d, "centroid moved {d} along {axis:?}: off by {off:?}");
            }
        }
    }

    #[test]
    fn cylinder_and_cone_volumes_far_from_the_origin() {
        let (r, h) = (7.0, 12.0);
        // A frustum, radii 7 and 3, height 10: πh/3 (R² + Rr + r²).
        let frustum = [Vec2::new(0.0, 0.0), Vec2::new(7.0, 0.0), Vec2::new(3.0, 10.0), Vec2::new(0.0, 10.0)];
        let cone_volume = PI * 10.0 / 3.0 * (49.0 + 21.0 + 9.0);
        for at in [Vec3::ZERO, Vec3::new(5000.0, -3000.0, 8000.0)] {
            let cyl = measure(&cylinder(at, Vec3::Z, r, h).unwrap()).unwrap();
            assert!(rel(cyl.volume, PI * r * r * h) < 5e-4, "cylinder at {at:?}: {}", cyl.volume);
            let cone = measure(&revolved(&Plane { origin: at, ..Plane::XZ }, &frustum)).unwrap();
            assert!(rel(cone.volume, cone_volume) < 5e-4, "frustum at {at:?}: {} vs {cone_volume}", cone.volume);
        }
    }
    #[test]
    fn closed_topology_nearly_missing_a_mesh_face_uses_legacy_origin() {
        let axes = [Vec3::X, -Vec3::X, Vec3::Y, -Vec3::Y, Vec3::Z, -Vec3::Z];
        let closed: Vec<_> = axes.into_iter().map(|normal| (1.0, 0.0, Vec3::ZERO, normal)).collect();
        let mut diag = [closed.clone(), closed].concat();
        assert!(closed_shell_meshes_usable(&[6, 6], diag.iter()));
        // A small legitimate gap still permits a local origin.
        diag[0].0 *= 0.99;
        diag[0].3 = diag[0].3 * 0.99;
        assert!(closed_shell_meshes_usable(&[6, 6], diag.iter()));
        // Opposite missing areas cancel globally but cannot cancel per shell.
        for i in [0, 7] {
            diag[i].0 = 0.1;
            diag[i].3 = diag[i].3.normalized().unwrap() * 0.1;
        }
        let gap = diag.iter().fold(Vec3::ZERO, |out, f| out + f.3);
        assert!(gap.len() < 1e-12);
        assert!(!closed_shell_meshes_usable(&[6, 6], diag.iter()));
        diag[0].0 = 0.0;
        assert!(!closed_shell_meshes_usable(&[6, 6], diag.iter()));
        assert!(!closed_shell_meshes_usable(&[6, 7], diag.iter()));
    }

    #[test]
    fn mixed_levels_with_unbalanced_selected_normals_repeat_legacy_quadrature() {
        fn compound(apex_x: f64) -> Mesh {
            let mut mesh = Mesh::default();
            for (shell, offset) in [Vec3::new(10_000.0, 0.0, 10_000.0), Vec3::new(-10_000.0, 2.0, -10_000.0)].into_iter().enumerate() {
                mesh.positions.extend([Vec3::ZERO, Vec3::X, Vec3::Y, Vec3::new(apex_x, 0.0, 1.0)].map(|p| p + offset));
                let start = (shell * 4) as u32;
                mesh.triangles.extend([[0, 2, 1], [0, 1, 3], [0, 3, 2], [1, 2, 3]].map(|face| face.map(|v| v + start)));
                mesh.tri_face.extend(start..start + 4);
            }
            mesh
        }
        let (fine, medium) = (compound(0.0), compound(0.1));
        let counts = [4, 4];
        let origin = fine.bounds().center();
        let f = face_sums(&fine, 8, origin, &[]);
        let m = face_sums(&medium, 8, origin, &[]);
        assert!(closed_shell_meshes_usable(&counts, f.iter()));
        assert!(closed_shell_meshes_usable(&counts, m.iter()));

        let meshes = [&fine, &medium, &medium];
        let mut local = shell_face_origins(&fine, &counts, 8).unwrap();
        let got = checked_quadratures(meshes, 8, origin, &counts, &mut local);
        assert!(local.is_empty());
        assert_eq!(got, [f.clone(), m.clone(), m]);
        assert_eq!(checked_quadratures(meshes, 8, origin, &[], &mut local), got);

        let local = &mut shell_face_origins(&fine, &counts, 8).unwrap();
        let fixed = checked_quadratures([&fine; 3], 8, origin, &counts, local);
        assert_eq!(local.len(), 8);
        assert_ne!(fixed[0], f);
        assert!((fixed[0].iter().map(|face| face.1).sum::<f64>() - 2.0).abs() < 1e-12);
    }
}
