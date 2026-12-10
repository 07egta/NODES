use nodes::text_geometry::{Direction, FontChoice, TextSpec, layout};

#[test]
fn japanese_latin_and_digits_have_closed_regions_and_expected_holes() {
    let spec = TextSpec {
        text: "日くアAO8".into(),
        ..TextSpec::default()
    };
    let result = layout(&spec, None, &|| false).unwrap();
    assert_eq!(result.glyphs.len(), 6);
    for glyph in &result.glyphs {
        assert!(!glyph.regions.is_empty());
        for region in &glyph.regions {
            assert!(region.area() > 0.);
            assert!(region.curves().iter().all(|c| c.closed));
        }
    }
    for (index, holes) in [(0, 2), (3, 1), (4, 1), (5, 2)] {
        let count: usize = result.glyphs[index]
            .regions
            .iter()
            .map(|r| r.holes().len())
            .sum();
        assert_eq!(count, holes);
    }
}

#[test]
fn spacing_vertical_path_and_recipe_roundtrip() {
    let mut spec = TextSpec {
        text: "A日".into(),
        letter_spacing_mm: 2.,
        ..TextSpec::default()
    };
    let flat = layout(&spec, None, &|| false).unwrap();
    let advance = flat.glyphs[0].advance_mm;
    assert!((flat.glyphs[1].anchor[0] - advance - 2.).abs() < 1e-9);
    spec.baseline = vec![[10., 20.], [10., 100.]];
    let along = layout(&spec, None, &|| false).unwrap();
    assert_eq!(along.glyphs[0].anchor, [10., 20.]);
    assert!((along.glyphs[1].anchor[1] - 20. - advance - 2.).abs() < 1e-9);
    let a = flat.glyphs[0].regions[0].area();
    assert!((along.glyphs[0].regions[0].area() - a).abs() < 1e-8);
    let json = serde_json::to_string(&spec).unwrap();
    let restored: TextSpec = serde_json::from_str(&json).unwrap();
    assert_eq!(restored, spec);
    assert_eq!(layout(&restored, None, &|| false).unwrap(), along);
    spec.baseline.clear();
    spec.direction = Direction::Vertical;
    spec.text = "日く\nA".into();
    let vertical = layout(&spec, None, &|| false).unwrap();
    assert!(vertical.glyphs[1].anchor[1] < 0.);
    assert_eq!(vertical.glyphs[2].anchor, [-12., 0.]);
}

#[test]
fn missing_font_and_invalid_layout_are_explicit_errors() {
    let mut spec = TextSpec {
        text: "\u{2fa1f}".into(),
        ..TextSpec::default()
    };
    assert!(
        layout(&spec, None, &|| false)
            .unwrap_err()
            .contains("U+2FA1F")
    );
    spec.text = "A".into();
    spec.font = FontChoice::Local {
        label: "test".into(),
        face_index: 0,
        license: "caller declaration".into(),
    };
    assert!(layout(&spec, None, &|| false).is_err());
    assert!(layout(&spec, Some(b"bad font"), &|| false).is_err());
    spec.font = FontChoice::Bundled;
    spec.baseline = vec![[0., 0.], [0., 0.1]];
    assert!(layout(&spec, None, &|| false).is_err());
    spec.baseline.clear();
    assert!(layout(&spec, None, &|| true).is_err());
    spec.text = "か\u{3099}".into();
    assert!(layout(&spec, None, &|| false).is_err());
}

#[test]
fn hole_extrusion_preserves_volume_and_native_topology() {
    let spec = TextSpec {
        text: "日".into(),
        ..TextSpec::default()
    };
    let text = layout(&spec, None, &|| false).unwrap();
    let region = &text.glyphs[0].regions[0];
    assert_eq!(region.holes().len(), 2);
    let solid = region.extrude(3., &|| false).unwrap();
    assert!(solid.native_is_closed());
    // Independently decoded original font contours: polygon union = 243413 font-unit².
    // At 1000 units/em and 10 mm/em this is 24.3413 mm², 73.0239 mm³.
    assert!((region.area() - 24.3413).abs() < 1e-8);
    let expected = 73.0239;
    let actual = solid.volume().unwrap();
    assert!((actual - expected).abs() <= expected * 1e-6);
}

#[test]
fn original_font_quadratic_area_matches_independent_integral() {
    let spec = TextSpec {
        text: "O8".into(),
        chord_mm: 0.005,
        ..TextSpec::default()
    };
    let text = layout(&spec, None, &|| false).unwrap();
    // Independent SFNT glyf decoding and analytic quadratic Green integral.
    // Font blob 2ba38277c07f94b6e7b870e2b0f6f05d48768de9, UPEM 1000.
    for (glyph, exact) in text.glyphs.iter().zip([17.2897916667, 15.2995791667]) {
        let actual: f64 = glyph.regions.iter().map(|region| region.area()).sum();
        assert!(
            (actual - exact).abs() < 0.15,
            "{}: {actual}",
            glyph.character
        );
    }
}
