//! Translating a native solid must not discard a checked Boolean preview.
use nodes::{
    engine::Evaluator,
    model::{Mesh, Value},
    persistence::decode_project,
};
use serde_json::{Value as Json, json};

fn node(id: u64, kind: &str, params: Json, inputs: Json) -> Json {
    json!({"id":id,"kind":kind,"name":kind,"position":[id*180,0],
        "params":params,"inputs":inputs,"preview":true})
}

#[test]
fn near_tangent_cut_preview_stays_closed_after_exact_recentering() {
    let nodes = [
        node(
            0,
            "exact_cylinder",
            json!({"radius":10.,"height":12.}),
            json!({}),
        ),
        node(1, "exact_move", json!({"x":65536.}), json!({"brep":0})),
        node(
            2,
            "exact_cylinder",
            json!({"radius":9.75,"height":16.}),
            json!({}),
        ),
        node(
            3,
            "exact_move",
            json!({"x":65536.2044701682,"y":0.14385359806325915,"z":-2.}),
            json!({"brep":2}),
        ),
        node(
            4,
            "exact_difference",
            json!({}),
            json!({"brep":1,"other":3}),
        ),
        node(5, "exact_move", json!({"x":-65536.}), json!({"brep":4})),
    ];
    let mut encoded = serde_json::to_vec(
        &json!({"schema_version":1,"name":"Display mesh after recentering","graph":{"next_id":6,"nodes":nodes}}),
    )
    .unwrap();
    let mut first: Option<Mesh> = None;
    for _ in 0..2 {
        let project = decode_project(&encoded).unwrap();
        let result = Evaluator::default().evaluate(&project.graph, &|| false);
        let get = |id| {
            let output = result.outputs[&id].as_ref().unwrap();
            let Some(Value::Brep(body)) = output.branches.values().flatten().next() else {
                panic!("expected native body at node {id}");
            };
            body
        };
        let original = get(4);
        let moved = get(5);
        assert!(original.native_is_closed() && original.is_closed());
        assert!(moved.native_is_closed() && moved.is_closed());
        assert_eq!(moved.face_count(), original.face_count());
        let preview = moved.preview().as_ref();
        assert_eq!(preview.triangles, original.preview().triangles);
        assert_eq!(preview.vertices.len(), original.preview().vertices.len());
        for (&p, &q) in original.preview().vertices.iter().zip(&preview.vertices) {
            assert_eq!(q, [p[0] - 65536., p[1], p[2]]);
        }
        if let Some(previous) = &first {
            assert_eq!(preview, previous);
        } else {
            first = Some(preview.clone());
        }
        encoded = serde_json::to_vec(&project).unwrap();
    }
}
