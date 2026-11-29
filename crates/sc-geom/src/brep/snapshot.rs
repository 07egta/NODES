//! Immutable, shell-shared views of portable B-rep v3 geometry.
//!
//! IDs are dense and local to the snapshot (face/edge/vertex IDs to a shell).
//! They are not persistent CAD feature names. A replaced shell invalidates its
//! old IDs; unchanged shells keep their allocation and local ordering.
use std::sync::{Arc, OnceLock};

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use super::{Brep, Edge, EdgeUse, Face, Invalid, Shell, VERSION, validate_shells};

macro_rules! local_id {
    ($name:ident) => {
        #[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
        pub struct $name(u32);

        impl $name {
            pub const fn new(index: u32) -> Self {
                Self(index)
            }

            pub const fn index(self) -> u32 {
                self.0
            }
        }
    };
}

local_id!(ShellId);
local_id!(FaceId);
local_id!(EdgeId);
local_id!(VertexId);

/// A trim loop is addressed by its owning face and index within that face.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct LoopId {
    pub face: FaceId,
    pub index: u32,
}

/// An oriented use, not just an edge/face pair: a periodic seam can occur
/// twice on the same face and must not be deduplicated.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct EdgeUseLocation {
    pub loop_id: LoopId,
    pub position: u32,
    pub forward: bool,
}

/// Compressed adjacency: one offsets array and one flat values array.
/// Built only from a structurally validated shell, in deterministic order.
#[derive(Debug)]
struct Incidence<T> {
    offsets: Vec<usize>,
    values: Vec<T>,
}

impl<T: Copy> Incidence<T> {
    fn build<I: Iterator<Item = (usize, T)>>(
        groups: usize,
        pairs: impl Fn() -> I,
        filler: T,
    ) -> Self {
        let mut offsets = vec![0; groups + 1];
        for (group, _) in pairs() {
            offsets[group + 1] += 1;
        }
        for i in 1..offsets.len() {
            offsets[i] += offsets[i - 1];
        }
        let mut values = vec![filler; offsets[groups]];
        let mut cursor = offsets[..groups].to_vec();
        for (group, value) in pairs() {
            values[cursor[group]] = value;
            cursor[group] += 1;
        }
        Self { offsets, values }
    }

    fn get(&self, group: usize) -> Option<&[T]> {
        let start = *self.offsets.get(group)?;
        let end = *self.offsets.get(group.checked_add(1)?)?;
        self.values.get(start..end)
    }
}

#[derive(Debug)]
struct Adjacency {
    edge_uses: Incidence<EdgeUseLocation>,
    vertex_edges: Incidence<EdgeId>,
}

impl Adjacency {
    fn build(shell: &Shell) -> Self {
        let edge_uses = Incidence::build(
            shell.edges.len(),
            || {
                shell.faces.iter().enumerate().flat_map(|(f, face)| {
                    face.loops.iter().enumerate().flat_map(move |(l, wire)| {
                        wire.iter().enumerate().map(move |(p, use_)| {
                            (
                                use_.edge as usize,
                                EdgeUseLocation {
                                    loop_id: LoopId {
                                        face: FaceId(f as u32),
                                        index: l as u32,
                                    },
                                    position: p as u32,
                                    forward: use_.forward,
                                },
                            )
                        })
                    })
                })
            },
            EdgeUseLocation {
                loop_id: LoopId {
                    face: FaceId(0),
                    index: 0,
                },
                position: 0,
                forward: false,
            },
        );
        let vertex_edges = Incidence::build(
            shell.vertices.len(),
            || {
                shell.edges.iter().enumerate().flat_map(|(i, edge)| {
                    let [a, b] = edge.vertices;
                    let id = EdgeId(i as u32);
                    [(a as usize, id), (b as usize, id)]
                        .into_iter()
                        .take(if a == b { 1 } else { 2 })
                })
            },
            EdgeId(0),
        );
        Self {
            edge_uses,
            vertex_edges,
        }
    }
}

/// Read-only shell arena. Geometry and its lazily built topology index have
/// the same lifetime and cannot diverge through mutation.
#[derive(Debug)]
pub struct IndexedShell {
    data: Shell,
    adjacency: OnceLock<Adjacency>,
}

impl IndexedShell {
    fn new(data: Shell) -> Self {
        Self {
            data,
            adjacency: OnceLock::new(),
        }
    }

    fn adjacency(&self) -> &Adjacency {
        self.adjacency.get_or_init(|| Adjacency::build(&self.data))
    }

    pub fn data(&self) -> &Shell {
        &self.data
    }

    pub fn face(&self, id: FaceId) -> Option<&Face> {
        self.data.faces.get(id.index() as usize)
    }

    pub fn edge(&self, id: EdgeId) -> Option<&Edge> {
        self.data.edges.get(id.index() as usize)
    }

    pub fn vertex(&self, id: VertexId) -> Option<&[f64; 3]> {
        self.data.vertices.get(id.index() as usize)
    }

    pub fn trim_loop(&self, id: LoopId) -> Option<&[EdgeUse]> {
        self.face(id.face)?
            .loops
            .get(id.index as usize)
            .map(Vec::as_slice)
    }

    /// All oriented uses in face/loop/use order, including seam repeats.
    /// None means an invalid ID; an empty slice means an unused edge.
    pub fn edge_uses(&self, id: EdgeId) -> Option<&[EdgeUseLocation]> {
        self.edge(id)?;
        self.adjacency().edge_uses.get(id.index() as usize)
    }

    /// Each incident edge once, even when both endpoints are this vertex.
    pub fn incident_edges(&self, id: VertexId) -> Option<&[EdgeId]> {
        self.vertex(id)?;
        self.adjacency().vertex_edges.get(id.index() as usize)
    }
}

/// Validated portable geometry, with O(1) clones for runtime sharing and
/// Undo snapshots. It does not certify surface coincidence or solid validity.
#[derive(Clone, Debug)]
pub struct BrepSnapshot {
    shells: Arc<Vec<Arc<IndexedShell>>>,
}

impl BrepSnapshot {
    /// Consume portable geometry without copying its curve/surface arrays.
    pub fn new(brep: Brep) -> Result<Self, Invalid> {
        brep.validate()?;
        Ok(Self {
            shells: Arc::new(
                brep.shells
                    .into_iter()
                    .map(|shell| Arc::new(IndexedShell::new(shell)))
                    .collect(),
            ),
        })
    }

    pub fn shell_count(&self) -> usize {
        self.shells.len()
    }

    pub fn shell(&self, id: ShellId) -> Option<&IndexedShell> {
        self.shells.get(id.index() as usize).map(Arc::as_ref)
    }

    /// Whether the same shell allocation (including the lazy index) is
    /// retained in both versions. This is not geometric equality.
    pub fn shares_shell(&self, other: &Self, id: ShellId) -> bool {
        self.shells
            .get(id.index() as usize)
            .zip(other.shells.get(id.index() as usize))
            .is_some_and(|(a, b)| Arc::ptr_eq(a, b))
    }

    /// Transactionally replace one complete shell. Revalidate the aggregate
    /// budget before publishing, retaining all other geometry and indices.
    /// This is a structural edit, not a geometric healing operation.
    pub fn with_replaced_shell(&self, id: ShellId, shell: Shell) -> Result<Self, Invalid> {
        let index = id.index() as usize;
        if index >= self.shells.len() {
            return Err(Invalid("shell reference"));
        }
        validate_shells(
            VERSION,
            self.shells
                .iter()
                .enumerate()
                .map(|(i, old)| if i == index { &shell } else { &old.data }),
        )?;
        let mut next = self.clone();
        Arc::make_mut(&mut next.shells)[index] = Arc::new(IndexedShell::new(shell));
        Ok(next)
    }

    /// Explicit deep-copy boundary for callers that require owned records.
    pub fn to_portable(&self) -> Brep {
        Brep {
            version: VERSION,
            shells: self.shells.iter().map(|shell| shell.data.clone()).collect(),
        }
    }
}

impl Serialize for BrepSnapshot {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        #[derive(Serialize)]
        struct BorrowedBrep<'a> {
            version: u32,
            shells: Vec<&'a Shell>,
        }

        BorrowedBrep {
            version: VERSION,
            shells: self.shells.iter().map(|shell| &shell.data).collect(),
        }
        .serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for BrepSnapshot {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Self::new(Brep::deserialize(deserializer)?).map_err(serde::de::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::brep::{Curve, Frame, Surface};

    fn triangle() -> Shell {
        let vertices = vec![[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]];
        let edges = (0..3)
            .map(|i| Edge {
                vertices: [i as u32, ((i + 1) % 3) as u32],
                curve: Curve::Line {
                    start: vertices[i],
                    end: vertices[(i + 1) % 3],
                },
            })
            .collect();
        Shell {
            vertices,
            edges,
            faces: vec![Face {
                loops: vec![(0..3)
                    .map(|edge| EdgeUse {
                        edge,
                        forward: true,
                    })
                    .collect()],
                surface: Surface::Plane {
                    origin: [0.; 3],
                    u_axis: [1., 0., 0.],
                    v_axis: [0., 1., 0.],
                },
                forward: true,
            }],
        }
    }

    #[test]
    fn snapshot_reuses_all_unedited_shells_and_preserves_v3_wire()
    -> Result<(), Box<dyn std::error::Error>> {
        let original = Brep {
            version: VERSION,
            shells: vec![triangle(), triangle()],
        };
        let snapshot = BrepSnapshot::new(original.clone())?;
        let saved = serde_json::to_vec(&snapshot)?;
        assert_eq!(saved, serde_json::to_vec(&original)?);
        let restored: BrepSnapshot = serde_json::from_slice(&saved)?;
        assert_eq!(restored.to_portable(), original);

        let first = ShellId::new(0);
        let second = ShellId::new(1);
        let old_shell = snapshot.shell(second).ok_or("missing shell")?;
        let old_edges = old_shell.incident_edges(VertexId::new(0));
        assert_eq!(old_edges, Some([EdgeId::new(0), EdgeId::new(2)].as_slice()));
        let mut replacement = triangle();
        replacement.faces[0].forward = false;
        let next = snapshot.with_replaced_shell(first, replacement)?;
        assert!(!snapshot.shares_shell(&next, first));
        assert!(snapshot.shares_shell(&next, second));
        let next_shell = next.shell(second).ok_or("missing shared shell")?;
        assert!(std::ptr::eq(old_shell, next_shell));
        assert_eq!(snapshot.to_portable(), original);
        assert!(!next.shell(first).ok_or("missing shell")?.data().faces[0].forward);
        assert!(snapshot.shell(ShellId::new(u32::MAX)).is_none());
        assert!(old_shell.edge_uses(EdgeId::new(u32::MAX)).is_none());

        let mut invalid = triangle();
        invalid.faces[0].loops[0][0].edge = u32::MAX;
        assert!(snapshot.with_replaced_shell(first, invalid).is_err());
        assert_eq!(snapshot.to_portable(), original);
        Ok(())
    }

    #[test]
    fn seam_uses_and_self_loop_incidence_are_not_confused()
    -> Result<(), Box<dyn std::error::Error>> {
        let frame = Frame {
            origin: [0.; 3],
            x_axis: [1., 0., 0.],
            y_axis: [0., 1., 0.],
        };
        let shell = Shell {
            vertices: vec![[1., 0., 0.]],
            edges: vec![Edge {
                vertices: [0, 0],
                curve: Curve::CircleArc {
                    frame: frame.clone(),
                    radius: 1.,
                    angle: [0., std::f64::consts::TAU],
                },
            }],
            // Structural fixture only: this is not a valid geometric face.
            faces: vec![Face {
                loops: vec![vec![
                    EdgeUse {
                        edge: 0,
                        forward: true,
                    },
                    EdgeUse {
                        edge: 0,
                        forward: false,
                    },
                ]],
                surface: Surface::Cylinder {
                    frame,
                    radius: 1.,
                    angle: [0., std::f64::consts::TAU],
                    height: [0., 1.],
                },
                forward: true,
            }],
        };
        let snapshot = BrepSnapshot::new(Brep {
            version: VERSION,
            shells: vec![shell],
        })?;
        let shell = snapshot.shell(ShellId::new(0)).ok_or("missing shell")?;
        let uses = shell.edge_uses(EdgeId::new(0)).ok_or("missing edge")?;
        assert_eq!(uses.len(), 2);
        assert!(uses[0].forward);
        assert!(!uses[1].forward);
        assert_eq!(uses[1].position, 1);
        assert_eq!(uses[0].loop_id, uses[1].loop_id);
        assert_eq!(shell.trim_loop(uses[0].loop_id).map(<[_]>::len), Some(2));
        assert_eq!(
            shell.incident_edges(VertexId::new(0)),
            Some([EdgeId::new(0)].as_slice())
        );
        Ok(())
    }

    #[test]
    fn clones_share_payload_and_thread_safe_index() -> Result<(), Invalid> {
        fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<BrepSnapshot>();
        let snapshot = BrepSnapshot::new(Brep {
            version: VERSION,
            shells: vec![triangle()],
        })?;
        let copies = vec![snapshot.clone(); 16_384];
        std::thread::scope(|scope| {
            for chunk in copies.chunks(4096) {
                let original = &snapshot;
                scope.spawn(move || {
                    for copy in chunk {
                        assert!(original.shares_shell(copy, ShellId::new(0)));
                        assert_eq!(
                            copy.shell(ShellId::new(0))
                                .and_then(|shell| shell.edge_uses(EdgeId::new(0)))
                                .map(<[_]>::len),
                            Some(1)
                        );
                    }
                });
            }
        });
        Ok(())
    }

    #[test]
    #[ignore = "manual wall-clock comparison; run in release mode"]
    fn benchmark_clone_sharing() -> Result<(), Invalid> {
        use std::hint::black_box;
        use std::time::Instant;

        let portable = Brep {
            version: VERSION,
            shells: vec![triangle(); 64],
        };
        let snapshot = BrepSnapshot::new(portable.clone())?;
        for count in [1_000, 16_384] {
            let start = Instant::now();
            for _ in 0..count {
                black_box(portable.clone());
            }
            let deep = start.elapsed();
            let start = Instant::now();
            for _ in 0..count {
                black_box(snapshot.clone());
            }
            eprintln!(
                "shells=64 clones={count}: portable={deep:?}, snapshot={:?}",
                start.elapsed()
            );
        }
        Ok(())
    }
}
