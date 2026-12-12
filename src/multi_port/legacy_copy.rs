use super::{PortRef, Project, X_PORT, Y_PORT, Z_PORT};
use crate::model::{NodeId, NodeKind};
use std::collections::{BTreeMap, BTreeSet};

// A conservative ordinary canvas card footprint (the reroute dot is smaller).
const WIDTH: f32 = 218.;
const HEADER_FOOTER: f32 = 70.;
const ROW: f32 = 28.;
const GAP: f32 = 24.;
const CELL: f32 = 256.;

#[derive(Clone, Copy)]
struct Rect([f32; 2], [f32; 2]);
impl Rect {
    fn card(p: [f32; 2], kind: NodeKind) -> Self {
        Self(
            p,
            [
                p[0] + WIDTH,
                p[1] + HEADER_FOOTER + ROW * kind.spec().inputs.len() as f32,
            ],
        )
    }
    fn cells(self) -> impl Iterator<Item = (i32, i32)> {
        let [x0, y0] = self.0.map(|v| (v / CELL).floor() as i32);
        let [x1, y1] = self.1.map(|v| (v / CELL).floor() as i32);
        (x0..=x1).flat_map(move |x| (y0..=y1).map(move |y| (x, y)))
    }
    fn overlaps(self, b: Self) -> bool {
        self.0[0] < b.1[0] && b.0[0] < self.1[0] && self.0[1] < b.1[1] && b.0[1] < self.1[1]
    }
    fn in_world(self) -> bool {
        self.0
            .into_iter()
            .chain(self.1)
            .all(|v| v.is_finite() && v.abs() <= 1_000_000.)
    }
}
type Occupied = BTreeMap<(i32, i32), Vec<Rect>>;
fn add(cells: &mut Occupied, rect: Rect) {
    for coord in rect.cells() {
        cells.entry(coord).or_default().push(rect);
    }
}

pub(super) fn place(
    project: &mut Project,
    generated: &BTreeMap<PortRef, NodeId>,
) -> Result<(), String> {
    if generated.is_empty() {
        return Ok(());
    }
    let ids: BTreeSet<_> = generated.values().copied().collect();
    let mut cells = Occupied::new();
    let mut positions = BTreeMap::new();
    let mut vector_sources = BTreeSet::new();
    for n in &project.graph.nodes {
        if !ids.contains(&n.id) {
            positions.insert(n.id, n.position);
            if n.kind == NodeKind::ConstructVector {
                vector_sources.insert(n.id);
            }
            add(&mut cells, Rect::card(n.position, n.kind));
        }
    }
    let step = HEADER_FOOTER + ROW * NodeKind::PointComponent.spec().inputs.len() as f32 + GAP;
    let mut placements = BTreeMap::new();
    for (endpoint, &id) in generated {
        let [x, y] = positions[&endpoint.node];
        let rect = (1..=13)
            .flat_map(|col| [1., -1.].map(|sign| col as f32 * sign * (WIDTH + GAP)))
            .flat_map(|dx| {
                [0., -1., 1., -2., 2., -3., 3., -4., 4., -5., 5., -6., 6.]
                    .map(move |dy| Rect::card([x + dx, y + step * dy], NodeKind::PointComponent))
            })
            .find(|r| {
                r.in_world()
                    && !r.cells().any(|cell| {
                        cells
                            .get(&cell)
                            .is_some_and(|items| items.iter().any(|&old| old.overlaps(*r)))
                    })
            })
            .ok_or("座標ノードを重ねずに配置する場所がありません。元の作品は変更していません。")?;
        let is_vector = vector_sources.contains(&endpoint.node);
        let name = match (endpoint.port, is_vector) {
            (X_PORT, false) => "X 座標",
            (Y_PORT, false) => "Y 座標",
            (Z_PORT, false) => "Z 座標",
            (X_PORT, true) => "X 成分",
            (Y_PORT, true) => "Y 成分",
            (Z_PORT, true) => "Z 成分",
            _ => return Err("unknown coordinate output".into()),
        };
        placements.insert(id, (rect.0, name));
        add(&mut cells, rect);
    }
    for n in &mut project.graph.nodes {
        if let Some((position, name)) = placements.remove(&n.id) {
            n.position = position;
            n.name = name.into();
        }
    }
    if !placements.is_empty() {
        return Err("missing generated component".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        engine::Evaluator,
        model::{Graph, Tree, Value},
        multi_port::{PortProject, Wire},
        persistence,
    };

    #[test]
    fn legacy_copy_shares_axis_preserves_authored_cards_and_reopens_in_v1() {
        let mut g = Graph {
            next_id: 42,
            ..Graph::default()
        };
        let point = g.add(NodeKind::Point, [800., 300.]).unwrap();
        let a = g.add(NodeKind::Add, [1042., 300.]).unwrap();
        let b = g.add(NodeKind::Add, [1640., 300.]).unwrap();
        let c = g.add(NodeKind::Add, [1640., 700.]).unwrap();
        let handwritten = g.add(NodeKind::PointComponent, [0., 0.]).unwrap();
        for (key, value) in [("x", 2.), ("y", 7.), ("z", 19.)] {
            g.node_mut(point).unwrap().params.insert(key.into(), value);
        }
        for (id, value) in [(a, 100.), (b, 200.), (c, 100.)] {
            g.node_mut(id).unwrap().params.insert("b".into(), value);
        }
        g.node_mut(handwritten)
            .unwrap()
            .params
            .insert("axis".into(), 2.);
        g.connect(point, handwritten, "point").unwrap();
        let mut origin = Project::new("元の作品", g);
        origin.pan = [-170., 64.];
        origin.zoom = 0.81;
        let mut typed = PortProject::from_legacy(origin).unwrap();
        for (to, port) in [(a, Z_PORT), (b, Z_PORT), (c, X_PORT)] {
            typed
                .connect(PortRef { node: point, port }, to, "a")
                .unwrap();
        }
        let before = typed.encode().unwrap();
        let next = typed.project.graph.next_id;
        let copy = typed.materialize_point_ports_for_legacy_copy().unwrap();
        assert!(typed.to_legacy().is_err());
        assert_eq!(typed.encode().unwrap(), before);
        assert_eq!(
            (&copy.name, copy.pan, copy.zoom),
            (&typed.project.name, typed.project.pan, typed.project.zoom)
        );
        assert_eq!(copy.graph.nodes.len(), typed.project.graph.nodes.len() + 2);
        for n in &typed.project.graph.nodes {
            assert_eq!(copy.graph.node(n.id).unwrap().position, n.position);
        }
        let z = copy.graph.node(a).unwrap().inputs["a"];
        let x = copy.graph.node(c).unwrap().inputs["a"];
        assert_eq!([x, z], [next, next + 1]);
        assert_eq!(copy.graph.node(b).unwrap().inputs["a"], z);
        assert_ne!(z, handwritten);
        assert_eq!(copy.graph.node(handwritten).unwrap().inputs["point"], point);
        for (id, axis, name) in [(x, 0., "X 座標"), (z, 2., "Z 座標")] {
            let n = copy.graph.node(id).unwrap();
            assert_eq!(
                (n.kind, n.params["axis"], n.name.as_str(), n.inputs["point"]),
                (NodeKind::PointComponent, axis, name, point)
            );
            let r = Rect::card(n.position, n.kind);
            assert!(r.in_world());
            assert_ne!(n.position, [0., 0.]);
            assert!(
                copy.graph
                    .nodes
                    .iter()
                    .filter(|m| m.id != id)
                    .all(|m| !r.overlaps(Rect::card(m.position, m.kind)))
            );
        }
        let raw = serde_json::to_vec(&copy).unwrap();
        let reopened = persistence::decode_project(&raw).unwrap();
        let e = Evaluator::default().evaluate(&reopened.graph, &|| false);
        let scalar = |id| {
            e.outputs[&id]
                .as_ref()
                .unwrap()
                .branches
                .values()
                .flatten()
                .next()
                .unwrap()
                .number()
                .unwrap()
        };
        assert_eq!([scalar(a), scalar(b), scalar(c)], [119., 219., 102.]);
        assert_eq!(
            typed.materialize_point_ports_for_legacy_copy().unwrap(),
            copy
        );
    }

    #[test]
    fn legacy_copy_refuses_dispatch_frozen_recipients_and_id_exhaustion() {
        let mut g = Graph::default();
        let dispatch = g.add(NodeKind::SetDispatch, [0.; 2]).unwrap();
        let sink = g.add(NodeKind::Reroute, [240., 0.]).unwrap();
        let mut doc = PortProject::from_legacy(Project::new("Dispatch", g)).unwrap();
        doc.connect(
            PortRef {
                node: dispatch,
                port: X_PORT,
            },
            sink,
            "value",
        )
        .unwrap();
        let before = doc.encode().unwrap();
        assert!(
            doc.materialize_point_ports_for_legacy_copy()
                .unwrap_err()
                .contains("点")
        );
        assert_eq!(doc.encode().unwrap(), before);

        let mut g = Graph::default();
        let point = g.add(NodeKind::Point, [0.; 2]).unwrap();
        let sink = g.add(NodeKind::Add, [240., 0.]).unwrap();
        g.bake_node(sink, &Tree::single(Value::Number(19.)))
            .unwrap();
        let mut doc = PortProject::from_legacy(Project::new("固定先", g)).unwrap();
        for port in [super::super::PRIMARY_PORT, Z_PORT] {
            doc.wires = [Wire {
                from: PortRef { node: point, port },
                to: sink,
                input: "a".into(),
            }]
            .to_vec();
            let before = doc.wires.clone();
            assert!(
                doc.materialize_point_ports_for_legacy_copy()
                    .unwrap_err()
                    .contains("固定")
            );
            assert_eq!(doc.wires, before);
        }

        let mut g = Graph::default();
        let point = g.add(NodeKind::Point, [0.; 2]).unwrap();
        let sink = g.add(NodeKind::Add, [240., 0.]).unwrap();
        let mut doc = PortProject::from_legacy(Project::new("ID上限", g)).unwrap();
        doc.connect(
            PortRef {
                node: point,
                port: Z_PORT,
            },
            sink,
            "a",
        )
        .unwrap();
        doc.connect(
            PortRef {
                node: point,
                port: X_PORT,
            },
            sink,
            "b",
        )
        .unwrap();
        doc.project.graph.next_id = NodeId::MAX - 1;
        let before = (doc.project.clone(), doc.wires.clone());
        assert!(
            doc.materialize_point_ports_for_legacy_copy()
                .unwrap_err()
                .contains("ID")
        );
        assert_eq!((doc.project, doc.wires), before);
    }
}
