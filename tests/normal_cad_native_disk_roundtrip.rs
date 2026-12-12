//! Graph-free, mixed-geometry native document disk round-trip acceptance.
//! Dependency: #1134 (independent CAD objects) and #1471 (saved layer styles).
//! No Bake, graph evaluation, viewport, schema or geometry implementation changes.
use nodes::cad_scene::{
    CadLayerStyle, CadLineType, CadMetadata, CadObjectPresentation, EffectiveCadPresentation,
    IDENTITY_TRANSFORM, ObjectId, Transform,
};
use nodes::curve_geometry::CurveGeometry;
use nodes::kernel_bridge;
use nodes::model::{Graph, Mesh, Value};
use nodes::persistence::{self, Project};
use nodes::subd::Cage;
use nodes::surface_kernel::{ExactSurface, Surface, SurfaceValue};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

const NAMES: [&str; 6] = ["同名部品", "同名部品", "曲面", "立体", "三角網", ""];
const LAYERS: [&str; 6] = [
    "製品/外装",
    "製品/外装別",
    "製品/外装",
    "製品/機構",
    "製品/機構",
    "別製品/外装",
];
const COLORS: [[u8; 4]; 6] = [
    [1, 2, 3, 0],
    [4, 5, 6, 1],
    [7, 8, 9, 64],
    [10, 11, 12, 128],
    [13, 14, 15, 254],
    [16, 17, 18, 255],
];
const LAYER_A_COLOR: [u8; 4] = [31, 41, 59, 26];
const LAYER_B_COLOR: [u8; 4] = [53, 58, 97, 93];

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path =
            std::env::temp_dir().join(format!("nodes-direct-cad-{}-{nonce}", std::process::id()));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn metadata(index: usize) -> CadMetadata {
    let attributes = if index == 5 {
        BTreeMap::new()
    } else {
        BTreeMap::from([
            ("部品番号".into(), format!("A-{index}")),
            ("note".into(), "引用符 \" と改行\n日本語".into()),
            ("empty".into(), String::new()),
        ])
    };
    CadMetadata {
        name: NAMES[index].into(),
        layer: LAYERS[index].into(),
        color: COLORS[index],
        attributes,
    }
}

fn presentation(index: usize) -> CadObjectPresentation {
    let mut p = CadObjectPresentation::default();
    match index {
        0 => p.use_layer_color = true,
        2 => p.line_type = Some(CadLineType::DashDot),
        3 => {
            p.use_layer_color = true;
            p.locked = true;
        }
        4 => p.visible = false,
        _ => {}
    }
    p
}

fn expected_effective(index: usize) -> EffectiveCadPresentation {
    // Independent expectations; do not derive from restored layer settings.
    let (visible, locked, color, line_type) = match index {
        0 => (false, true, LAYER_A_COLOR, CadLineType::Dashed),
        1 => (true, false, COLORS[1], CadLineType::Solid),
        2 => (false, true, COLORS[2], CadLineType::DashDot),
        3 => (true, true, LAYER_B_COLOR, CadLineType::Dotted),
        4 => (false, false, COLORS[4], CadLineType::Dotted),
        5 => (true, false, COLORS[5], CadLineType::Solid),
        _ => unreachable!(),
    };
    EffectiveCadPresentation {
        visible,
        locked,
        color,
        line_type,
    }
}

fn layer_styles() -> [(&'static str, CadLayerStyle); 3] {
    [
        (
            "製品/外装",
            CadLayerStyle {
                visible: false,
                locked: true,
                color: Some(LAYER_A_COLOR),
                line_type: Some(CadLineType::Dashed),
            },
        ),
        (
            "製品/機構",
            CadLayerStyle {
                color: Some(LAYER_B_COLOR),
                line_type: Some(CadLineType::Dotted),
                ..Default::default()
            },
        ),
        ("製品/空", CadLayerStyle::default()),
    ]
}

fn expected_transform(index: usize) -> Transform {
    let mut transform = IDENTITY_TRANSFORM;
    if index == 0 {
        transform[0][3] = 11.;
        transform[1][3] = -8.;
        transform[2][3] = 2.;
    }
    transform
}

fn shapes() -> [Value; 6] {
    let circle = CurveGeometry::circle([2., -3., 4.], [0., 0., 1.], 2.5).unwrap();
    let curve = kernel_bridge::curve_value(circle, &|| false).unwrap();
    let surface = Surface::from_exact_form(ExactSurface::Nurbs {
        nu: 2,
        nv: 2,
        pu: 1,
        pv: 1,
        ku: vec![0., 0., 1., 1.],
        kv: vec![0., 0., 1., 1.],
        points: vec![[0., 0., 0.], [0., 3., 0.], [2., 0., 1.], [2., 3., 4.]],
        weights: vec![1., 2., 3., 1.],
    })
    .unwrap();
    let body = kernel_bridge::box_solid(3., 5., 7., &|| false).unwrap();
    let base = Cage::box_cage(2., 4., 6., &|| false).unwrap();
    let face = &base.faces()[0];
    let hard = (face[0].min(face[1]), face[0].max(face[1]));
    let soft = (face[1].min(face[2]), face[1].max(face[2]));
    let cage = Cage::from_stored(
        base.vertices().to_vec(),
        base.faces().to_vec(),
        BTreeSet::from([hard]),
        BTreeMap::from([(soft, 1.5)]),
        &|| false,
    )
    .unwrap();
    [
        Value::Point([1., -2., 3.]),
        Value::Curve(Arc::new(curve)),
        Value::Surface(Arc::new(SurfaceValue::new(surface, &|| false).unwrap())),
        Value::Brep(Arc::new(body)),
        Value::Mesh(Arc::new(Mesh {
            vertices: vec![[1., 2., 3.], [4., 2., 3.], [1., 6., 3.], [4., 6., 5.]],
            triangles: vec![[0, 1, 2], [2, 1, 3]],
        })),
        Value::Cage(Arc::new(cage)),
    ]
}

fn assert_geometry(actual: &Value, expected: &Value) {
    assert_eq!(actual.kind(), expected.kind());
    match (actual, expected) {
        (Value::Curve(a), Value::Curve(b)) => {
            assert!(a.geometry.is_some());
            assert_eq!(a.geometry, b.geometry);
        }
        (Value::Surface(a), Value::Surface(b)) => {
            assert_eq!(
                a.geometry().exact_form().unwrap(),
                b.geometry().exact_form().unwrap()
            );
        }
        (Value::Brep(a), Value::Brep(b)) => {
            assert!(!a.body().is_mesh());
            assert!(a.native_is_closed());
            assert_eq!(a.face_count(), 6);
            assert_eq!(a.edge_count(), b.edge_count());
            assert!((a.volume().unwrap() - 105.).abs() < 1e-6);
            assert!((a.volume().unwrap() - b.volume().unwrap()).abs() < 1e-6);
        }
        (Value::Cage(a), Value::Cage(b)) => {
            assert_eq!(a.vertices(), b.vertices());
            assert_eq!(a.faces(), b.faces());
            assert_eq!(a.creases(), b.creases());
            assert_eq!(a.semi_sharp_edges(), b.semi_sharp_edges());
        }
        (a, b) => assert_eq!(a, b),
    }
}

fn assert_scene(project: &Project, ids: &[ObjectId], expected: &[Value; 6]) {
    assert_eq!(project.name, "通常CAD 往復");
    assert!(project.graph.nodes.is_empty());
    assert!(project.cad_scene.references().is_empty());
    assert_eq!(project.cad_scene.objects().len(), expected.len());
    assert_eq!(
        ids.iter().copied().collect::<BTreeSet<_>>().len(),
        expected.len()
    );
    let paths: BTreeSet<String> = [
        "製品",
        "製品/外装",
        "製品/外装別",
        "製品/機構",
        "製品/空",
        "別製品",
        "別製品/外装",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect();
    assert_eq!(project.cad_scene.cad_layer_paths(), paths);
    for (path, style) in layer_styles() {
        assert_eq!(project.cad_scene.cad_layer_style(path), Some(&style));
    }
    assert!(project.cad_scene.cad_layer_style("製品/外装別").is_none());
    for (index, (&id, value)) in ids.iter().zip(expected).enumerate() {
        let object = project
            .cad_scene
            .get(id)
            .expect("missing direct CAD object");
        assert_eq!(object.id(), id);
        assert!(object.source().is_none());
        assert_eq!(object.metadata(), &metadata(index), "object {index}");
        assert_eq!(object.presentation(), &presentation(index));
        assert_eq!(object.transform(), expected_transform(index));
        assert_eq!(object.revision(), if index == 0 { 1 } else { 0 });
        assert_eq!(
            project.cad_scene.cad_effective_presentation(id),
            Some(expected_effective(index))
        );
        let actual = object.local_value(&|| false).unwrap();
        assert_geometry(&actual, value);
        let world = object.world_value(&|| false).unwrap();
        if index == 0 {
            assert_eq!(world, Value::Point([12., -10., 5.]));
        } else {
            assert_geometry(&world, value);
        }
    }
}

#[test]
fn mixed_direct_cad_document_survives_two_real_file_round_trips() {
    let scratch = Scratch::new();
    let first = scratch.0.join("通常 CAD 作品.morph");
    let second = scratch.0.join("再保存 作品.morph");
    let expected = shapes();
    let mut project = Project::new("通常CAD 往復", Graph::default());
    let mut ids = Vec::new();
    // Direct insertion only, not a fixed graph node or a Bake snapshot.
    for (index, shape) in expected.iter().enumerate() {
        let id = project
            .cad_insert(shape, metadata(index), &|| false)
            .unwrap();
        if index == 0 {
            project
                .cad_set_transform(id, expected_transform(index), &|| false)
                .unwrap();
        }
        project
            .cad_set_object_properties(id, metadata(index), presentation(index))
            .unwrap();
        ids.push(id);
    }
    for (path, style) in layer_styles() {
        project.cad_set_layer_style(path, style).unwrap();
    }
    assert_scene(&project, &ids, &expected);
    persistence::save(&first, &project).unwrap();
    let first_bytes = fs::read(&first).unwrap();
    drop(project);

    let restored = persistence::load(&first).unwrap();
    assert_scene(&restored, &ids, &expected);
    persistence::save(&second, &restored).unwrap();
    drop(restored);

    let restored = persistence::load(&second).unwrap();
    assert_scene(&restored, &ids, &expected);
    assert_eq!(fs::read(&first).unwrap(), first_bytes);
}
