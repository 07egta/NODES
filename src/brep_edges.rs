//! Read-only Brep Edges classification, separate from legacy box edges and
//! Deconstruct Brep. Classify topological edge uses, never display triangles.
use crate::kernel_bridge::{R, Stop, kernel, stopped};
use solidcraft_geom::brep::Curve;
use solidcraft_geom::brep::snapshot::{BrepSnapshot, EdgeId, ShellId};
use solidcraft_kernel::Body;

/// IDs are local to the input snapshot. The original portable curve payload
/// is retained without fitting, tessellation or coordinate welding.
#[derive(Clone, Debug, PartialEq)]
pub struct ClassifiedEdge {
    pub shell: ShellId,
    pub edge: EdgeId,
    pub curve: Curve,
    pub use_count: usize,
    /// Two oppositely oriented uses on one face (a seam candidate).
    /// Does not certify the underlying surface's periodicity.
    pub same_face_seam: bool,
}

/// Node-local lanes in GH Brep Edges order (En, Ei, Em).
/// These are portable exact curve records, not graph Value/Tree outputs yet.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BrepEdgeGroups {
    pub naked: Vec<ClassifiedEdge>,
    pub interior: Vec<ClassifiedEdge>,
    pub non_manifold: Vec<ClassifiedEdge>,
}

/// Use the existing validated, shell-local adjacency index. Count oriented
/// trim uses, not distinct face IDs: a periodic seam can occur twice on one face.
/// Zero-use records have no GH lane and fail explicitly rather than vanishing.
/// This is valence classification, not geometric or orientation validation.
pub fn classify_snapshot(snapshot: &BrepSnapshot, stop: Stop) -> R<BrepEdgeGroups> {
    stopped(stop)?;
    let mut result = BrepEdgeGroups::default();
    for shell_index in 0..snapshot.shell_count() {
        stopped(stop)?;
        let shell_id = ShellId::new(shell_index as u32);
        let shell = snapshot
            .shell(shell_id)
            .ok_or("B-rep のシェル番号が無効です。")?;
        for (index, edge) in shell.data().edges.iter().enumerate() {
            stopped(stop)?;
            let edge_id = EdgeId::new(index as u32);
            let uses = shell
                .edge_uses(edge_id)
                .ok_or("B-rep の稜線番号が無効です。")?;
            let lane = match uses.len() {
                0 => {
                    return Err(format!(
                        "シェル {shell_index} の稜線 {index} はどの面にも使用されていません。"
                    ));
                }
                1 => &mut result.naked,
                2 => &mut result.interior,
                _ => &mut result.non_manifold,
            };
            lane.push(ClassifiedEdge {
                shell: shell_id,
                edge: edge_id,
                curve: edge.curve.clone(),
                use_count: uses.len(),
                same_face_seam: matches!(
                    uses,
                    [a, b] if a.loop_id.face == b.loop_id.face && a.forward != b.forward
                ),
            });
        }
    }
    stopped(stop)?;
    Ok(result)
}

/// Native-body entry point. The existing snapshot API refuses mesh-only bodies
/// and unsupported native carriers; never substitute the display mesh.
pub fn classify_body(body: &Body, stop: Stop) -> R<BrepEdgeGroups> {
    let snapshot = kernel("B-rep 稜線分類", stop, || body.topology_snapshot())?;
    classify_snapshot(&snapshot, stop)
}
