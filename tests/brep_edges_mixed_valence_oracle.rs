//! Independent mixed-valence portable B-rep oracle for Brep Edges.
//! Expected lane identities are authored in the fixture, not calculated by a node.
use serde::Deserialize;
use solidcraft_geom::brep::snapshot::{BrepSnapshot, EdgeId, ShellId};
use solidcraft_geom::brep::{Brep, Curve};
use std::collections::BTreeSet;

#[derive(Deserialize)]
struct Fixture {
    brep: Brep,
    // En, Ei, Em; each entry is [shell-local shell index, edge index].
    lanes: [Vec<[u32; 2]>; 3],
    probes: Vec<Probe>,
}

#[derive(Deserialize)]
struct Probe {
    edge: [u32; 2],
    // Face, loop, use position, forward.
    locations: Vec<(u32, u32, u32, bool)>,
}

fn fixture() -> Fixture {
    serde_json::from_str(include_str!("fixtures/brep_edges_mixed_valence.json")).unwrap()
}

#[test]
fn expected_lanes_are_disjoint_complete_and_ordered() {
    let fixture = fixture();
    let snapshot = BrepSnapshot::new(fixture.brep.clone()).unwrap();
    let mut seen = BTreeSet::new();
    let mut total = 0;
    assert_eq!(fixture.lanes.each_ref().map(Vec::len), [22, 14, 2]);
    for (lane, keys) in fixture.lanes.iter().enumerate() {
        assert!(keys.windows(2).all(|pair| pair[0] < pair[1]));
        for &[s, e] in keys {
            assert!(seen.insert([s, e]), "duplicate edge {s}:{e}");
            let shell = snapshot.shell(ShellId::new(s)).unwrap();
            let edge = shell.edge(EdgeId::new(e)).unwrap();
            let uses = shell.edge_uses(EdgeId::new(e)).unwrap();
            assert_eq!(uses.len().min(3), lane + 1, "edge {s}:{e}");
            assert_eq!(edge, &fixture.brep.shells[s as usize].edges[e as usize]);
        }
    }
    for s in 0..snapshot.shell_count() {
        let shell = snapshot.shell(ShellId::new(s as u32)).unwrap();
        total += shell.data().edges.len();
    }
    assert_eq!(total, 38);
    assert_eq!(seen.len(), total);
    assert_eq!(snapshot.to_portable(), fixture.brep);
}

#[test]
fn inner_loop_and_seam_uses_are_not_deduplicated_by_face() {
    let fixture = fixture();
    let snapshot = BrepSnapshot::new(fixture.brep).unwrap();
    for probe in fixture.probes {
        let [s, e] = probe.edge;
        let shell = snapshot.shell(ShellId::new(s)).unwrap();
        let uses = shell.edge_uses(EdgeId::new(e)).unwrap();
        let actual: Vec<_> = uses
            .iter()
            .map(|u| {
                (
                    u.loop_id.face.index(),
                    u.loop_id.index,
                    u.position,
                    u.forward,
                )
            })
            .collect();
        assert_eq!(actual, probe.locations, "edge {s}:{e}");
    }
    // An ordinary seam is interior; the same seam with a third trim from a
    // fin is non-manifold, even though only two distinct faces use the edge.
    let fin = snapshot.shell(ShellId::new(3)).unwrap();
    let uses = fin.edge_uses(EdgeId::new(2)).unwrap();
    let distinct_faces: BTreeSet<_> = uses.iter().map(|u| u.loop_id.face.index()).collect();
    assert_eq!(uses.len(), 3);
    assert_eq!(distinct_faces.len(), 2);
}

#[test]
fn closed_rims_are_curves_not_zero_length_chords() {
    let snapshot = BrepSnapshot::new(fixture().brep).unwrap();
    for s in [2, 3] {
        let shell = snapshot.shell(ShellId::new(s)).unwrap();
        for e in [0, 1] {
            let edge = shell.edge(EdgeId::new(e)).unwrap();
            assert_eq!(edge.vertices[0], edge.vertices[1]);
            assert_eq!(shell.edge_uses(EdgeId::new(e)).unwrap().len(), 1);
            match &edge.curve {
                Curve::CircleArc {
                    frame,
                    radius,
                    angle,
                } => {
                    assert_eq!(*radius, 1.);
                    assert_eq!(*angle, [0., std::f64::consts::TAU]);
                    assert_eq!(frame.origin[2], f64::from(e) * 2.);
                }
                other => panic!("expected exact circle, got {other:?}"),
            }
        }
    }
}
