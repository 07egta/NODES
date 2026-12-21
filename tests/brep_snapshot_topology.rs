//! Exercise the portable audit/repair APIs on actual native NODES kernel
//! payloads under the root application's existing integration-test gate.

use solidcraft_geom::{
    Vec3,
    brep::{
        Curve, Edge, EdgeUse,
        snapshot::{BrepSnapshot, EdgeId, ShellId},
    },
};
use solidcraft_kernel::{box_solid, encode_native_body};

#[test]
fn native_box_orientation_repair_is_exact_and_transactional()
-> Result<(), Box<dyn std::error::Error>> {
    let body = box_solid(Vec3::ZERO, Vec3::new(10., 20., 30.))?;
    let bytes = encode_native_body(&body)?;
    let correct = body.topology_snapshot()?;
    let id = ShellId::new(0);
    let native = correct.shell(id).ok_or("missing native shell")?;
    assert_eq!(correct.shell_count(), 1);
    assert!(native.audit_topology().is_closed_oriented_manifold());
    let mut damaged = correct.to_portable();
    let face = &mut damaged.shells[0].faces[1];
    face.forward = !face.forward;
    for wire in &mut face.loops {
        wire.reverse();
        for use_ in wire {
            use_.forward = !use_.forward;
        }
    }
    let broken = BrepSnapshot::new(damaged.clone())?;
    assert!(
        !broken
            .shell(id)
            .ok_or("missing broken shell")?
            .audit_topology()
            .orientation_conflicts
            .is_empty()
    );
    let (fixed, count) = broken.with_repaired_shell_orientation(id)?;
    assert_eq!(count, 1);
    assert_eq!(fixed.to_portable(), correct.to_portable());
    assert_eq!(broken.to_portable(), damaged);
    assert_eq!(encode_native_body(&body)?, bytes);
    Ok(())
}

#[test]
fn native_box_redundant_micro_edge_merge_preserves_carriers()
-> Result<(), Box<dyn std::error::Error>> {
    let body = box_solid(Vec3::ZERO, Vec3::new(10., 20., 30.))?;
    let correct = body.topology_snapshot()?;
    let mut split = correct.to_portable();
    let shell = &mut split.shells[0];
    let i = shell
        .edges
        .iter()
        .position(|e| {
            let [a, b] = e.vertices;
            matches!(&e.curve, Curve::Line { start, end } if *start == shell.vertices[a as usize] && *end == shell.vertices[b as usize]
                && (0..3).filter(|&k| start[k] != end[k]).count() == 1)
        })
        .ok_or("missing exact axis-aligned line in native box")?;
    let [a, b] = shell.edges[i].vertices;
    let start = shell.vertices[a as usize];
    let end = shell.vertices[b as usize];
    let p = std::array::from_fn(|k| start[k] + (end[k] - start[k]) * 1e-8);
    let v = shell.vertices.len() as u32;
    let long = shell.edges.len() as u32;
    shell.vertices.push(p);
    shell.edges[i] = Edge {
        vertices: [a, v],
        curve: Curve::Line { start, end: p },
    };
    shell.edges.push(Edge {
        vertices: [v, b],
        curve: Curve::Line { start: p, end },
    });
    for wire in shell.faces.iter_mut().flat_map(|f| f.loops.iter_mut()) {
        if let Some(pos) = wire.iter().position(|u| u.edge as usize == i) {
            let use_ = EdgeUse {
                edge: long,
                forward: wire[pos].forward,
            };
            let insert = if use_.forward { pos + 1 } else { pos };
            wire.insert(insert, use_);
        }
    }
    let id = ShellId::new(0);
    let broken = BrepSnapshot::new(split.clone())?;
    assert!(
        broken
            .shell(id)
            .ok_or("missing split shell")?
            .audit_topology()
            .is_closed_oriented_manifold()
    );
    let fixed = broken.with_merged_short_axis_aligned_edge(id, EdgeId::new(i as u32), 1e-6)?;
    assert_eq!(fixed.to_portable(), correct.to_portable());
    assert_eq!(broken.to_portable(), split);
    let native = fixed.shell(id).ok_or("missing repaired shell")?;
    assert_eq!(native.audit_line_edges(0.)?.max_endpoint_gap, 0.);
    assert!(native.audit_topology().is_closed_oriented_manifold());
    Ok(())
}
