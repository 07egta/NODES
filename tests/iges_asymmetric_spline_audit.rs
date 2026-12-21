//! Independent IGES spline representation and geometry audit (no production codec changes).
use solidcraft_kernel::{
    ExportBody, StepHeader, iges_export_bodies, iges_import, iges_to_step, measure,
};
use std::collections::BTreeMap;

const SHEET: &str = include_str!("fixtures/iges_asymmetric_spline/sheet.igs");
const SOLID: &str = include_str!("fixtures/iges_asymmetric_spline/solid.igs");
const X: [f64; 4] = [0., 2.5, 7.5, 10.];
const Z: [f64; 4] = [3., 8., 8., 3.];

fn close(actual: f64, expected: f64, tolerance: f64) {
    assert!(
        (actual - expected).abs() <= tolerance,
        "actual {actual}, expected {expected}, tolerance {tolerance}"
    );
}

fn numbers(text: &str) -> Vec<f64> {
    text.split(',')
        .map(|v| v.trim().replace(['D', 'd'], "E").parse().unwrap())
        .collect()
}

// Only numeric parameter entities are decoded; no dependence on production IGES parsing.
fn records(text: &str) -> BTreeMap<usize, String> {
    let mut result = BTreeMap::<usize, String>::new();
    for line in text.lines() {
        assert!(
            line.is_ascii() && line.len() == 80,
            "bad IGES record: {line}"
        );
        if line.as_bytes()[72] == b'P' {
            let de = line[64..72].trim().parse().unwrap();
            result
                .entry(de)
                .or_default()
                .push_str(line[..64].trim_end());
        }
    }
    result
}

fn numeric_entities(text: &str, kind: usize) -> Vec<Vec<f64>> {
    records(text)
        .values()
        .filter(|s| s.split(',').next().unwrap().parse::<usize>() == Ok(kind))
        .map(|s| numbers(s.trim_end_matches(';')))
        .collect()
}

fn normalised_knots(knots: &[f64], expected: &[f64]) {
    assert_eq!(knots.len(), expected.len());
    let start = knots[0];
    let span = knots[knots.len() - 1] - start;
    assert!(span > 0.);
    for (&actual, &want) in knots.iter().zip(expected) {
        close((actual - start) / span, want, 1e-9);
    }
}

#[test]
fn asymmetric_sheet_import_retains_degree_knots_weights_and_control_points() {
    // Observe the existing IGES import translation before the kernel can canonicalise it.
    let (translated, warnings) = iges_to_step(SHEET).unwrap();
    assert!(
        warnings.iter().all(|w| w.contains("open body")),
        "{warnings:?}"
    );
    let (_, surface) = translated.split_once("B_SPLINE_SURFACE(2,1,((").unwrap();
    let (rows, _) = surface.split_once(")),.UNSPECIFIED.").unwrap();
    let ids: Vec<_> = rows.split("),(").flat_map(|row| row.split(',')).collect();
    assert_eq!(ids.len(), 8);
    for (i, pair) in ids.as_chunks::<2>().0.iter().enumerate() {
        for (j, id) in pair.iter().enumerate() {
            let prefix = format!("{id}=CARTESIAN_POINT('',(");
            let (_, after) = translated.split_once(prefix.as_str()).unwrap();
            let (coords, _) = after.split_once("))").unwrap();
            let point = numbers(coords);
            assert_eq!(point, [X[i], 4. * j as f64, Z[i]]);
        }
    }
    let (_, tail) = surface
        .split_once("B_SPLINE_SURFACE_WITH_KNOTS((3,1,3),(2,2),(")
        .unwrap();
    let (ku, tail) = tail.split_once("),(").unwrap();
    let (kv, _) = tail.split_once("),").unwrap();
    assert_eq!(numbers(ku), [2., 4., 6.]);
    assert_eq!(numbers(kv), [-3., 1.]);
    let (_, weights) = surface.split_once("RATIONAL_B_SPLINE_SURFACE(((").unwrap();
    let (weights, _) = weights.split_once(")))").unwrap();
    assert_eq!(
        weights.split("),(").map(numbers).collect::<Vec<_>>(),
        vec![vec![1., 2.]; 4]
    );
    let doc = iges_import(SHEET).unwrap();
    assert_eq!(doc.bodies.len(), 1, "{:?}", doc.warnings);
    assert!(!doc.bodies[0].closed);
    assert_eq!(doc.bodies[0].file_faces, 1);
}

fn checked_solid(text: &str) -> solidcraft_kernel::StepImport {
    let doc = iges_import(text).unwrap();
    assert!(doc.warnings.is_empty(), "{:?}", doc.warnings);
    assert_eq!(doc.bodies.len(), 1);
    let item = &doc.bodies[0];
    assert!(item.closed);
    assert_eq!(item.file_faces, 6);
    let m = measure(&item.body).unwrap();
    // z=3+20*t*(1-t), 0<=t<=1; extrusion width 4, length 10.
    close(m.volume, 760. / 3., 1.3);
    for (actual, expected) in [
        (m.bbox.min.x, 0.),
        (m.bbox.min.y, 0.),
        (m.bbox.min.z, 0.),
        (m.bbox.max.x, 10.),
        (m.bbox.max.y, 4.),
        (m.bbox.max.z, 8.),
    ] {
        close(actual, expected, 1e-4);
    }
    doc
}

fn export_solid() -> String {
    let doc = checked_solid(SOLID);
    iges_export_bodies(
        &[ExportBody {
            name: "Spline arch".into(),
            body: &doc.bodies[0].body,
            color: None,
        }],
        &StepHeader::default(),
    )
    .unwrap()
}

#[test]
fn asymmetric_solid_retains_dimensions_and_topology_after_iges_export() {
    let exported = export_solid();
    for kind in [186, 502, 504, 508, 510, 514] {
        assert!(
            records(&exported)
                .values()
                .any(|s| s.split(',').next().unwrap().parse::<usize>() == Ok(kind)),
            "missing B-rep entity {kind}"
        );
    }
    checked_solid(&exported);
}

#[test]
fn asymmetric_solid_retains_spline_representation_after_iges_export() {
    let exported = export_solid();
    let mut roofs = 0;
    for p in numeric_entities(&exported, 128) {
        let (nu, nv) = (p[1] as usize + 1, p[2] as usize + 1);
        let (du, dv) = (p[3] as usize, p[4] as usize);
        let (nku, nkv) = (nu + du + 1, nv + dv + 1);
        let base = 10 + nku + nkv;
        let count = nu * nv;
        let weights = &p[base..base + count];
        let pts = &p[base + count..base + 4 * count];
        if !pts.as_chunks::<3>().0.iter().all(|q| q[2] >= 3. - 1e-8) {
            continue;
        }
        roofs += 1;
        // Axis swap/reversal and affine knot reparameterisation are harmless.
        let (ku, kv) = (&p[10..10 + nku], &p[10 + nku..base]);
        if (nu, nv) == (4, 2) {
            assert_eq!((du, dv), (2, 1));
            normalised_knots(ku, &[0., 0., 0., 0.5, 1., 1., 1.]);
            normalised_knots(kv, &[0., 0., 1., 1.]);
        } else {
            assert_eq!((nu, nv, du, dv), (2, 4, 1, 2));
            normalised_knots(kv, &[0., 0., 0., 0.5, 1., 1., 1.]);
            normalised_knots(ku, &[0., 0., 1., 1.]);
        }
        let min_weight = weights.iter().copied().fold(f64::INFINITY, f64::min);
        assert!(min_weight > 0.);
        let mut matched = [false; 8];
        let mut indices = Vec::new();
        for (q, &weight) in pts.as_chunks::<3>().0.iter().zip(weights) {
            let i = X.iter().position(|x| (q[0] - x).abs() < 1e-8).unwrap();
            let j = usize::from(q[1] > 2.);
            close(q[1], j as f64 * 4., 1e-8);
            close(q[2], Z[i], 1e-8);
            close(weight / min_weight, 1. + j as f64, 1e-8);
            assert!(!matched[j * 4 + i]);
            matched[j * 4 + i] = true;
            indices.push((i, j));
        }
        assert!(matched.into_iter().all(|m| m));
        let mut ordered = false;
        for flip_x in [false, true] {
            for flip_y in [false, true] {
                let expected: Vec<_> = (0..count)
                    .map(|k| {
                        let (i, j) = if nu == 4 {
                            (k % 4, k / 4)
                        } else {
                            (k / 2, k % 2)
                        };
                        (
                            if flip_x { 3 - i } else { i },
                            if flip_y { 1 - j } else { j },
                        )
                    })
                    .collect();
                ordered |= indices == expected;
            }
        }
        assert!(ordered, "control net is not an axis permutation/reversal");
    }
    assert_eq!(roofs, 1, "the exact Type 128 roof was lost");

    let mut arches = [false; 2];
    for p in numeric_entities(&exported, 126) {
        let n = p[1] as usize + 1;
        let degree = p[2] as usize;
        let nk = n + degree + 1;
        let start = 7 + nk + n;
        let pts = &p[start..start + 3 * n];
        if !pts.as_chunks::<3>().0.iter().all(|q| q[2] >= 3. - 1e-8)
            || !pts.as_chunks::<3>().0.iter().any(|q| q[2] > 7.)
        {
            continue;
        }
        assert_eq!((n, degree), (4, 2));
        normalised_knots(&p[7..7 + nk], &[0., 0., 0., 0.5, 1., 1., 1.]);
        let weights = &p[7 + nk..start];
        assert!(weights[0] > 0.);
        for &weight in weights {
            close(weight / weights[0], 1., 1e-8);
        }
        let j = usize::from(pts[1] > 2.);
        let mut found = [false; 4];
        let mut indices = Vec::new();
        for q in pts.as_chunks::<3>().0 {
            let i = X.iter().position(|x| (q[0] - x).abs() < 1e-8).unwrap();
            close(q[1], 4. * j as f64, 1e-8);
            close(q[2], Z[i], 1e-8);
            assert!(!found[i]);
            found[i] = true;
            indices.push(i);
        }
        assert!(found.into_iter().all(|m| m));
        assert!(indices == [0, 1, 2, 3] || indices == [3, 2, 1, 0]);
        arches[j] = true;
    }
    assert_eq!(
        arches,
        [true, true],
        "both exact Type 126 arches must survive"
    );
}
