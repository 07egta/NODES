use crate::{
    fit::{Loop, fit},
    graph,
    pattern::Pattern,
    run::{self, Host, Problem},
    shape::area,
};
use serde_json::{Value, json};

/// SolidCraft の代わりに、呼ばれたコマンドを記録して決まった返事をする。
#[derive(Default)]
struct Recorder {
    calls: Vec<(String, Value)>,
    preview: bool,
    files: Vec<(String, Vec<u8>)>,
}

impl Host for Recorder {
    type Error = Problem;

    fn run(&mut self, command: &str, params: Value) -> Result<Value, Problem> {
        self.calls.push((command.into(), params));
        Ok(match command {
            "plugin.preview" => json!({"preview": self.preview}),
            "sketch.create" => json!({"sketch": self.count("sketch.create")}),
            "solid.extrude" => json!({"created_bodies": ["Body1"]}),
            "model.faces" => json!({"faces": [
                {"index": 4, "plane_normal": [0, 0, -1], "centroid": [0, 0, 0]},
                {"index": 7, "plane_normal": [0, 0, 1], "centroid": [0, 0, 3]},
            ]}),
            // 100 × 60 の面。中央に直径 20 の穴。
            "sketch.inspect" => json!({
                "curves": [
                    {"id": "l1", "type": "line", "start_at": [0, 0], "end_at": [100, 0]},
                    {"id": "l2", "type": "line", "start_at": [100, 0], "end_at": [100, 60]},
                    {"id": "l3", "type": "line", "start_at": [100, 60], "end_at": [0, 60]},
                    {"id": "l4", "type": "line", "start_at": [0, 60], "end_at": [0, 0]},
                    {"id": "c1", "type": "circle", "center_at": [50, 30], "radius": 10},
                ],
                "profiles": [{"curves": ["l1", "l2", "l3", "l4"], "holes": [["c1"]], "area_mm2": 5685.84}],
            }),
            _ => json!({}),
        })
    }

    fn progress(&mut self, _: f32, _: &str) {}
    fn warn(&mut self, _: &str) {}
    fn cancelled(&self) -> bool {
        false
    }

    fn read(&mut self, _: &str, path: &str) -> Result<Vec<u8>, Problem> {
        let found = self.files.iter().find(|f| f.0 == path);
        found.map(|f| f.1.clone()).ok_or(Problem {
            field: "file",
            reason: "無い".into(),
        })
    }
}

impl Recorder {
    fn count(&self, command: &str) -> usize {
        self.calls.iter().filter(|c| c.0 == command).count()
    }

    fn names(&self) -> Vec<&str> {
        self.calls.iter().map(|c| c.0.as_str()).collect()
    }
}

fn pattern(params: Value) -> (Recorder, Result<Value, Problem>) {
    let mut host = Recorder::default();
    let reply = run::pattern(&mut host, &params);
    (host, reply)
}

const HEXAGON: &str = include_str!("../presets/hexagon.morph");

#[test]
fn every_pattern_makes_a_perforated_plate_with_its_defaults() {
    for (id, _) in Pattern::ALL {
        let (host, reply) = pattern(json!({"pattern": id}));
        let reply = reply.unwrap_or_else(|e| panic!("{id}: {e:?}"));
        let (cells, ratio) = (
            reply["cells"].as_u64().unwrap(),
            reply["area_ratio"].as_f64().unwrap(),
        );
        assert!(cells >= 10, "{id}: {cells}");
        assert!((0.08..0.85).contains(&ratio), "{id}: {ratio}");
        assert!(reply["nodes"].as_u64().unwrap() >= 2);
        // 穴は外形と 1 枚のスケッチにまとめ、押し出しは 1 回だけ。
        assert_eq!(
            host.names(),
            [
                "plugin.preview",
                "sketch.create",
                "sketch.insert_svg",
                "sketch.finish",
                "solid.extrude"
            ]
        );
    }
}

#[test]
fn patterns_keep_their_size_when_the_plate_grows() {
    for (id, _) in Pattern::ALL {
        let make = |width| {
            let (_, reply) = pattern(
                json!({"pattern": id, "size": 20, "dot": 10, "width": width, "height": width}),
            );
            reply.unwrap_or_else(|e| panic!("{id} {width}: {e:?}"))["cells"]
                .as_f64()
                .unwrap()
        };
        let (small, large) = (make(90.), make(170.));
        // 80² と 160² の範囲。端のますの分だけ 4 倍からずれる。
        // トルシェのますは隣とつながって大きくなるので、数は面積に比例しない。
        let least = if id == "truchet" { 1.2 } else { 2.2 };
        assert!(
            (least..5.5).contains(&(large / small)),
            "{id}: {small} → {large}"
        );
    }
}

#[test]
fn hexagon_cells_have_the_pitch_and_wall_asked_for() {
    let params = json!({"pattern": "hexagon", "size": 10, "web": 2, "edge": "whole", "width": 104, "height": 84});
    let (_, reply) = pattern(params);
    let reply = reply.unwrap();
    let cells = reply["cells"].as_f64().unwrap();
    // 対辺 8 mm の正六角形の面積。
    let one = 8f64.powi(2) * 3f64.sqrt() * 0.5;
    assert!((reply["area_mm2"].as_f64().unwrap() / cells - one).abs() < 1e-3);
    assert_eq!(reply["edges"].as_f64().unwrap(), cells * 6.);
}

#[test]
fn dots_and_shippo_become_true_arcs() {
    let (host, _) = pattern(json!({"pattern": "sunflower", "size": 7, "dot": 4, "edge": "whole"}));
    let svg = host.calls[2].1["text"].as_str().unwrap();
    assert!(svg.matches("<circle").count() > 50 && svg.matches("<path").count() == 1);
    let (_, reply) = pattern(json!({"pattern": "shippo", "size": 16, "edge": "whole"}));
    let reply = reply.unwrap();
    // 花びらは 2 本、星は 4 本の円弧。折れ線のままなら何十本にもなる。
    let per_cell = reply["edges"].as_f64().unwrap() / reply["cells"].as_f64().unwrap();
    assert!((2. ..=4.).contains(&per_cell), "{per_cell}");
}

#[test]
fn a_picked_face_is_measured_first_and_then_cut() {
    let pick = json!([{"type": "face", "body": "Part", "index": 3, "point": [1, 2, 3]}]);
    let params = json!({"pattern": "hexagon", "place": "face", "face": pick, "operation": "cut", "depth": 0.5});
    let (host, reply) = pattern(params);
    let reply = reply.unwrap();
    assert_eq!(
        host.names(),
        [
            "sketch.create",
            "sketch.inspect",
            "sketch.cancel",
            "plugin.preview",
            "sketch.create",
            "sketch.insert_svg",
            "sketch.finish",
            "solid.extrude"
        ]
    );
    assert_eq!(
        host.calls[0].1["plane"],
        json!({"face": [1, 2, 3], "body": "Part", "index": 3})
    );
    let cut = &host.calls[7].1;
    assert_eq!(cut["targets"], json!(["Part"]));
    assert_eq!(
        (&cut["operation"], &cut["direction"]),
        (&json!("cut"), &json!("negative"))
    );
    assert_eq!(cut["distance"], 0.5);
    // 余白 5 mm: 90 × 50 から半径 15 mm の円を除いた範囲。
    let field = reply["field_mm2"].as_f64().unwrap();
    assert!(
        (field - (4500. - std::f64::consts::PI * 225.)).abs() < 2.,
        "{field}"
    );
}

#[test]
fn raising_a_plate_builds_the_plate_then_joins_on_its_top() {
    let params = json!({"pattern": "asanoha", "size": 24, "operation": "raise", "area": "lines", "depth": 1});
    let (host, reply) = pattern(params);
    reply.unwrap();
    assert_eq!(host.count("solid.extrude"), 2);
    let top = host.calls.iter().rfind(|c| c.0 == "sketch.create").unwrap();
    assert_eq!(
        top.1["plane"],
        json!({"face": [0, 0, 3], "body": "Body1", "index": 7})
    );
    assert_eq!(host.calls.last().unwrap().1["operation"], "join");
}

#[test]
fn a_heavy_preview_shows_only_the_sketch() {
    let mut host = Recorder {
        preview: true,
        ..Recorder::default()
    };
    let params = json!({"pattern": "hexagon", "size": 5, "web": 1});
    let reply = run::pattern(&mut host, &params).unwrap();
    assert_eq!(
        (reply["preview"].as_str(), host.count("solid.extrude")),
        (Some("outline"), 0)
    );
    let (host, reply) = pattern(params);
    assert_eq!(
        (reply.unwrap().get("preview"), host.count("solid.extrude")),
        (None, 1)
    );
}

#[test]
fn a_preview_needs_no_file_permission_and_few_calls() {
    for (id, _) in Pattern::ALL {
        for size in [24, 7] {
            let mut host = Recorder {
                preview: true,
                ..Recorder::default()
            };
            let params = json!({"pattern": id, "size": size, "web": 1, "dot": size * 2 / 3});
            let reply =
                run::pattern(&mut host, &params).unwrap_or_else(|e| panic!("{id} {size}: {e:?}"));
            assert_eq!(host.count("sketch.insert_svg"), 0);
            assert!(host.calls.len() <= 250, "{id}: {}", host.calls.len());
            let solid = host.count("solid.extrude") == 1;
            assert_eq!(
                solid,
                reply.get("preview").is_none(),
                "{id} {size}: {reply}"
            );
            assert!(solid || size == 7, "{id}: {reply}");
        }
    }
}

#[test]
fn mistakes_name_the_field_to_fix() {
    let cases = [
        (json!({"pattern": "star"}), "pattern", "選べません"),
        (json!({"size": 1, "web": 0.2}), "size", "mm 以上"),
        (
            json!({"size": 4, "web": 0.5, "width": 200, "height": 200}),
            "size",
            "mm 以上",
        ),
        (json!({"size": 5, "web": 5}), "web", "太すぎ"),
        (json!({"margin": 40}), "margin", "余白"),
        (json!({"margin": "x"}), "margin", "数値"),
        (json!({"place": "face"}), "face", "面を"),
        (json!({"operation": "cut", "depth": 3}), "depth", "浅く"),
        (json!({"area": "lines"}), "area", "切り離され"),
        (
            json!({"pattern": "voronoi", "size": 70, "edge": "whole"}),
            "size",
            "丸ごと",
        ),
    ];
    for (params, field, text) in cases {
        let (host, reply) = pattern(params.clone());
        let error = reply.expect_err(&params.to_string());
        assert!(
            error.field == field && error.reason.contains(text),
            "{params}: {error:?}"
        );
        assert_eq!(host.count("solid.extrude"), 0);
    }
}

#[test]
fn the_size_a_refusal_suggests_works() {
    for (id, _) in Pattern::ALL {
        let mut params = json!({
            "pattern": id, "size": 0.6, "web": 0.1, "dot": 0.3, "dot_min": 0.2, "width": 60, "height": 40,
        });
        let mut made = false;
        for _ in 0..12 {
            let Err(error) = pattern(params.clone()).1 else {
                made = true;
                break;
            };
            assert_eq!(error.field, "size", "{id}: {error:?}");
            let number = error
                .reason
                .split("大きさを ")
                .nth(1)
                .and_then(|t| t.split(' ').next());
            let next: f64 = number
                .and_then(|t| t.parse().ok())
                .unwrap_or_else(|| panic!("{id}: {error:?}"));
            assert!(next > params["size"].as_f64().unwrap(), "{id}: {error:?}");
            params["size"] = json!(next);
        }
        assert!(made, "{id}: {params}");
    }
}

#[test]
fn a_user_graph_comes_from_text_or_a_folder() {
    let run = |params: Value| {
        let mut host = Recorder {
            files: vec![("模様.morph".into(), HEXAGON.into())],
            ..Recorder::default()
        };
        let reply = run::graph(&mut host, &params);
        (host, reply)
    };
    let (_, text) = run(json!({"json": HEXAGON}));
    let (_, file) = run(json!({"folder": "/work", "file": "模様"}));
    let (text, file) = (text.unwrap(), file.unwrap());
    assert_eq!(text["cells"], file["cells"]);
    assert_eq!(file["pattern"], "模様.morph");
    for (params, field) in [
        (json!({}), "file"),
        (json!({"file": "模様"}), "folder"),
        (json!({"folder": "/work", "file": "無い"}), "file"),
        (json!({"json": "{}"}), "json"),
    ] {
        assert_eq!(run(params).1.unwrap_err().field, field);
    }
}

#[test]
fn the_outside_of_a_user_graph_is_not_a_cell() {
    let mut graph: Value = serde_json::from_str(HEXAGON).unwrap();
    graph["graph"]["nodes"][0]["params"] = json!({"nx": 3, "ny": 2, "size": 6, "fill": 1});
    let mut host = Recorder::default();
    let reply = run::graph(&mut host, &json!({"json": graph.to_string()})).unwrap();
    assert_eq!(reply["cells"], 6);
}

#[test]
fn nested_shapes_leave_the_ring_between_them() {
    let circle = |id: u64, radius: f64| {
        json!({"id": id, "kind": "circle", "name": "円", "position": [0, 0],
               "params": {"radius": radius, "segments": 64}, "inputs": {}, "preview": false})
    };
    let graph = json!({"schema_version": 1, "name": "輪", "graph": {"nodes": [
        circle(0, 20.), circle(1, 12.),
        {"id": 2, "kind": "output", "name": "出力", "position": [0, 0], "params": {}, "inputs": {"geometry": 0}, "preview": true},
        {"id": 3, "kind": "output", "name": "出力", "position": [0, 0], "params": {}, "inputs": {"geometry": 1}, "preview": true},
    ], "next_id": 4}});
    let params = json!({"json": graph.to_string(), "role": "shapes", "operation": "cut"});
    let reply = run::graph(&mut Recorder::default(), &params).unwrap();
    let ring = std::f64::consts::PI * (400. - 144.);
    assert_eq!(
        (reply["cells"].as_u64(), reply["edges"].as_u64()),
        (Some(1), Some(2))
    );
    assert!((reply["area_mm2"].as_f64().unwrap() / ring - 1.).abs() < 1e-4);
    // 貫通では、中の円板が浮くので取り除く。
    let mut through = params.clone();
    through["operation"] = json!("through");
    let reply = run::graph(&mut Recorder::default(), &through).unwrap();
    assert_eq!(
        (reply["removed_islands"].as_u64(), reply["edges"].as_u64()),
        (Some(1), Some(1))
    );
}

#[test]
fn a_failing_node_is_named() {
    let mut value: Value = serde_json::from_str(HEXAGON).unwrap();
    value["graph"]["nodes"][0]["params"]["nx"] = json!(64);
    let mut graph = graph::read(value.to_string().as_bytes()).unwrap();
    graph.nodes[0].params.insert("nx".into(), 1e9);
    let error = graph::evaluate(&graph, &|| false).unwrap_err();
    assert!(!error.is_empty());
    assert!(graph::evaluate(&graph, &|| true).is_err());
}

#[test]
fn a_nodes3d_circle_is_a_true_circle() {
    let source = Pattern::Gradient.source();
    let graph = graph::read(source.as_bytes()).unwrap();
    let drawing = graph::evaluate(&graph, &|| false).unwrap();
    assert!(drawing.lines.len() > 100);
    assert!(drawing.lines.iter().all(|l| l.closed
        && area(&l.points) > 0.
        && matches!(fit(&l.points), Loop::Circle { .. })));
}
