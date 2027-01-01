//! Rebuild the five editable .morph examples with cargo run --example goal_solver.
use nodes::graph_api;
use nodes::model::{Curve, Graph, Mesh, NodeId, NodeKind as K, Tree, Value};
use nodes::persistence::{self, Project};
use std::collections::BTreeMap;
use std::path::Path;

type P = [f64; 3];

#[derive(Default)]
struct Example {
    graph: Graph,
    goals: Vec<NodeId>,
}

impl Example {
    fn node(&mut self, kind: K, x: f32, y: f32, params: &[(&str, f64)]) -> NodeId {
        let id = self.graph.add(kind, [x, y]).unwrap();
        let n = self.graph.node_mut(id).unwrap();
        n.preview = false;
        for &(key, value) in params {
            *n.params.get_mut(key).unwrap() = value;
        }
        id
    }
    fn input(&mut self, name: &str, items: Vec<Value>) -> NodeId {
        let kind = match items[0] {
            Value::Point(_) => K::ParamPoint,
            Value::Curve(_) => K::ParamCurve,
            Value::Mesh(_) => K::ParamMesh,
            _ => unreachable!(),
        };
        let id = self.node(kind, 0., self.goals.len() as f32 * 310., &[]);
        self.graph.node_mut(id).unwrap().name = name.into();
        self.graph
            .bake_node(
                id,
                &Tree {
                    branches: BTreeMap::from([(vec![0], items)]),
                },
            )
            .unwrap();
        id
    }
    fn wire(&mut self, from: NodeId, to: NodeId, input: usize) {
        let key = self.graph.node(to).unwrap().kind.spec().inputs[input].key;
        self.graph.connect(from, to, key).unwrap();
    }
    fn goal(&mut self, kind: K, input: NodeId, params: &[(&str, f64)]) {
        let id = self.node(kind, 270., self.goals.len() as f32 * 310., params);
        self.wire(input, id, 0);
        self.goals.push(id);
    }
    fn pin(&mut self, points: &[P]) {
        let input = self.input("支持点", points.iter().copied().map(Value::Point).collect());
        self.goal(K::GoalAnchor, input, &[]);
    }
    fn save(mut self, file: &str, name: &str, output: K) {
        let mut source = self.goals[0];
        for j in 1..self.goals.len() {
            let id = self.node(K::GoalCombine, 550., (j as f32 - 0.5) * 310., &[]);
            self.wire(source, id, 0);
            self.wire(self.goals[j], id, 1);
            source = id;
        }
        let solver = self.node(K::GoalSolver, 805., 180., &[("iterations", 2000.)]);
        self.wire(source, solver, 0);
        for (j, k) in [
            output,
            K::SolverResiduals,
            K::SolverIterations,
            K::SolverConverged,
            K::SolverReport,
        ]
        .into_iter()
        .enumerate()
        {
            let id = self.node(k, 1090., j as f32 * 130., &[]);
            self.wire(solver, id, 0);
            if j == 0 {
                let mut shown = id;
                if k == K::SolverPoints {
                    let sphere = self.node(
                        K::Sphere,
                        1360.,
                        0.,
                        &[("radius", 5.), ("segments", 24.), ("rings", 12.)],
                    );
                    let mv = self.node(K::Move, 1630., 175., &[]);
                    self.wire(sphere, mv, 0);
                    for axis in 0..3 {
                        let component =
                            self.node(K::PointComponent, 1360., 180. + axis as f32 * 150., &[]);
                        let key = K::PointComponent.spec().inputs[1].key;
                        self.graph
                            .node_mut(component)
                            .unwrap()
                            .params
                            .insert(key.into(), axis as f64);
                        self.wire(id, component, 0);
                        self.wire(component, mv, axis + 1);
                    }
                    shown = mv;
                }
                let x = self.graph.node(shown).unwrap().position[0] + 270.;
                let end = self.node(K::Output, x, 0., &[]);
                self.wire(shown, end, 0);
                self.graph.node_mut(end).unwrap().preview = true;
            }
        }
        let mut project = Project::new(name, self.graph);
        project.zoom = if output == K::SolverPoints { 0.47 } else { 0.6 };
        project.pan = [20., 40.];
        let eval = graph_api::evaluate(&project.graph, &|| false).unwrap();
        for (id, out) in eval.outputs.iter() {
            if let Err(msg) = out {
                panic!("{name} {id} {msg}");
            }
        }
        assert!(eval.warnings.is_empty(), "{name} {:?}", eval.warnings);
        let dir = Path::new("examples/goals");
        std::fs::create_dir_all(dir).unwrap();
        let path = dir.join(format!("{file}.morph"));
        persistence::save(&path, &project).unwrap();
        let loaded = persistence::load(&path).unwrap();
        assert_eq!(loaded.graph, project.graph);
        println!("{file} {}", project.graph.nodes.len());
    }
}

fn net(shade: bool) {
    let mut ex = Example::default();
    let mut mesh = Mesh::default();
    let mut fixed = Vec::new();
    let n = 9;
    for j in 0..n {
        for i in 0..n {
            let z = if shade {
                (i as f64 - 4.) * (j as f64 - 4.) * 1.25
            } else {
                0.
            };
            let p = [i as f64 * 10., j as f64 * 10., z];
            mesh.vertices.push(p);
            let rim = i == 0 || j == 0 || i == n - 1 || j == n - 1;
            if rim && (!shade || (i == 0 || i == n - 1) && (j == 0 || j == n - 1)) {
                fixed.push(p);
            }
            if i > 0 && j > 0 {
                let a = j * n + i;
                mesh.triangles.extend(if (i + j) % 2 == 0 {
                    [[a - n - 1, a - n, a], [a - n - 1, a, a - 1]]
                } else {
                    [[a - n - 1, a - n, a - 1], [a - n, a, a - 1]]
                });
            }
        }
    }
    let m = ex.input("膜の初期メッシュ", vec![Value::Mesh(mesh.into())]);
    ex.goal(K::GoalLength, m, &[("length", 0.), ("elastic", 1.)]);
    ex.pin(&fixed);
    ex.goal(K::GoalLoad, m, &[("z", if shade { -0.1 } else { 12. })]);
    if shade {
        ex.save("tensile-shade", "四隅で張る日よけ", K::SolverMeshes);
    } else {
        ex.save("gridshell", "逆吊りの格子シェル", K::SolverMeshes);
    }
}

fn facade() {
    let mut ex = Example::default();
    let mut panels = Vec::new();
    for j in 0..3 {
        for i in 0..5 {
            let points = [(i, j), (i + 1, j), (i + 1, j + 1), (i, j + 1)].map(|(a, b)| {
                [
                    a as f64 * 12.,
                    (a as f64 * 0.8 + b as f64 * 0.3).sin() * 5.,
                    b as f64 * 12.,
                ]
            });
            panels.push(Value::Curve(
                Curve {
                    points: points.to_vec(),
                    closed: true,
                    geometry: None,
                }
                .into(),
            ));
        }
    }
    let c = ex.input("外装パネルの輪郭", panels);
    ex.goal(K::GoalPlanarQuad, c, &[]);
    ex.pin(&[[0., 0., 0.]]);
    ex.save("facade", "平面パネルの外装", K::SolverCurves);
}

fn packing() {
    let mut ex = Example::default();
    let mut centers = Vec::new();
    for j in 0..3 {
        for i in 0..4 {
            centers.push(Value::Point([i as f64 * 8. + 4., j as f64 * 8. + 4., 5.]));
        }
    }
    let source = ex.input("球の初期中心", centers);
    ex.goal(K::GoalSpheres, source, &[("radius", 5.)]);
    ex.goal(
        K::GoalBox,
        source,
        &[
            ("xmin", 5.),
            ("xmax", 36.),
            ("ymin", 5.),
            ("ymax", 26.),
            ("zmin", 5.),
            ("zmax", 5.),
        ],
    );
    ex.save("sphere-packing", "箱に収める12個の球", K::SolverPoints);
}

fn fold() {
    let mut ex = Example::default();
    let p = [[0., 0., 0.], [40., 0., 0.], [20., 25., 0.], [20., -25., 0.]];
    let m = ex.input(
        "折る前の二面",
        vec![Value::Mesh(
            Mesh {
                vertices: p.to_vec(),
                triangles: vec![[0, 1, 2], [1, 0, 3]],
            }
            .into(),
        )],
    );
    ex.goal(K::GoalLength, m, &[]);
    ex.pin(&p[..3]);
    let hinge = ex.input("軸の両端と両翼", p.into_iter().map(Value::Point).collect());
    ex.goal(K::GoalHinge, hinge, &[("angle", 115.), ("strength", 5.)]);
    ex.save("folded-plate", "折り角を指定した二枚の板", K::SolverMeshes);
}

fn main() {
    net(false);
    facade();
    packing();
    fold();
    net(true);
}
