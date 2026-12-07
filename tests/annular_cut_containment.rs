//! Application-level regression, independent from the kernel's package tests.
use nodes::{
    engine::Evaluator,
    model::Value,
    persistence::{Project, decode_project},
};
use serde_json::{Value as Json, json};

fn node(id: u64, kind: &str, params: Json, inputs: Json) -> Json {
    json!({"id":id,"kind":kind,"name":kind,"position":[id*180,0],
        "params":params,"inputs":inputs,"preview":true})
}

fn annular_project(x: f64, angle: f64, delta: f64) -> Project {
    let d = 0.25 + delta;
    let stock = if x == 0. { 0 } else { 4 };
    let nodes = [
        node(
            0,
            "exact_cylinder",
            json!({"radius":10.,"height":12.}),
            json!({}),
        ),
        node(
            1,
            "exact_cylinder",
            json!({"radius":9.75,"height":16.}),
            json!({}),
        ),
        node(
            2,
            "exact_move",
            json!({"x":x+d*angle.cos(),"y":d*angle.sin(),"z":-2.}),
            json!({"brep":1}),
        ),
        node(
            3,
            "exact_difference",
            json!({}),
            json!({"brep":stock,"other":2}),
        ),
        node(4, "exact_move", json!({"x":x}), json!({"brep":0})),
        node(5, "exact_brep_vertices", json!({}), json!({"brep":3})),
        node(6, "exact_volume", json!({}), json!({"brep":3})),
    ];
    let bytes = serde_json::to_vec(
        &json!({"schema_version":1,"name":"Native cut containment","graph":{"next_id":7,"nodes":nodes}}),
    )
    .unwrap();
    decode_project(&bytes).unwrap()
}

fn observation(
    project: &Project,
    x: f64,
    phase: f64,
) -> Result<(usize, Vec<[f64; 3]>, f64), String> {
    let result = Evaluator::default().evaluate(&project.graph, &|| false);
    let cut = result.outputs[&3].as_ref().map_err(Clone::clone)?;
    let Some(Value::Brep(body)) = cut.branches.values().flatten().next() else {
        return Err("expected one native B-rep".to_owned());
    };
    assert!(
        body.is_closed(),
        "successful result must have a closed display mesh"
    );
    assert!(
        body.native_is_closed(),
        "successful result must have closed native shells"
    );
    let verts = result.outputs[&5].as_ref().map_err(Clone::clone)?;
    let mut points = Vec::new();
    let max_radius_sq = (10. + 2_f64.powi(-30)).powi(2);
    for value in verts.branches.values().flatten() {
        let Value::Point(p) = value else {
            panic!("expected a native B-rep vertex");
        };
        let q = (p[0] - x).powi(2) + p[1].powi(2);
        assert!(
            q <= max_radius_sq,
            "outside stock at x={x} phase={phase}: {p:?}, r²={q}"
        );
        points.push(*p);
    }
    assert!(
        !points.is_empty(),
        "an unspecified empty Cut is not success here"
    );
    points.sort_by(|a, b| {
        a[0].total_cmp(&b[0])
            .then_with(|| a[1].total_cmp(&b[1]))
            .then_with(|| a[2].total_cmp(&b[2]))
    });
    let measure = result.outputs[&6].as_ref().map_err(Clone::clone)?;
    let volume = measure
        .branches
        .values()
        .flatten()
        .next()
        .unwrap()
        .number()
        .unwrap();
    // In this weak-penetration geometry the deviation from full containment
    // is tiny. This is a coarse material guard, not tolerance certification.
    let near_contained = std::f64::consts::PI * (100. - 9.75_f64.powi(2)) * 12.;
    assert!(
        (volume - near_contained).abs() < 2.,
        "material guard: {volume} mm³"
    );
    Ok((body.face_count(), points, volume))
}

#[test]
fn annular_near_contact_cut_keeps_native_endpoints_inside_or_refuses_with_cause() {
    for x in [0., 65536.] {
        for phase in [0., 0.37, 0.6131] {
            let model = annular_project(x, phase, 2_f64.powi(-18));
            let bytes = serde_json::to_vec(&model).unwrap();
            let reopened = decode_project(&bytes).unwrap();
            let before = observation(&model, x, phase);
            let after = observation(&reopened, x, phase);
            match (before, after) {
                (Ok((nf, a, av)), Ok((mf, b, bv))) => {
                    assert_eq!(nf, mf);
                    assert_eq!(a, b);
                    assert_eq!(av.to_bits(), bv.to_bits());
                }
                (Err(a), Err(b)) => {
                    assert!(
                        a.contains("元の立体の外側") && b.contains("元の立体の外側"),
                        "unexplained refusal at x={x} angle={phase}: {a} / {b}"
                    );
                }
                (a, b) => panic!("Cut outcome changed when reopened: {a:?} => {b:?}"),
            }
        }
    }
}
