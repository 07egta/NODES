//! Real editable-example workflows: change a fixed design parameter, save to disk,
//! reload, evaluate with a fresh cache, and edit again. No invalid sample is skipped.
//! STL checks preserve triangle count and bounds within f32/1e-6 mm welding error;
//! they are interchange regressions, not evidence of successful physical printing.
use nodes::{
    engine::{Evaluation, Evaluator},
    graph_api, import,
    model::{DataType, Mesh, NodeId, Tree, Value},
    persistence::{self, Project},
};
use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::{SystemTime, UNIX_EPOCH},
};

#[derive(Clone, Copy)]
struct Fixture {
    path: &'static str,
    edit_node: NodeId,
    parameter: &'static str,
    value: f64,
    terminal: NodeId,
    output_kind: DataType,
    stl_roundtrip: bool,
}

// Each edit changes a design dimension or field, not node position or preview detail.
// Output-only examples use Output; analysis examples explicitly select a terminal
// point/curve/numeric result. A terminal is checked to have no downstream consumers.
macro_rules! example_cases {
    ($(($test:ident, $path:literal, $node:literal, $key:literal, $value:expr,
        $output:literal, $kind:ident, $stl:literal)),+ $(,)?) => {
        const FIXTURES: &[Fixture] = &[$(Fixture {
            path: $path, edit_node: $node, parameter: $key, value: $value,
            terminal: $output, output_kind: DataType::$kind, stl_roundtrip: $stl,
        }),+];
        $(#[test]
        fn $test() {
            verify_edit_workflow(Fixture {
                path: $path, edit_node: $node, parameter: $key, value: $value,
                terminal: $output, output_kind: DataType::$kind, stl_roundtrip: $stl,
            });
        })+
    }
}

example_cases! {
    (goals_gridshell, "goals/gridshell.morph", 4, "z", -12.0, 9, Mesh, false),
    (goals_facade, "goals/facade.morph", 3, "dz", 4.0, 7, Curve, false),
    (goals_sphere_packing, "goals/sphere-packing.morph", 1, "radius", 4.5, 11, Mesh, false),
    (goals_folded_plate, "goals/folded-plate.morph", 5, "angle", 90.0, 10, Mesh, false),
    (goals_tensile_shade, "goals/tensile-shade.morph", 4, "z", -0.2, 9, Mesh, false),
    (beginner_proportional_display_stand, "beginner/proportional-display-stand.morph", 0, "value", 60.0, 3, Mesh, true),
    (beginner_first_tutorial_box_fillet, "beginner/first-tutorial-box-fillet.morph", 0, "width", 50.0, 2, Brep, false),
    (twisted_vase, "01.morph", 0, "height", 112.0, 2, Mesh, true),
    (light_ring, "02.morph", 1, "x", 75.0, 3, Mesh, true),
    (star_totem, "03.morph", 1, "height", 120.0, 3, Mesh, false),
    (helix_sketch, "04.morph", 0, "radius", 35.0, 1, Curve, false),
    (wave_blocks, "05.morph", 2, "amplitude", 25.0, 3, Mesh, false),
    (profile_loft, "06.morph", 1, "step", 24.0, 5, Mesh, true),
    (sine_tower, "07.morph", 2, "amp", 16.0, 6, Mesh, false),
    (power_mountains, "08.morph", 2, "b", 4.0, 7, Mesh, false),
    (noise_vessel, "09.morph", 2, "height", 132.0, 7, Mesh, false),
    (attractor_pattern, "10.morph", 1, "x", 45.0, 8, Mesh, false),
    (pipe_helix_lamp, "11.morph", 0, "radius", 34.0, 2, Mesh, false),
    (gyroid_box, "12.morph", 0, "height", 36.0, 3, Mesh, false),
    (gcode_spiral_vase, "13.morph", 0, "height", 110.0, 8, Mesh, false),
    (gcode_clay_bowl, "14.morph", 0, "height", 90.0, 10, Mesh, false),
    (circle_divisions, "curves/11-circle-divisions.morph", 0, "radius", 36.0, 1, Point, false),
    (surface_geodesic, "curves/22-surface-geodesic.morph", 1, "angle", 16.0, 1, Curve, false),
    (helix_frames, "curves/12-helix-frames.morph", 0, "radius", 30.0, 2, Point, false),
    (furniture_profile, "curves/13-furniture-profile.morph", 2, "amp", 25.0, 4, Curve, false),
    (adaptive_rebuild, "curves/18-adaptive-rebuild.morph", 5, "tolerance", 0.001, 6, Point, false),
    (offset_preview, "curves/14-offset-preview.morph", 1, "distance", 5.0, 1, Curve, false),
    (line_intersection, "curves/15-line-intersection.morph", 2, "x", -10.0, 6, Point, false),
    (seam_locator, "curves/20-seam-locator.morph", 1, "radius", 2.0, 4, Number, false),
    (trimmed_loft, "curves/16-trim-loft.morph", 1, "end", 72.0, 4, Mesh, false),
    (soft_move, "curves/19-soft-move.morph", 1, "dz", 6.0, 2, Point, false),
    (display_curvature_colors, "display/01-curvature-colors.morph", 6, "size", 1.5, 6, Curve, false),
    (display_point_indices, "display/02-point-indices.morph", 2, "size", 4.0, 2, Curve, false),
    (analytic_ring_offset, "curves/17-analytic-ring-offset.morph", 0, "radius", 30.0, 2, Curve, false),
    (principal_trace, "curves/21-principal-trace.morph", 0, "minor", 7.0, 1, Curve, false),
    (twisted_tower, "generative/01-twisted-tower.morph", 1, "height", 180.0, 4, Mesh, false),
    (voronoi_lamp, "generative/02-voronoi-lamp.morph", 2, "radius", 32.0, 3, Curve, false),
    (wave_facade, "generative/03-wave-facade.morph", 2, "amplitude", 12.0, 4, Mesh, true),
    (slat_chair, "generative/04-slat-chair.morph", 0, "depth", 50.0, 11, Mesh, false),
    (spiral_stair, "generative/05-spiral-stair.morph", 3, "step", 5.0, 6, Mesh, true),
    (matter_rotating_squares, "matter/rotating-squares.morph", 1, "value", 25.0, 3, Mesh, false),
    (honeycomb, "generative/06-honeycomb.morph", 1, "height", 6.0, 2, Mesh, false),
    (organic_sculpture, "generative/07-organic-sculpture.morph", 1, "amp", 8.0, 3, Mesh, false),
    (fractal_tree, "generative/08-fractal-tree.morph", 0, "length", 42.0, 1, Curve, false),
    (density_wall, "generative/09-density-wall.morph", 7, "height", 7.0, 10, Mesh, false),
    (surface_lattice, "generative/10-surface-lattice.morph", 1, "radius", 38.0, 2, Curve, false),
    (curve_shape_morph, "generative/11-curve-shape-morph.morph", 4, "radius", 30.0, 6, Curve, false),
    (pattern_crystal_fcc, "patterns/01-crystal-fcc.morph", 0, "cell", 12.0, 1, Point, false),
    (pattern_penrose_triangles, "patterns/02-penrose.morph", 0, "radius", 36.0, 1, Curve, false),
    (pattern_plain_weave, "patterns/03-plain-weave.morph", 0, "pitch", 12.0, 1, Mesh, false),
    (smooth_vase_radius, "math/smooth-vase-radius.morph", 3, "x", 0.9, 2, Mesh, false),
    (ornament_truchet_cylinder, "ornament/truchet-cylinder.morph", 0, "seed", 27.0, 2, Curve, false),
    (ornament_asanoha_screen, "ornament/asanoha-screen.morph", 0, "size", 15.0, 1, Curve, false),
    (ornament_shippo_jewelry, "ornament/shippo-jewelry.morph", 0, "ratio", 0.8, 1, Curve, false),
    (ornament_weighted_cells, "ornament/weighted-cells.morph", 1, "step", 25.0, 3, Curve, false),
    (ornament_centroidal_cells, "ornament/centroidal-cells.morph", 1, "steps", 8.0, 3, Curve, false),
    (omega08_curl_trajectory, "omega08_curl_field.morph", 3, "scale", 25.0, 5, Curve, false),
    (hollow_vessel_checks, "mesh-fabrication/hollow-vessel-check.morph", 2, "height", 132.0, 7, Mesh, false),
    (multiple_parts, "mesh-fabrication/multi-part-check.morph", 0, "width", 24.0, 3, Mesh, true),
    (rounded_box, "mesh-fabrication/rounded-box.morph", 0, "width", 60.0, 3, Mesh, true),
    (twisted_vase_checks, "mesh-fabrication/twisted-vase-check.morph", 0, "height", 112.0, 2, Mesh, false),
    (print_preflight_checks, "mesh-fabrication/print-preflight.morph", 0, "width", 14.0, 1, Number, false),
    (wave_panel_checks, "mesh-fabrication/wave-panel-check.morph", 2, "amplitude", 25.0, 3, Mesh, false),
    (solid_box_intersection, "surface-box-intersection.morph", 1, "x", 18.0, 5, Mesh, true),
    (surface_curvature, "surface-curvature-study.morph", 0, "minor", 10.0, 5, Number, false),
    (exact_surface_cylinder, "surface-exact-cylinder.morph", 1, "height", 80.0, 6, Surface, false),
    (nurbs_panel, "surface-panel.morph", 0, "rise", 32.0, 2, Surface, false),
    (ruled_surface, "surface-ruled.morph", 0, "height", 28.0, 3, Surface, false),
    (optimization_bounded_search, "optimization/01-bounded-search.morph", 2, "upper", 12.0, 2, Number, false),
    (printable_desk_token, "printable/desk-token-24x18x6.morph", 0, "width", 30.0, 1, Mesh, true),
    (offset_spherical_cover, "surface-offset-spherical-cover.morph", 0, "radius", 12.0, 2, Brep, false),
    (scalar_compiler, "optimization/02-scalar-compiler.morph", 4, "b", 7.0, 4, Number, false),
    (revolved_nurbs_vase, "surface-vase.morph", 0, "middle", 42.0, 2, Surface, false),
    (mesh_topology_laboratory, "mesh-fabrication/topology-laboratory.morph", 0, "width", 48.0, 5, Mesh, false),
    (math_catenoid, "mathematical/catenoid.morph", 0, "radius", 28.0, 1, Mesh, false),
    (math_dini_surface, "mathematical/dini_surface.morph", 0, "scale", 28.0, 1, Mesh, false),
    (math_enneper_surface, "mathematical/enneper_surface.morph", 0, "scale", 28.0, 1, Mesh, false),
    (math_helicoid, "mathematical/helicoid.morph", 0, "radius", 36.0, 1, Mesh, false),
    (math_klein_bottle, "mathematical/klein_bottle.morph", 0, "scale", 12.0, 1, Mesh, false),
    (math_mobius_strip, "mathematical/mobius_strip.morph", 0, "radius", 36.0, 1, Mesh, false),
    (genesis_facade, "genesis/facade.morph", 1, "tall_height", 20.0, 2, Mesh, false),
    (genesis_sculpture, "genesis/sculpture.morph", 1, "tall_height", 28.0, 2, Mesh, false),
    (exact_curve_array, "omega43-exact-curve-array.morph", 3, "count", 17.0, 10, Number, false),
    (implicit_cellular, "implicit/cellular.morph", 0, "threshold", 0.65, 1, Mesh, false),
    (implicit_formula_superellipsoid, "implicit/formula-superellipsoid.morph", 0, "w", 22.0, 1, Mesh, false),
    (implicit_formula_torus, "implicit/formula-torus.morph", 0, "w", 20.0, 1, Mesh, false),
    (implicit_lattice, "implicit/lattice.morph", 0, "strut_radius", 5.0, 1, Mesh, false),
    (implicit_metaballs, "implicit/metaballs.morph", 0, "radius", 15.0, 1, Mesh, false),
    (implicit_perlin, "implicit/perlin.morph", 0, "amplitude", 7.0, 1, Mesh, false),
    (implicit_rounded_box_intersection, "implicit/rounded-box-intersection.morph", 0, "round_intersection", 0.0, 1, Mesh, false),
    (implicit_schwarz_d, "implicit/schwarz-d.morph", 0, "band", 0.55, 1, Mesh, false),
    (implicit_schwarz_p, "implicit/schwarz-p.morph", 0, "band", 0.5, 1, Mesh, false),
    (implicit_smooth_difference, "implicit/smooth-difference.morph", 0, "smoothness", 4.0, 1, Mesh, false),
    (implicit_smooth_intersection, "implicit/smooth-intersection.morph", 0, "smoothness", 4.0, 1, Mesh, false),
    (implicit_smooth_union, "implicit/smooth-union.morph", 0, "smoothness", 7.0, 1, Mesh, false),
    (reality_voronoi_lamp, "reality/01-voronoi-lamp.morph", 3, "radius", 0.70, 4, Mesh, false),
    (reality_tpms, "reality/02-tpms.morph", 0, "height", 28.0, 1, Mesh, true),
    (reality_twisted_sculpture, "reality/03-twisted-sculpture.morph", 3, "angle", 105.0, 4, Mesh, true),
    (reality_modular_shelf, "reality/04-modular-shelf.morph", 1, "dz", 23.0, 6, Mesh, false),
    (reality_wave_facade, "reality/05-wave-facade.morph", 2, "amplitude", 8.0, 4, Mesh, true),
    (reality_helix, "reality/06-helix.morph", 0, "height", 105.0, 2, Mesh, true),
    (reality_spur_gear, "reality/07-spur-gear.morph", 0, "teeth", 26.0, 2, Mesh, true),
    (reality_organic, "reality/08-organic.morph", 1, "amp", 4.0, 3, Mesh, true),
    (reality_reaction_diffusion, "reality/09-reaction-diffusion.morph", 0, "spacing", 3.50, 3, Mesh, true),
    (reality_lattice, "reality/10-lattice.morph", 1, "radius", 0.80, 2, Mesh, true),
    (reality_fractal, "reality/11-fractal.morph", 0, "depth", 3.0, 2, Mesh, true),
    (reality_precision_block, "reality/12-precision-block.morph", 1, "x", 12.0, 5, Mesh, true),
    (reality_curved_chair, "reality/13-curved-chair.morph", 2, "angle", 90.0, 3, Mesh, true),
    (reality_accessory, "reality/14-accessory.morph", 0, "major", 12.0, 2, Mesh, true),
    (reality_mathematical_knot, "reality/15-mathematical-knot.morph", 0, "minor", 10.0, 2, Mesh, true),
    (omega_expansion11_brep_edit, "omega-expansion11-brep-edit.morph", 0, "width", 50.0, 2, Point, false),
    (transform_local_affine, "transform-local-affine.morph", 0, "width", 24.0, 8, Mesh, false),
    (loom_vase, "loom-vase.morph", 0, "value", 2.0, 6, Mesh, false),
    (loom_shell, "loom-shell.morph", 0, "value", 3.0, 6, Mesh, false),
    (loom_ring, "loom-ring.morph", 0, "value", 1.0, 6, Mesh, false),
    (subd_winged_sculpture, "subd/winged-sculpture.morph", 0, "width", 48.0, 5, Mesh, false),
    (printable_oval_shim, "printable-oval-shim/oval-shim.morph", 0, "value", 52.0, 5, Mesh, true),
    (printable_cable_pass_through, "printable-cable-pass-through/cable-pass-through.morph", 0, "value", 64.0, 10, Mesh, true),
    (optimization_evolution_session, "optimization/02-evolution-session.morph", 1, "value", 8.0, 2, Number, false),
    (scientific_assembly_tenons, "scientific/assembly-tenons.morph", 1, "size", 12.0, 2, Mesh, false),
    (scientific_image_heightfield, "scientific/image-heightfield.morph", 1, "amplitude", 8.0, 2, Mesh, false),
    (simulation_life3d, "simulation/01-life3d.morph", 0, "spacing", 3.0, 1, Point, false),
    (simulation_mycelium, "simulation/02-mycelium.morph", 0, "spacing", 3.0, 1, Curve, false),
    (simulation_mycelium3d, "simulation/03-mycelium3d.morph", 0, "spacing", 3.0, 1, Curve, false),
    (simulation_physarum3d, "simulation/04-physarum3d.morph", 0, "spacing", 3.0, 1, Point, false),
}

static NEXT_DIR: AtomicU64 = AtomicU64::new(0);
struct TemporaryDirectory(PathBuf);
impl TemporaryDirectory {
    fn new() -> Self {
        let sequence = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
        let time = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "nodes-example-edit-{}-{time}-{sequence}",
            std::process::id()
        ));
        // Create exactly one new directory: never reuse or clean an existing path.
        fs::create_dir(&path).expect("create private example test directory");
        Self(path)
    }
}
impl Drop for TemporaryDirectory {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn examples_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("examples")
}
fn collect_examples(root: &Path, dir: &Path, found: &mut BTreeSet<String>) {
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            collect_examples(root, &path, found);
        } else if path
            .extension()
            .is_some_and(|extension| extension == "morph")
        {
            let relative = path
                .strip_prefix(root)
                .unwrap()
                .to_str()
                .unwrap()
                .replace('\\', "/");
            assert!(found.insert(relative));
        }
    }
}

#[test]
fn every_committed_example_has_an_explicit_parameter_edit_fixture() {
    let root = examples_root();
    let mut discovered = BTreeSet::new();
    collect_examples(&root, &root, &mut discovered);
    let covered: BTreeSet<_> = FIXTURES
        .iter()
        .map(|fixture| fixture.path.to_owned())
        .collect();
    assert!(
        FIXTURES.len() >= 20,
        "at least twenty distinct editable example graphs"
    );
    assert_eq!(covered.len(), FIXTURES.len(), "duplicate fixture path");
    assert_eq!(
        covered, discovered,
        "new/renamed examples need explicit edit fixtures"
    );
    assert!(
        FIXTURES
            .iter()
            .filter(|fixture| fixture.stl_roundtrip)
            .count()
            >= 3
    );
}

// The scalar-compiler example deliberately demonstrates that division by zero is
// an error. Keep asserting that exact failure while evaluating everything else.
const EXPECTED_ERRORS: &[(&str, NodeId)] = &[("optimization/02-scalar-compiler.morph", 5)];

fn verify_evaluation(project: &Project, result: &Evaluation, fixture: Fixture, phase: &str) {
    assert!(!result.cancelled, "{}: {phase} cancelled", fixture.path);
    assert_eq!(
        result.outputs.len(),
        project.graph.nodes.len(),
        "{}: {phase} missing results",
        fixture.path
    );
    for (id, output) in &result.outputs {
        if EXPECTED_ERRORS
            .iter()
            .any(|(path, node)| *path == fixture.path && node == id)
        {
            assert!(
                output.is_err(),
                "{}: {phase} node {id} must keep failing: {output:?}",
                fixture.path
            );
            continue;
        }
        assert!(
            output.is_ok(),
            "{}: {phase} node {id} failed: {output:?}",
            fixture.path
        );
    }
    let terminal = result.outputs[&fixture.terminal].as_ref().unwrap();
    assert!(
        terminal.item_count() > 0,
        "{}: {phase} terminal result is empty",
        fixture.path
    );
    for value in terminal.branches.values().flatten() {
        assert_eq!(
            value.kind(),
            fixture.output_kind,
            "{}: {phase} changed the result type",
            fixture.path
        );
    }
}

fn verify_edit_workflow(fixture: Fixture) {
    let path = examples_root().join(fixture.path);
    let mut project =
        persistence::load(&path).unwrap_or_else(|error| panic!("{}: load: {error}", fixture.path));
    assert!(
        project.graph.node(fixture.terminal).is_some(),
        "{}: terminal missing",
        fixture.path
    );
    assert!(
        !project.graph.nodes.iter().any(|node| node
            .inputs
            .values()
            .any(|&source| source == fixture.terminal)),
        "{}: fixture must observe a terminal result",
        fixture.path
    );
    let mut evaluator = Evaluator::default();
    let original = evaluator.evaluate(&project.graph, &|| false);
    verify_evaluation(&project, &original, fixture, "original");
    if fixture.path.starts_with("reality/") {
        verify_reality_build(&project, &original, fixture);
    }
    let original_value;
    {
        let node = project.graph.node_mut(fixture.edit_node).unwrap();
        assert!(!node.off, "{}: cannot test a disabled edit", fixture.path);
        assert!(
            !node.inputs.contains_key(fixture.parameter),
            "{}: wire overrides edited parameter",
            fixture.path
        );
        let spec = node
            .kind
            .spec()
            .inputs
            .iter()
            .find(|port| port.key == fixture.parameter && port.default.is_some())
            .expect("fixture parameter must be a declared editable numeric input");
        assert!(
            fixture.value.is_finite() && fixture.value >= spec.min && fixture.value <= spec.max,
            "{}: fixture edit is outside declared limits",
            fixture.path
        );
        assert!(!spec.integer || fixture.value.fract() == 0.0);
        original_value = *node
            .params
            .get(fixture.parameter)
            .expect("fixture must name an explicitly saved parameter");
        assert_ne!(
            original_value, fixture.value,
            "{}: fixture makes no edit",
            fixture.path
        );
        node.params.insert(fixture.parameter.into(), fixture.value);
    }
    project
        .validate()
        .unwrap_or_else(|error| panic!("{}: edited project invalid: {error}", fixture.path));
    let edited = evaluator.evaluate(&project.graph, &|| false);
    verify_evaluation(&project, &edited, fixture, "edited");
    assert!(
        edited.computed > 0,
        "{}: edit reused every stale result",
        fixture.path
    );
    assert_ne!(
        edited.outputs[&fixture.terminal], original.outputs[&fixture.terminal],
        "{}: design edit did not change its final output",
        fixture.path
    );

    let temporary = TemporaryDirectory::new();
    let saved = temporary.0.join("edited.morph");
    persistence::save(&saved, &project)
        .unwrap_or_else(|error| panic!("{}: save: {error}", fixture.path));
    assert!(fs::metadata(&saved).unwrap().len() > 0);
    let mut loaded = persistence::load(&saved)
        .unwrap_or_else(|error| panic!("{}: reload: {error}", fixture.path));
    assert_eq!(
        loaded, project,
        "{}: real file roundtrip changed project data",
        fixture.path
    );
    let mut fresh = Evaluator::default();
    let restored = fresh.evaluate(&loaded.graph, &|| false);
    verify_evaluation(&loaded, &restored, fixture, "reloaded with fresh evaluator");
    assert_eq!(restored.cached, 0);
    assert_eq!(
        restored.outputs, edited.outputs,
        "{}: persisted edit changed evaluation",
        fixture.path
    );
    if fixture.path.starts_with("reality/") {
        verify_reality_mesh(
            restored.outputs[&fixture.terminal].as_ref().unwrap(),
            fixture,
        );
    }
    if fixture.stl_roundtrip {
        verify_stl_roundtrip(
            restored.outputs[&fixture.terminal].as_ref().unwrap(),
            &temporary.0,
            fixture,
        );
    }

    // A second edit after reopening proves the saved project remains editable.
    loaded
        .graph
        .node_mut(fixture.edit_node)
        .unwrap()
        .params
        .insert(fixture.parameter.into(), original_value);
    let edited_again = fresh.evaluate(&loaded.graph, &|| false);
    verify_evaluation(&loaded, &edited_again, fixture, "edited after reload");
    assert_eq!(
        edited_again.outputs, original.outputs,
        "{}: restoring the original parameter did not restore the original model",
        fixture.path
    );
}

// Recreate each REALITY graph from an empty project through the public restricted
// API, using the catalog rather than assuming that a saved kind is discoverable.
fn verify_reality_build(project: &Project, original: &Evaluation, fixture: Fixture) {
    use graph_api::{Edit, Request};
    let catalog = graph_api::catalog();
    let mut edits = Vec::new();
    for node in &project.graph.nodes {
        assert!(
            catalog.nodes.iter().any(|entry| entry.kind == node.kind),
            "{}: node {:?} is absent from the safe catalog",
            fixture.path,
            node.kind
        );
        edits.push(Edit::Add {
            alias: format!("n{}", node.id),
            kind: node.kind,
            position: node.position,
        });
        for (key, value) in &node.params {
            edits.push(Edit::Set {
                node: format!("n{}", node.id),
                input: key.clone(),
                value: *value,
            });
        }
    }
    for node in &project.graph.nodes {
        for (input, source) in &node.inputs {
            edits.push(Edit::Connect {
                from: format!("n{source}"),
                to: format!("n{}", node.id),
                input: input.clone(),
            });
        }
    }
    let rebuilt = graph_api::build(&Request {
        api_version: graph_api::API_VERSION,
        edits,
    })
    .unwrap_or_else(|error| panic!("{}: new graph: {error}", fixture.path));
    let evaluated = Evaluator::default().evaluate(&rebuilt.graph, &|| false);
    verify_evaluation(&rebuilt, &evaluated, fixture, "built from empty project");
    assert_eq!(
        evaluated.outputs[&fixture.terminal], original.outputs[&fixture.terminal],
        "{}: rebuilt graph differs from saved example",
        fixture.path
    );
    verify_reality_mesh(
        original.outputs[&fixture.terminal].as_ref().unwrap(),
        fixture,
    );
}

fn verify_reality_mesh(tree: &Tree, fixture: Fixture) {
    let report = persistence::mesh_stats(std::slice::from_ref(tree))
        .unwrap_or_else(|error| panic!("{}: mesh audit: {error}", fixture.path));
    assert!(report.triangles > 0 && report.mesh_count > 0);
    assert_eq!(report.skipped_values, 0);
    assert!(report.signed_volume_mm3.is_finite());
    assert!(report.bounds.is_some());
    eprintln!(
        "{}: {} triangles, {} meshes, {} open edges, {} nonmanifold edges, {} degenerate",
        fixture.path,
        report.triangles,
        report.mesh_count,
        report.open_edges,
        report.non_manifold_edges,
        report.degenerate_triangles
    );
    // Only explicit isolated/closed-solid candidates assert topology. This
    // cannot detect self intersections, wall thickness or actual printability.
    if matches!(
        fixture.path,
        "reality/03-twisted-sculpture.morph"
            | "reality/06-helix.morph"
            | "reality/07-spur-gear.morph"
            | "reality/09-reaction-diffusion.morph"
            | "reality/11-fractal.morph"
            | "reality/12-precision-block.morph"
            | "reality/13-curved-chair.morph"
            | "reality/14-accessory.morph"
            | "reality/15-mathematical-knot.morph"
    ) {
        assert!(
            report.is_closed(),
            "{}: expected closed topology",
            fixture.path
        );
        assert!(report.signed_volume_mm3.abs() > 0.);
    }
    if !fixture.stl_roundtrip {
        // Known intersecting/touching assembly studies still attempt actual STL
        // export; never promote a failed export or an overlap into printability.
        let temporary = TemporaryDirectory::new();
        let path = temporary.0.join("study.stl");
        match persistence::export_stl(&path, std::slice::from_ref(tree)) {
            Ok(export) => {
                assert_eq!(export.triangles, report.triangles);
                assert_eq!(
                    fs::metadata(path).unwrap().len(),
                    84 + 50 * export.triangles as u64
                );
            }
            Err(error) => {
                assert!(!path.exists());
                eprintln!("{}: study export rejected: {error}", fixture.path);
            }
        }
    }
}

fn triangle_bounds(meshes: &[&Mesh]) -> [[f64; 3]; 2] {
    let mut bounds = [[f64::INFINITY; 3], [f64::NEG_INFINITY; 3]];
    // STL carries triangle corners; unused vertices cannot be expected to survive.
    for mesh in meshes {
        for triangle in &mesh.triangles {
            for &index in triangle {
                let point = mesh.vertices[index as usize];
                for axis in 0..3 {
                    assert!(point[axis].is_finite());
                    bounds[0][axis] = bounds[0][axis].min(point[axis]);
                    bounds[1][axis] = bounds[1][axis].max(point[axis]);
                }
            }
        }
    }
    bounds
}

// The tutorial's dimensions are independently calculated, not copied from a
// generated STL or from the evaluator. Reuse the evaluator across edits.
#[test]
fn beginner_proportional_display_stand_dimensions() {
    let mut project =
        persistence::load(&examples_root().join("beginner/proportional-display-stand.morph"))
            .unwrap();
    let mut evaluator = Evaluator::default();
    let cases = [
        (40.0, 0.5, 12.0, [[-20.0, -10.0, 0.0], [20.0, 10.0, 12.0]]),
        (60.0, 0.5, 12.0, [[-30.0, -15.0, 0.0], [30.0, 15.0, 12.0]]),
        (60.0, 0.75, 12.0, [[-30.0, -22.5, 0.0], [30.0, 22.5, 12.0]]),
        (60.0, 0.75, 20.0, [[-30.0, -22.5, 0.0], [30.0, 22.5, 20.0]]),
    ];
    for (width, ratio, height, bounds) in cases {
        for (id, key, value) in [(0, "value", width), (1, "b", ratio), (2, "height", height)] {
            project
                .graph
                .node_mut(id)
                .unwrap()
                .params
                .insert(key.into(), value);
        }
        project.validate().unwrap();
        let result = evaluator.evaluate(&project.graph, &|| false);
        assert!(!result.cancelled);
        assert_eq!(result.outputs.len(), 4);
        assert!(result.outputs.values().all(Result::is_ok));
        let output = result.outputs[&3].as_ref().unwrap();
        assert_eq!(output.item_count(), 1);
        let Value::Mesh(mesh) = output.branches.values().flatten().next().unwrap() else {
            panic!("expected a single mesh from the tutorial");
        };
        assert_eq!(mesh.vertices.len(), 8);
        assert_eq!(mesh.triangles.len(), 12);
        assert_eq!(triangle_bounds(&[mesh.as_ref()]), bounds);
    }
}

fn verify_stl_roundtrip(tree: &Tree, directory: &Path, fixture: Fixture) {
    assert_eq!(fixture.output_kind, DataType::Mesh);
    let meshes: Vec<&Mesh> = tree
        .branches
        .values()
        .flatten()
        .map(|value| match value {
            Value::Mesh(mesh) => mesh.as_ref(),
            _ => panic!(
                "{}: STL fixture would silently skip non-mesh data",
                fixture.path
            ),
        })
        .collect();
    let triangles: usize = meshes.iter().map(|mesh| mesh.triangles.len()).sum();
    assert!(triangles > 0);
    let before = triangle_bounds(&meshes);
    let path = directory.join("edited.stl");
    let report = persistence::export_stl(&path, std::slice::from_ref(tree))
        .unwrap_or_else(|error| panic!("{}: STL export: {error}", fixture.path));
    assert_eq!(report.triangles, triangles);
    assert_eq!(report.skipped_values, 0);
    assert_eq!(
        fs::metadata(&path).unwrap().len(),
        84 + 50 * triangles as u64
    );
    let imported = import::read_file(path.to_str().unwrap(), &|| false)
        .unwrap_or_else(|error| panic!("{}: STL reimport: {error}", fixture.path));
    assert_eq!(
        imported.triangles.len(),
        triangles,
        "{}: STL importer dropped or added triangles",
        fixture.path
    );
    let after = triangle_bounds(&[&imported]);
    for end in 0..2 {
        for axis in 0..3 {
            // One f32 relative epsilon plus two 1e-6 mm weld cells. This is a
            // representation tolerance, not a guessed manufacturing tolerance.
            let tolerance = before[end][axis].abs().max(1.) * f64::from(f32::EPSILON) + 2e-6;
            assert!(
                (after[end][axis] - before[end][axis]).abs() <= tolerance,
                "{}: STL bounds {end}/{axis}: {} != {} (tolerance {tolerance})",
                fixture.path,
                after[end][axis],
                before[end][axis]
            );
        }
    }
    let imported_tree = Tree::single(Value::Mesh(Arc::new(imported)));
    let imported_report = persistence::mesh_stats(&[imported_tree]).unwrap();
    assert_eq!(imported_report.degenerate_triangles, 0);
    if report.is_closed() {
        assert!(
            imported_report.is_closed(),
            "{}: STL roundtrip broke closed indexed topology",
            fixture.path
        );
    }
}
