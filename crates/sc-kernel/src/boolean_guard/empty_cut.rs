use solidcraft_geom::Mesh;

use super::near::Near;

/// Bound the index allocation for a rare retry candidate.
const MAX_EMPTY_CUT_TOOL_TRIANGLES: usize = 60_000;

/// Reject an empty candidate only when a sampled target vertex is clearly outside the tool.
/// Missing tool faces or no witness leave the pre-existing bounds-only decision unchanged.
pub(super) fn uncovered_target(ma: &Mesh, mb: &Mesh, face_count: usize, tol: f64, sample_budget: usize) -> bool {
    // A curved tool can have the same bounds as a box and still leave its corners.
    // The sampled check can reject a clear uncovered point; it does not certify containment.
    // An omitted tool face can make ray parity report a false exterior. Keep the older
    // bounds-only decision for incomplete or unusually expensive tool tessellations.
    if face_count == 0
        || face_count > mb.triangles.len()
        || mb.triangles.len() > MAX_EMPTY_CUT_TOOL_TRIANGLES
        || mb.tri_face.len() != mb.triangles.len()
    {
        return false;
    }
    let mut covered = vec![false; face_count];
    for &face in &mb.tri_face {
        let Some(found) = covered.get_mut(face as usize) else {
            return false;
        };
        *found = true;
    }
    if covered.contains(&false) {
        return false;
    }
    let Some(near) = Near::new(mb, tol) else {
        return false;
    };
    let inside = mb.inside_index();
    let step = ma.triangles.len().div_ceil(sample_budget.max(3) / 3).max(1);
    ma.triangles.iter().step_by(step).filter_map(|t| ma.tri(t)).flatten().any(|p| p.is_finite() && !inside.contains(p) && !near.close(p))
}
