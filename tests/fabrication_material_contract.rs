use nodes::fabrication_calibration::{
    Dataset, Feature, Measurement, Process, approve_calibration, compensated_dimension_mm, propose,
};
use nodes::fabrication_estimates::{
    Catalog, Environment, Estimate, Material, Part, PriceBasis, Rate, Source, SourceKind, Sourced,
    compare_reports, gcode_inputs, prusament_petg, prusament_pla, report, solid_volume_mm3,
};
use nodes::gcode_job::Stats;
use nodes::model::Mesh;

fn exact(n: f64) -> Estimate {
    Estimate::exact(n).unwrap()
}

fn near(a: f64, b: f64) {
    assert!((a - b).abs() <= 1e-9 * b.abs().max(1.0), "{a} != {b}");
}

fn source() -> Source {
    Source {
        citation: "synthetic hand calculation; NOT real price or emissions factor".into(),
        version: "fixture-1".into(),
        conditions: "controlled analytic test".into(),
        kind: SourceKind::UserEstimate,
    }
}

fn sourced(n: f64) -> Sourced {
    Sourced {
        value: exact(n),
        source: source(),
    }
}

fn basis() -> PriceBasis {
    PriceBasis {
        currency: "JPY".into(),
        date: "2026-12-08".into(),
    }
}

fn rate(n: f64) -> Rate {
    Rate {
        amount: sourced(n),
        basis: basis(),
    }
}

fn material() -> Material {
    Material {
        id: "fixture".into(),
        revision: "1".into(),
        name: "合成試験材料".into(),
        built_in: false,
        density_kg_m3: Some(sourced(1000.0)),
        tensile_modulus_pa: [None, None],
        poisson: None,
        conductivity_w_m_k: Some(sourced(0.2)),
        specific_heat_j_kg_k: None,
        price_per_kg: Some(rate(2000.0)),
    }
}

fn catalog() -> Catalog {
    Catalog {
        schema: 1,
        materials: vec![material()],
    }
}

fn part() -> Part {
    Part {
        id: "=部品A".into(),
        material_id: "fixture".into(),
        material_revision: "1".into(),
        quantity: 2,
        net_volume_mm3_per_unit: exact(100_000.0),
        yield_fraction: exact(0.8),
        machine_hours_per_unit: Some(exact(0.5)),
        machine_rate_per_hour: Some(rate(300.0)),
        fixed_cost: Some(rate(100.0)),
        environment: Environment {
            boundary: "synthetic cradle-to-gate and electricity".into(),
            recycled_fraction: Some(sourced(0.25)),
            virgin_kg_co2e_per_kg: Some(sourced(4.0)),
            recycled_kg_co2e_per_kg: Some(sourced(2.0)),
            electricity_kg_co2e_per_kwh: Some(sourced(0.5)),
            energy_kwh_per_unit: Some(sourced(0.4)),
        },
    }
}

fn never() -> bool {
    false
}

#[test]
fn sourced_presets_preserve_direction_and_unknowns() {
    for (m, density, horizontal, vertical) in [
        (prusament_pla(), 1240.0, 2.3e9, 2.4e9),
        (prusament_petg(), 1270.0, 1.5e9, 1.6e9),
    ] {
        m.validate().unwrap();
        let d = m.density_kg_m3.as_ref().unwrap();
        assert_eq!(d.value, Estimate::new(density, None).unwrap());
        assert_eq!(d.source.kind, SourceKind::ManufacturerTypical);
        near(
            m.tensile_modulus_pa[0].as_ref().unwrap().value.nominal,
            horizontal,
        );
        near(
            m.tensile_modulus_pa[1].as_ref().unwrap().value.nominal,
            vertical,
        );
        assert!(m.price_per_kg.is_none());
        assert!(m.poisson.is_none());
        assert!(m.conductivity_w_m_k.is_none());
        let mass = m.mass_kg(exact(1e6)).unwrap().unwrap();
        near(mass.nominal, density * 1e-3);
        assert!(mass.bounds.is_none());
        assert!(
            m.thermal_resistance_k_w(exact(10.0), exact(1000.0))
                .unwrap()
                .is_none()
        );
    }
}

#[test]
fn unit_conversion_and_thermal_fixture() {
    let d = exact(1.24).density_from_g_cm3().unwrap();
    near(d.nominal, 1240.0);
    near(exact(2.3).modulus_from_gpa().unwrap().nominal, 2.3e9);
    let r = material()
        .thermal_resistance_k_w(exact(10.0), exact(1000.0))
        .unwrap()
        .unwrap();
    near(r.nominal, 50.0);
    assert!(
        material()
            .thermal_resistance_k_w(exact(10.0), exact(0.0))
            .is_err()
    );
}

#[test]
fn versioned_catalog_roundtrip_and_update() {
    let mut c = catalog();
    let mut newer = material();
    newer.revision = "2".into();
    newer.price_per_kg = Some(rate(2500.0));
    c.materials.push(newer);
    c.materials.push(prusament_pla());
    c.materials.push(prusament_petg());
    let copy = Catalog::from_json(&c.to_json().unwrap()).unwrap();
    assert_eq!(c, copy);
    let old = report(&copy, &[part()], &basis(), &never).unwrap();
    let mut p = part();
    p.material_revision = "2".into();
    let new = report(&copy, &[p], &basis(), &never).unwrap();
    near(old.totals.material_cost.unwrap().nominal, 500.0);
    near(new.totals.material_cost.unwrap().nominal, 625.0);
    assert_eq!(old.lines[0].material.revision, "1");
    c.materials.push(material());
    assert!(c.to_json().is_err());
    assert!(Catalog::from_json("{\"schema\":2,\"materials\":[]}").is_err());
}

#[test]
fn bom_cost_and_environment_hand_calculation() {
    let a = part();
    let mut b = part();
    b.id = "部品B".into();
    b.quantity = 1;
    b.yield_fraction = exact(1.0);
    b.fixed_cost = Some(rate(0.0));
    let r = report(&catalog(), &[a, b], &basis(), &never).unwrap();
    let x = &r.lines[0].amounts;
    for (actual, expected) in [
        (x.net_kg, 0.2),
        (x.purchased_kg, 0.25),
        (x.waste_kg, 0.05),
        (x.material_cost, 500.0),
        (x.machine_hours, 1.0),
        (x.machine_cost, 300.0),
        (x.total_cost, 900.0),
        (x.energy_kwh, 0.8),
        (x.material_kg_co2e, 0.875),
        (x.process_kg_co2e, 0.4),
        (x.total_kg_co2e, 1.275),
        (r.totals.total_cost, 1250.0),
        (r.totals.total_kg_co2e, 1.825),
        (r.totals.purchased_kg, 0.35),
    ] {
        near(actual.unwrap().nominal, expected);
    }
    let json = serde_json::to_string(&r).unwrap();
    let parsed: nodes::fabrication_estimates::Report = serde_json::from_str(&json).unwrap();
    assert_eq!(r, parsed);
    let csv = r.to_csv();
    assert!(csv.contains("\"'=部品A\""));
    assert_eq!(csv.lines().count(), 4);
}

#[test]
fn intervals_enclose_extremes_and_unknowns_are_not_zero() {
    let mut c = catalog();
    c.materials[0].density_kg_m3.as_mut().unwrap().value =
        Estimate::new(1000.0, Some([900.0, 1100.0])).unwrap();
    let mut p = part();
    p.yield_fraction = Estimate::new(0.8, Some([0.7, 0.9])).unwrap();
    p.machine_hours_per_unit = Some(Estimate::new(0.5, Some([0.4, 0.6])).unwrap());
    let r = report(&c, std::slice::from_ref(&p), &basis(), &never).unwrap();
    let [lo, hi] = r.totals.purchased_kg.unwrap().bounds.unwrap();
    near(lo, 0.18 / 0.9);
    near(hi, 0.22 / 0.7);
    let [lo, hi] = r.totals.machine_cost.unwrap().bounds.unwrap();
    near(lo, 240.0);
    near(hi, 360.0);
    c.materials[0].price_per_kg = None;
    p.environment.recycled_kg_co2e_per_kg = None;
    let r = report(&c, &[p], &basis(), &never).unwrap();
    assert!(r.totals.material_cost.is_none());
    assert!(r.totals.total_cost.is_none());
    assert!(r.totals.material_kg_co2e.is_none());
    assert!(r.totals.total_kg_co2e.is_none());
    assert!(r.totals.process_kg_co2e.is_some());
}

#[test]
fn invalid_amounts_versions_currency_boundary_and_cancellation() {
    assert!(Estimate::exact(f64::NAN).is_err());
    assert!(Estimate::new(1.0, Some([2.0, 3.0])).is_err());
    let mut p = part();
    p.yield_fraction = exact(0.0);
    assert!(report(&catalog(), &[p], &basis(), &never).is_err());
    let mut p = part();
    p.material_revision = "not-found".into();
    assert!(report(&catalog(), &[p], &basis(), &never).is_err());
    let mut p = part();
    p.machine_rate_per_hour.as_mut().unwrap().basis.currency = "USD".into();
    assert!(report(&catalog(), &[p], &basis(), &never).is_err());
    let mut b = basis();
    b.date = "2026-02-30".into();
    assert!(report(&catalog(), &[part()], &b, &never).is_err());
    let mut p = part();
    p.id = "different".into();
    p.environment.boundary = "different boundary".into();
    assert!(report(&catalog(), &[part(), p], &basis(), &never).is_err());
    assert!(report(&catalog(), &[part()], &basis(), &|| true).is_err());
}

#[test]
fn existing_mesh_and_gcode_adapters_do_not_assume_pla() {
    let mut tetra = Mesh {
        vertices: vec![
            [0.0, 0.0, 0.0],
            [10.0, 0.0, 0.0],
            [0.0, 10.0, 0.0],
            [0.0, 0.0, 10.0],
        ],
        triangles: vec![[0, 2, 1], [0, 1, 3], [1, 2, 3], [2, 0, 3]],
    };
    near(
        solid_volume_mm3(&tetra, &never).unwrap().nominal,
        1000.0 / 6.0,
    );
    assert!(tetra.triangles.pop().is_some());
    assert!(solid_volume_mm3(&tetra, &never).is_err());
    let stats = Stats {
        seconds: 1800.0,
        volume_cm3: 100.0,
        grams: 999.0,
        ..Stats::default()
    };
    let (volume, hours) = gcode_inputs(&stats).unwrap();
    near(volume.nominal, 100_000.0);
    near(hours.nominal, 0.5);
    assert!(hours.bounds.is_none());
    near(
        prusament_petg().mass_kg(volume).unwrap().unwrap().nominal,
        0.127,
    );
}

fn process() -> Process {
    Process {
        material_id: "fixture".into(),
        material_revision: "1".into(),
        printer: "synthetic-printer".into(),
        settings_revision: "settings-1".into(),
        coupon_revision: "coupon-1".into(),
    }
}

fn sample(feature: Feature, command: f64, measured: f64) -> Measurement {
    Measurement {
        feature,
        commanded_mm: command,
        measured_mm: measured,
        error_mm: 0.01,
        upper_mm: None,
        upper_error_mm: None,
    }
}

fn dataset() -> Dataset {
    let mut samples = Vec::new();
    for command in [10.0, 20.0, 30.0] {
        for (feature, slope) in [
            (Feature::OuterX, 0.98),
            (Feature::OuterY, 1.01),
            (Feature::OuterZ, 0.995),
        ] {
            samples.push(sample(feature, command, command * slope));
        }
        let upper_hole = command * 0.98 - 0.196;
        samples.push(sample(Feature::HoleX, command, upper_hole));
        samples.push(sample(Feature::HoleY, command, command * 1.01 - 0.101));
        let upper_outer = command * 0.98;
        for (feature, upper, delta) in [
            (Feature::FirstLayerOuterX, upper_outer, 0.392),
            (Feature::FirstLayerHoleX, upper_hole, -0.196),
        ] {
            let mut s = sample(feature, command, upper + delta);
            s.upper_mm = Some(upper);
            s.upper_error_mm = Some(0.01);
            samples.push(s);
        }
    }
    Dataset {
        schema: 1,
        process: process(),
        samples,
    }
}

#[test]
fn recover_known_axis_hole_and_first_layer_bias() {
    let d = dataset();
    let copy = Dataset::from_json(&d.to_json().unwrap()).unwrap();
    assert_eq!(d, copy);
    let p = propose(&copy, &process(), &catalog(), 0.001, &never).unwrap();
    for (fit, s) in p.axis_scale.iter().zip([0.98, 1.01, 0.995]) {
        near(fit.coefficient, 1.0 / s);
        assert!(fit.coefficient_error > 0.0);
        assert_eq!(fit.sample_count, 3);
    }
    near(p.hole_diameter_delta_mm[0].unwrap().coefficient, 0.2);
    near(p.hole_diameter_delta_mm[1].unwrap().coefficient, 0.1);
    near(p.first_layer_outer_inset_mm[0].unwrap().coefficient, 0.2);
    near(
        p.first_layer_hole_expansion_mm[0].unwrap().coefficient,
        0.1,
    );
    assert!(p.first_layer_outer_inset_mm[1].is_none());
    let target = 20.0;
    let scale = p.axis_scale[0].coefficient;
    let hole = p.hole_diameter_delta_mm[0].unwrap().coefficient;
    let foot = p.first_layer_hole_expansion_mm[0].unwrap().coefficient;
    let upper = compensated_dimension_mm(target, scale, hole, -foot, 1).unwrap();
    let base = compensated_dimension_mm(target, scale, hole, -foot, 0).unwrap();
    near(upper * 0.98 - 0.196, target);
    near(base * 0.98 - 0.196 - 0.196, target);
}

#[test]
fn compensation_order_identity_and_collapse() {
    near(
        compensated_dimension_mm(10.0, 1.0, 0.2, 0.0, 0).unwrap(),
        10.2,
    );
    near(
        compensated_dimension_mm(10.0, 1.01, 0.0, 0.0, 0).unwrap(),
        10.1,
    );
    assert_eq!(
        compensated_dimension_mm(10.0, 1.0, 0.0, 0.0, 0).unwrap(),
        10.0
    );
    near(
        compensated_dimension_mm(10.0, 1.0, 0.2, -0.1, 0).unwrap(),
        10.4,
    );
    near(
        compensated_dimension_mm(10.0, 1.0, 0.2, -0.1, 1).unwrap(),
        10.2,
    );
    assert!(compensated_dimension_mm(0.2, 1.0, 0.0, 0.2, 0).is_err());
}

#[test]
fn rejects_mismatched_process_outlier_missing_data_and_extrapolation() {
    let mut other = process();
    other.printer = "another-printer".into();
    assert!(propose(&dataset(), &other, &catalog(), 0.01, &never).is_err());
    let mut d = dataset();
    d.samples[0].measured_mm += 3.0;
    assert!(propose(&d, &process(), &catalog(), 0.01, &never).is_err());
    let mut d = dataset();
    d.samples.retain(|s| s.feature != Feature::OuterZ);
    assert!(propose(&d, &process(), &catalog(), 0.01, &never).is_err());
    let mut d = dataset();
    let s = d
        .samples
        .iter_mut()
        .find(|s| s.feature == Feature::HoleX)
        .unwrap();
    s.commanded_mm = 5.0;
    assert!(propose(&d, &process(), &catalog(), 0.01, &never).is_err());
    let mut d = dataset();
    let s = d
        .samples
        .iter_mut()
        .find(|s| s.feature == Feature::FirstLayerOuterX)
        .unwrap();
    s.upper_mm = None;
    assert!(d.to_json().is_err());
    assert!(propose(&dataset(), &process(), &catalog(), 0.01, &|| true).is_err());
}

#[test]
fn scenario_difference_preserves_sign_and_scope() {
    let before = report(&catalog(), &[part()], &basis(), &never).unwrap();
    let mut p = part();
    p.yield_fraction = exact(1.0);
    let after = report(&catalog(), &[p], &basis(), &never).unwrap();
    let delta = compare_reports(&before, &after).unwrap();
    near(delta.purchased_kg.unwrap().nominal, -0.05);
    near(delta.waste_kg.unwrap().nominal, -0.05);
    near(delta.total_cost.unwrap().nominal, -100.0);
    near(delta.total_kg_co2e.unwrap().nominal, -0.175);
    near(delta.energy_kwh.unwrap().nominal, 0.0);
    let mut unknown = after.clone();
    unknown.totals.total_kg_co2e = None;
    assert!(
        compare_reports(&before, &unknown)
            .unwrap()
            .total_kg_co2e
            .is_none()
    );
    let mut wrong_scope = after;
    wrong_scope.lines[0].input.environment.boundary = "different scope".into();
    assert!(compare_reports(&before, &wrong_scope).is_err());
}

#[test]
fn approval_requires_known_material_unchanged_proposal_and_measured_domain() {
    let d = dataset();
    let c = catalog();
    let empty = Catalog {
        schema: 1,
        materials: vec![],
    };
    assert!(propose(&d, &process(), &empty, 0.001, &never).is_err());
    let p = propose(&d, &process(), &c, 0.001, &never).unwrap();
    assert!(approve_calibration(&d, &c, &p, 0.001, false, &never).is_err());
    let mut forged = p.clone();
    forged.axis_scale[0].coefficient = 1.0;
    assert!(approve_calibration(&d, &c, &forged, 0.001, true, &never).is_err());
    let approved = approve_calibration(&d, &c, &p, 0.001, true, &never).unwrap();
    let upper = approved
        .command_dimension(&process(), Feature::HoleX, 20.0)
        .unwrap();
    let first = approved
        .command_dimension(&process(), Feature::FirstLayerHoleX, 20.0)
        .unwrap();
    near(upper * 0.98 - 0.196, 20.0);
    near(first * 0.98 - 0.196 - 0.196, 20.0);
    assert!(
        approved
            .command_dimension(&process(), Feature::FirstLayerHoleY, 20.0)
            .is_err()
    );
    assert!(
        approved
            .command_dimension(&process(), Feature::OuterX, 40.0)
            .is_err()
    );
    let mut other = process();
    other.settings_revision = "settings-2".into();
    assert!(
        approved
            .command_dimension(&other, Feature::OuterX, 20.0)
            .is_err()
    );
}
