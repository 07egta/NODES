//! Issue #1386: deterministic generated integration properties, with bounded shrinking.
//! This test target deliberately adds no production or development dependencies.
use nodes::curve_geometry::{self as cg, CurveGeometry, NurbsCurve};
use nodes::data_tree as dt;
use nodes::engine::Evaluator;
use nodes::math_nodes;
use nodes::mesh_fabrication as mesh;
use nodes::model::{DataType, Graph, Mesh, NodeKind, Tree, Value};
use nodes::multi_port::{PortEvaluator, PortProject, PortRef, X_PORT, Y_PORT, Z_PORT};
use nodes::persistence::{Project, decode_project};
use nodes::surface_kernel::{NurbsSurface, PlaneSurface, Surface};
use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};

type Case = [i32; 16];
type Check = Result<(), String>;
type Property = fn(&Case) -> Check;
const DEFAULT_SEED: u64 = 1386;
const DEFAULT_CASES: usize = 512;

fn require(condition: bool, label: &str) -> Check {
    if condition { Ok(()) } else { Err(label.into()) }
}

// SplitMix64, fixed integer arithmetic and explicit modulo, independent of OS/usize.
// Modulo bias is immaterial here: this is a bounded test distribution, not statistics.
fn generate(seed: u64) -> Case {
    let mut state = seed;
    std::array::from_fn(|_| {
        state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = state;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((z ^ (z >> 31)) % 2049) as i32 - 1024
    })
}

fn outcome(property: Property, case: &Case) -> Check {
    match catch_unwind(AssertUnwindSafe(|| property(case))) {
        Ok(result) => result,
        Err(payload) => {
            let detail = payload
                .downcast_ref::<String>()
                .map(String::as_str)
                .or_else(|| payload.downcast_ref::<&str>().copied())
                .unwrap_or("non-string panic");
            Err(format!("panic: {detail}"))
        }
    }
}

// Only accept a candidate reproducing the original failure signature. Each
// accepted edit strictly decreases the magnitude of one coordinate.
fn shrink(property: Property, mut case: Case, signature: &str) -> Case {
    for _ in 0..4 {
        let before = case;
        for i in 0..case.len() {
            loop {
                let current = case[i];
                if current == 0 {
                    break;
                }
                let mut candidate = case;
                candidate[i] = 0;
                if outcome(property, &candidate).err().as_deref() == Some(signature) {
                    case = candidate;
                    break;
                }
                candidate[i] = current / 2;
                if candidate[i] == 0
                    || outcome(property, &candidate).err().as_deref() != Some(signature)
                {
                    break;
                }
                case = candidate;
            }
        }
        if before == case {
            break;
        }
    }
    case
}

fn record(name: &str, seed: u64, case: &Case) -> String {
    let coordinates = case.map(|n| n.to_string()).join(" ");
    format!("{name} {seed} {coordinates}")
}

fn check_case(name: &str, seed: u64, case: Case, property: Property, dir: &Path) {
    if let Err(signature) = outcome(property, &case) {
        let reduced = shrink(property, case, &signature);
        // Append rather than overwrite: retain original and reduced inputs across reruns.
        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(dir.join(format!("{name}.failures.txt")))
            .expect("open persistent regression log");
        writeln!(file, "# {signature:?}").expect("record failure signature");
        writeln!(file, "{}", record(name, seed, &case)).expect("record original case");
        writeln!(file, "{}", record(name, seed, &reduced)).expect("record shrunk case");
        file.sync_all().expect("persist regression log");
        panic!(
            "{signature}; original={}; shrunk={}",
            record(name, seed, &case),
            record(name, seed, &reduced)
        );
    }
}

fn replay(name: &str, data: &str, property: Property, dir: &Path) -> usize {
    let mut count = 0;
    for line in data.lines().map(str::trim) {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut fields = line.split_whitespace();
        let suite = fields.next().expect("fixture suite");
        assert!(
            ["math", "curve", "surface", "mesh", "tree", "types", "ports"].contains(&suite),
            "unknown fixture suite {suite}"
        );
        let seed = fields.next().expect("fixture seed").parse().expect("u64");
        let case: Case = std::array::from_fn(|_| {
            let n: i32 = fields.next().expect("fixture field").parse().expect("i32");
            assert!((-1024..=1024).contains(&n), "fixture field outside domain");
            n
        });
        assert!(fields.next().is_none(), "extra fixture fields");
        if suite == name {
            check_case(name, seed, case, property, dir);
            count += 1;
        }
    }
    count
}

fn run(name: &str, property: Property) {
    let seed = std::env::var("NODES_PROPERTY_SEED").map_or(DEFAULT_SEED, |s| {
        s.parse::<u64>().expect("NODES_PROPERTY_SEED must be u64")
    });
    let cases = std::env::var("NODES_PROPERTY_CASES").map_or(DEFAULT_CASES, |s| {
        s.parse::<usize>()
            .expect("NODES_PROPERTY_CASES must be usize")
    });
    assert!((1..=100_000).contains(&cases), "case count outside budget");
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target/property-1386");
    fs::create_dir_all(&dir).expect("create property evidence directory");
    // A previous successful run must not mask a failure in the current run.
    let report_path = dir.join(format!("{name}.report.txt"));
    fs::write(
        &report_path,
        format!("suite={name} seed={seed} requested={cases} incomplete\n"),
    )
    .expect("reset run evidence");
    let mut fixed = replay(
        name,
        include_str!("fixtures/property_1386_cases.txt"),
        property,
        &dir,
    );
    if let Ok(path) = std::env::var("NODES_PROPERTY_REPLAY_FILE") {
        let data = fs::read_to_string(path).expect("read replay file");
        fixed += replay(name, &data, property, &dir);
    }
    for index in 0..cases {
        let case_seed = seed.wrapping_add(index as u64);
        check_case(name, case_seed, generate(case_seed), property, &dir);
    }
    let report = format!(
        "suite={name} seed={seed} generated={cases} replayed={fixed} passed={}\n",
        cases + fixed
    );
    fs::write(report_path, &report).expect("write evidence");
    print!("{report}");
}

fn near(actual: f64, expected: f64, scale: f64, label: &str) -> Check {
    require(
        actual.is_finite() && expected.is_finite() && (actual - expected).abs() <= 2e-11 * scale,
        label,
    )
}

fn near_point(actual: [f64; 3], expected: [f64; 3], scale: f64, label: &str) -> Check {
    for (a, b) in actual.into_iter().zip(expected) {
        near(a, b, scale, label)?;
    }
    Ok(())
}

fn xyz(c: &Case, start: usize) -> [f64; 3] {
    std::array::from_fn(|i| f64::from(c[start + i]))
}

fn parameter(x: i32) -> f64 {
    f64::from(x.rem_euclid(1025)) / 1024.
}

fn power(x: i32) -> f64 {
    2.0_f64.powi(x.rem_euclid(17) - 8)
}

fn math(c: &Case) -> Check {
    let a = xyz(c, 0);
    let b = xyz(c, 3);
    let values = [Value::Point(a), Value::Point(b)];
    let args = [&values[0], &values[1]];
    // Independent integer oracle: all products/sums are exactly representable.
    let [x, y, z, u, v, w] = std::array::from_fn(|i| i64::from(c[i]));
    let expected_dot = (x * u + y * v + z * w) as f64;
    let expected_cross = [y * w - z * v, z * u - x * w, x * v - y * u].map(|i| i as f64);
    let dot = math_nodes::run_item(NodeKind::DotProduct, &args, &|| false)?;
    require(dot == [Value::Number(expected_dot)], "integer dot")?;
    let cross = math_nodes::run_item(NodeKind::CrossProduct, &args, &|| false)?;
    require(cross == [Value::Point(expected_cross)], "integer cross")?;
    let squared = (x * x + y * y + z * z) as f64;
    near(cg::norm(a), squared.sqrt(), squared.sqrt(), "vector norm")?;
    let angle = math_nodes::run_item(NodeKind::VectorAngle, &args, &|| false);
    if a == [0.; 3] || b == [0.; 3] {
        require(angle.is_err(), "undefined zero-vector angle")?;
    } else {
        let sine = expected_cross.iter().map(|n| n * n).sum::<f64>().sqrt();
        let expected = sine.atan2(expected_dot);
        near(angle?[0].number()?, expected, 1., "vector angle")?;
    }
    // Previously fragile cancellation case: exact integer determinant -1,
    // with products near 1e18. Vary N rather than test just one example.
    let n = 1_000_000_000_i64 - i64::from(c[6].abs());
    let near_a = Value::Point([n as f64, (n - 1) as f64, 0.]);
    let near_b = Value::Point([(n - 1) as f64, (n - 2) as f64, 0.]);
    let near_args = [&near_a, &near_b];
    let dot = (n * (n - 1) + (n - 1) * (n - 2)) as f64;
    let expected = 1.0_f64.atan2(dot);
    let actual = math_nodes::run_item(NodeKind::VectorAngle, &near_args, &|| false)?[0].number()?;
    near(actual, expected, expected, "near-parallel angle")
}

fn curve(c: &Case) -> Check {
    let scale = power(c[10]);
    let [a, b, d] = [xyz(c, 0), xyz(c, 3), xyz(c, 6)].map(|p| p.map(|x| x * scale));
    let t = parameter(c[9]);
    let n = NurbsCurve::new(2, vec![a, b, d], vec![1.; 3], vec![0., 0., 0., 1., 1., 1.])?;
    let g = CurveGeometry::nurbs(n.clone());
    // Polynomial Bernstein basis, independent of the NURBS de Boor implementation.
    let expected =
        std::array::from_fn(|i| (1. - t).powi(2) * a[i] + 2. * t * (1. - t) * b[i] + t * t * d[i]);
    let tol_scale = 1024. * scale;
    near_point(g.point(t)?, expected, tol_scale, "Bezier point")?;
    near_point(
        g.reversed().point(1. - t)?,
        expected,
        tol_scale,
        "reversed curve",
    )?;
    near_point(
        n.insert_knot(0.5)?.point(t)?,
        expected,
        tol_scale,
        "inserted knot",
    )?;
    require(g.point(f64::NAN).is_err(), "nonfinite curve parameter")?;
    require(g.point(f64::INFINITY).is_err(), "infinite curve parameter")?;

    let delta = [scale, 2. * scale, 2. * scale];
    let end = std::array::from_fn(|i| a[i] + delta[i]);
    let line = CurveGeometry::nurbs(NurbsCurve::polyline(vec![a, end], false)?);
    near(
        line.length_table(&|| false)?.total(),
        3. * scale,
        scale,
        "line length",
    )
}

fn surface(c: &Case) -> Check {
    let w = power(c[0]);
    let d = power(c[1]);
    let u = parameter(c[2]);
    let v = parameter(c[3]);
    let expected = [w * (u - 0.5), d * (v - 0.5), 0.];
    let plane = PlaneSurface::xy(w, d)?;
    let n = NurbsSurface::bilinear(
        [-w / 2., -d / 2., 0.],
        [-w / 2., d / 2., 0.],
        [w / 2., -d / 2., 0.],
        [w / 2., d / 2., 0.],
    )?;
    let scale = w.max(d);
    near_point(plane.evaluate(u, v)?.point, expected, scale, "plane point")?;
    near_point(n.evaluate(u, v)?.point, expected, scale, "bilinear point")?;
    near_point(
        n.evaluate(u, v)?.normal()?,
        [0., 0., 1.],
        1.,
        "bilinear normal",
    )?;
    near_point(
        n.transposed()?.evaluate(v, u)?.point,
        expected,
        scale,
        "transposed surface",
    )?;
    near(plane.area(), w * d, w * d, "analytic plane area")?;
    near(
        Surface::nurbs(n).area(8, &|| false)?,
        w * d,
        w * d,
        "bilinear area",
    )?;
    require(plane.evaluate(f64::NAN, v).is_err(), "nonfinite UV")?;
    require(PlaneSurface::xy(0., d).is_err(), "zero-width plane")?;
    require(
        PlaneSurface::new([0.; 3], [w, 0., 0.], [d, 0., 0.]).is_err(),
        "collinear plane axes",
    )
}

fn mesh_property(c: &Case) -> Check {
    let origin = xyz(c, 0).map(|x| x * 65_536.);
    let a = power(c[3]);
    let b = power(c[4]);
    let d = power(c[5]);
    let mut m = Mesh {
        vertices: vec![
            origin,
            [origin[0] + a, origin[1], origin[2]],
            [origin[0], origin[1] + b, origin[2]],
            [origin[0], origin[1], origin[2] + d],
        ],
        triangles: vec![[0, 2, 1], [0, 1, 3], [0, 3, 2], [1, 2, 3]],
    };
    let volume = a * b * d / 6.;
    let area =
        (a * b + a * d + b * d + ((a * b).powi(2) + (a * d).powi(2) + (b * d).powi(2)).sqrt()) / 2.;
    require(
        mesh::audit(&m, &|| false)?.closed_oriented(),
        "tetrahedron topology",
    )?;
    near(
        mesh::signed_volume(&m, &|| false)?,
        volume,
        volume,
        "tetrahedron volume",
    )?;
    near(
        mesh::area_center(&m, &|| false)?.0,
        area,
        area,
        "tetrahedron area",
    )?;
    for face in &mut m.triangles {
        face.swap(1, 2);
    }
    near(
        mesh::signed_volume(&m, &|| false)?,
        -volume,
        volume,
        "reversed winding",
    )?;
    let _ = m.triangles.pop();
    require(
        mesh::audit(&m, &|| false)?.boundary_edges == 3,
        "open boundary",
    )?;
    require(
        mesh::signed_volume(&m, &|| false).is_err(),
        "open volume refused",
    )?;
    m.triangles[0][0] = u32::MAX;
    require(mesh::audit(&m, &|| false).is_err(), "invalid mesh index")
}

fn numbers(data: &[i32]) -> Vec<Value> {
    data.iter().map(|&n| Value::Number(f64::from(n))).collect()
}

fn tree_property(c: &Case) -> Check {
    let n = c[0].rem_euclid(5) as usize;
    let m = c[1].rem_euclid(5) as usize;
    let path = c[2].rem_euclid(32) as u32;
    let left = Tree {
        branches: BTreeMap::from([
            (vec![path], numbers(&c[4..4 + n])),
            (vec![path, 0], vec![]),
            (vec![path + 1, 2], numbers(&c[8..12])),
        ]),
    };
    let right = Tree {
        branches: BTreeMap::from([
            (vec![path], numbers(&c[12..12 + m])),
            (vec![path, 0], numbers(&c[3..4])),
            (vec![path + 3], vec![]),
        ]),
    };
    let mut expected = left.clone();
    for (path, values) in &right.branches {
        expected
            .branches
            .entry(path.clone())
            .or_default()
            .extend(values.iter().cloned());
    }
    let merged = dt::merge(&[left.clone(), right])?;
    // Independent ordinal oracle: the larger merged tree determines the paths;
    // the shorter tree repeats its final branch, including empty lists.
    let inputs = [left, merged.clone()];
    let left_lists: Vec<_> = inputs[0].branches.values().map(Vec::as_slice).collect();
    let rows = dt::match_branches(&inputs)?;
    require(
        rows.len() == merged.branches.len(),
        "branch match cardinality",
    )?;
    for (i, (row, (path, values))) in rows.iter().zip(&merged.branches).enumerate() {
        require(&row.path == path, "branch match path")?;
        let expected_left = left_lists[i.min(left_lists.len() - 1)];
        require(
            row.lists == [expected_left, values.as_slice()],
            "ordinal branch match",
        )?;
    }
    require(merged == expected, "ordered sparse merge")?;
    let flat = dt::flatten(&merged)?;
    let stream: Vec<Value> = expected.branches.values().flatten().cloned().collect();
    require(
        flat.branches == BTreeMap::from([(vec![0], stream)]),
        "flatten stream",
    )?;
    require(
        dt::unflatten(&flat, &merged)? == merged,
        "unflatten sparse guide",
    )?;
    require(
        dt::reverse(&dt::reverse(&merged)?)? == merged,
        "reverse involution",
    )?;

    // Real graph and tagged save/reopen; branch IDs and empty siblings must survive.
    let mut graph = Graph::default();
    let id = graph.add(NodeKind::Number, [0.; 2])?;
    graph.bake_node(id, &merged)?;
    let doc = PortProject::from_legacy(Project::new("generated sparse tree", graph))?;
    let bytes = doc.encode()?;
    let loaded = PortProject::decode(&bytes)?;
    require(loaded.encode()? == bytes, "tree save bytes")?;
    let result = Evaluator::default().evaluate(&loaded.project.graph, &|| false);
    require(
        result.outputs[&id].as_ref().map_err(Clone::clone)? == &merged,
        "saved tree",
    )
}

fn types(c: &Case) -> Check {
    let normal = f64::from(c[0]) * power(c[1]);
    let value = if c[0] == 0 { -0.0 } else { normal };
    let number = Value::Number(value);
    require(number.kind() == DataType::Number, "number kind")?;
    require(
        number.number()?.to_bits() == value.to_bits(),
        "finite scalar bits",
    )?;
    for invalid in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        require(Value::Number(invalid).number().is_err(), "nonfinite scalar")?;
    }
    for finite in [0., -0., f64::from_bits(1), -f64::from_bits(1), f64::MAX] {
        require(
            Value::Number(finite).number()?.to_bits() == finite.to_bits(),
            "finite boundary scalar bits",
        )?;
    }
    let point = Value::Point(xyz(c, 2));
    require(point.kind() == DataType::Point, "point kind")?;
    require(point.number().is_err(), "point is not scalar")?;
    let mut graph = Graph::default();
    let source = graph.add(NodeKind::Number, [0.; 2])?;
    let wrong = graph.add(NodeKind::Point, [0.; 2])?;
    let sink = graph.add(NodeKind::Add, [0.; 2])?;
    graph
        .node_mut(source)
        .unwrap()
        .params
        .insert("value".into(), value);
    graph.connect(source, sink, "a")?;
    require(
        graph.connect(wrong, sink, "a").is_err(),
        "invalid wire type",
    )?;
    require(
        graph.node(sink).unwrap().inputs["a"] == source,
        "failed wire is atomic",
    )?;
    let project = Project::new("finite scalar roundtrip", graph);
    let bytes = serde_json::to_vec(&project).map_err(|e| e.to_string())?;
    let reopened = decode_project(&bytes)?;
    let got = reopened.graph.node(source).unwrap().params["value"];
    require(got.to_bits() == value.to_bits(), "persisted scalar bits")
}

fn read_port(result: &nodes::multi_port::PortEvaluation, port: PortRef) -> Result<f64, String> {
    let tree = result.outputs.get(&port).ok_or("missing requested port")?;
    let tree = tree.as_ref().map_err(Clone::clone)?;
    require(tree.item_count() == 1, "scalar port cardinality")?;
    tree.branches.values().flatten().next().unwrap().number()
}

fn ports(c: &Case) -> Check {
    let values = xyz(c, 0);
    let edited = xyz(c, 3);
    let mut g = Graph::default();
    let vector = g.add(NodeKind::ConstructVector, [0.; 2])?;
    g.node_mut(vector).unwrap().params.extend(
        ["x", "y", "z"]
            .into_iter()
            .zip(values)
            .map(|(key, value)| (key.into(), value)),
    );
    let mut doc = PortProject::from_legacy(Project::new("generated ports", g))?;
    let axes = [X_PORT, Y_PORT, Z_PORT].map(|port| PortRef { node: vector, port });
    let request = [axes[2], axes[0], axes[2], axes[1]];
    let mut evaluator = PortEvaluator::default();
    let first = evaluator.evaluate_safe(&doc, &request, &|| false)?;
    for (port, expected) in axes.into_iter().zip(values) {
        require(
            read_port(&first, port)? == expected,
            "independent initial axis",
        )?;
    }
    doc.project.graph.node_mut(vector).unwrap().params.extend(
        ["x", "y", "z"]
            .into_iter()
            .zip(edited)
            .map(|(key, value)| (key.into(), value)),
    );
    let bytes = doc.encode()?;
    let loaded = PortProject::decode(&bytes)?;
    require(loaded.encode()? == bytes, "multiport save bytes")?;
    let reused = evaluator.evaluate_safe(&loaded, &axes, &|| false)?;
    let fresh = PortEvaluator::default().evaluate_safe(&loaded, &request, &|| false)?;
    for (port, expected) in axes.into_iter().zip(edited) {
        require(read_port(&reused, port)? == expected, "edited cached axis")?;
        require(read_port(&fresh, port)? == expected, "edited fresh axis")?;
    }
    Ok(())
}

#[test]
fn generated_math() {
    run("math", math);
}

#[test]
fn generated_curves() {
    run("curve", curve);
}

#[test]
fn generated_surfaces() {
    run("surface", surface);
}

#[test]
fn generated_meshes() {
    run("mesh", mesh_property);
}

#[test]
fn generated_data_trees() {
    run("tree", tree_property);
}

#[test]
fn generated_type_boundaries() {
    run("types", types);
}

#[test]
fn generated_multiple_outputs() {
    run("ports", ports);
}

#[test]
fn harness_is_reproducible_and_shrinks_without_changing_failure_class() {
    fn synthetic(c: &Case) -> Check {
        require(c[0] == 0, "first coordinate")
    }
    let original = [64; 16];
    let reduced = shrink(synthetic, original, "first coordinate");
    assert_eq!(reduced, [1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
    assert_eq!(generate(1386), generate(1386));
    assert_ne!(generate(1386), generate(1387));
}
