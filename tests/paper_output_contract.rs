//! Writer-input contract only: main has no SVG/DXF file writer.
//! Root integration test so the existing Check workflow includes this fixture.
use serde::Deserialize;
use solidcraft_geom::drawing_view::{NamedView, ViewFrame};
use solidcraft_geom::paper::{Group, Item, Scene};
use solidcraft_geom::{Vec2, Vec3};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Fixture {
    centre: Vec2,
    position_mm: Vec2,
    point_model: Vec3,
    layers: Vec<String>,
    model_groups: Vec<Group>,
    cases: Vec<Case>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Case {
    scale: String,
    point_paper: Vec2,
    expected_scene: Scene,
    midpoints: Vec<Sample>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Sample {
    group: usize,
    item: usize,
    point: Vec2,
}

fn close(actual: Vec2, expected: Vec2, scale: &str) {
    assert!(
        actual.dist(expected) <= 1e-9,
        "{scale}: actual {actual:?}, expected {expected:?}"
    );
}

#[test]
fn projected_strokes_reach_the_prepared_paper_boundary_without_geometry_loss() {
    let fixture: Fixture =
        serde_json::from_str(include_str!("fixtures/paper_output_contract/planar.json")).unwrap();
    assert_eq!(fixture.cases.len(), 3);
    for case in &fixture.cases {
        let frame = ViewFrame::new(
            NamedView::Top.basis(),
            case.scale.parse().unwrap(),
            fixture.centre,
            fixture.position_mm,
        )
        .unwrap();
        // A projected point is supported, but paper::Item has no point primitive.
        close(
            frame.to_paper(fixture.point_model),
            case.point_paper,
            &case.scale,
        );
        let mut scene = Scene {
            size_mm: Vec2::new(210.0, 297.0),
            groups: fixture.model_groups.clone(),
        };
        for group in &mut scene.groups {
            for item in &mut group.items {
                let Item::Stroke { path, .. } = item else {
                    panic!("fixture is restricted to strokes");
                };
                for piece in path {
                    *piece = frame.seg_to_paper(piece);
                }
            }
        }
        // Independent literal expectations include control points, arc radii and
        // sweep, weights, degrees, item order, closure and unscaled paper widths.
        assert_eq!(scene, case.expected_scene, "{}", case.scale);
        let encoded = serde_json::to_string(&scene).unwrap();
        let restored: Scene = serde_json::from_str(&encoded).unwrap();
        assert_eq!(restored, case.expected_scene, "{}", case.scale);
        let prepared = restored.prepare().unwrap();
        assert_eq!(prepared.size_mm(), case.expected_scene.size_mm);
        assert_eq!(prepared.groups(), case.expected_scene.groups.as_slice());
        assert_eq!(prepared.groups().len(), fixture.layers.len());
        for (group, layer) in prepared.groups().iter().zip(&fixture.layers) {
            assert_eq!(group.kind.layer(), layer.as_str());
        }
        // Check interior geometry as well as the stored curve parameters.
        for sample in &case.midpoints {
            let Item::Stroke { path, .. } = &prepared.groups()[sample.group].items[sample.item]
            else {
                panic!("midpoint must refer to a stroke");
            };
            assert_eq!(path.len(), 1);
            close(path[0].point_at(0.5), sample.point, &case.scale);
        }
    }
}
