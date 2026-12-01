use nodes::engine::Evaluator;
use nodes::model::{Graph, NodeKind};
use nodes::persistence::{self, Project};

#[test]
fn saved_normal_pdf_tail_does_not_underflow_before_scaling() {
    let mut graph = Graph::default();
    let pdf = graph.add(NodeKind::NormalPdf, [0., 0.]).unwrap();
    let folder = std::env::temp_dir().join(format!("nodes-normal-pdf-{}", std::process::id()));
    std::fs::create_dir(&folder).unwrap();
    let path = folder.join("正規分布の裾.morph");
    // Oracle: 100-digit independent Decimal evaluation from the exact stored f64 inputs.
    let mut failures = Vec::new();
    let cases: [(f64, f64, f64); 4] = [
        (3.865e-11, 1e-12, 1.66523572476e-313),
        (-3.865e-11, 1e-12, 1.66523572476e-313),
        (0., 1., 0.398_942_280_401_432_7),
        (40., 1., 0.),
    ];
    for (x, sigma, expected) in cases {
        let params = &mut graph.node_mut(pdf).unwrap().params;
        params.insert("x".into(), x);
        params.insert("sigma".into(), sigma);
        persistence::save(&path, &Project::new("正規分布の裾", graph.clone())).unwrap();
        let project = persistence::load(&path).unwrap();
        let actual = Evaluator::default()
            .evaluate(&project.graph, &|| false)
            .outputs[&pdf]
            .as_ref()
            .unwrap()
            .branches[&vec![0]][0]
            .number()
            .unwrap();
        let tolerance = if expected.is_subnormal() {
            f64::from_bits(4)
        } else {
            expected * 2.0 * f64::EPSILON
        };
        if (actual - expected).abs() > tolerance {
            failures.push((x, sigma, expected, actual));
        }
    }
    std::fs::remove_dir_all(folder).unwrap();
    assert!(failures.is_empty(), "{failures:?}");
}
