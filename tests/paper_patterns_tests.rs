use nodes::paper_patterns::{
    AssemblyStep, Layout, LineKind, PanelMesh, from_layout, miura, unfold,
};
use solidcraft_geom::{Vec2, Vec3};
use std::collections::{BTreeMap, BTreeSet};
use std::f64::consts::{FRAC_PI_2, TAU};

fn cube() -> PanelMesh {
    serde_json::from_str(include_str!("fixtures/paper_patterns/cube.json")).unwrap()
}

fn cube_layout() -> Layout {
    serde_json::from_str(include_str!("fixtures/paper_patterns/cube_net.json")).unwrap()
}

fn close(a: f64, b: f64) {
    assert!((a - b).abs() < 1e-7, "{a} != {b}");
}

fn check_cube(pattern: &nodes::paper_patterns::Pattern) {
    let m = pattern.metrics();
    assert!(m.closed_edge_incidence);
    close(m.source_area_mm2, 600.0);
    close(m.flat_area_mm2, 600.0);
    close(m.max_distance_error_mm, 0.0);
    close(m.max_reconstruction_error_mm, 0.0);
    close(m.max_seam_gap_mm, 0.0);
    close(m.max_hinge_reconstruction_error_mm, 0.0);
    close(m.max_hinge_seam_gap_mm, 0.0);
    assert_eq!(m.hinge_components, 1);
    let mesh = cube();
    for (ids, rebuilt) in mesh.faces.iter().zip(pattern.reconstructed_panels()) {
        for (&id, &v) in ids.iter().zip(rebuilt) {
            close(v.dist(mesh.vertices[id]), 0.0);
        }
    }
    assert_eq!(pattern.assembly_steps().len(), 13);
    assert!(matches!(
        pattern.assembly_steps().first(),
        Some(AssemblyStep::StartPanel { panel: 0 })
    ));
    let mut assembled = BTreeSet::from([0]);
    for step in pattern.assembly_steps().iter().skip(1) {
        match step {
            AssemblyStep::FoldPanel { parent, panel, .. } => {
                assert!(assembled.contains(parent));
                assert!(assembled.insert(*panel));
            }
            AssemblyStep::CloseSeam { panels, .. } => {
                assert_eq!(assembled.len(), 6);
                assert!(panels.iter().all(|p| assembled.contains(p)));
            }
            _ => panic!("unexpected cube assembly step"),
        }
    }
    assert_eq!(pattern.hinges().len(), 5);
    assert_eq!(pattern.seams().len(), 7);
    for h in pattern.hinges() {
        close(h.angle_rad, FRAC_PI_2);
    }
    assert_eq!(
        pattern.assembly().iter().copied().collect::<BTreeSet<_>>(),
        (0..6).collect::<BTreeSet<_>>()
    );
    // Every physical cube edge is represented by exactly one hinge or paired seam.
    let mut edges = BTreeSet::new();
    for h in pattern.hinges() {
        assert!(edges.insert(h.edge));
    }
    for (i, seam) in pattern.seams().iter().enumerate() {
        assert_eq!(seam.number, i + 1);
        assert!(edges.insert(seam.edge));
        assert_ne!(seam.panels[0], seam.panels[1]);
    }
    assert_eq!(edges.len(), 12);
}

#[test]
fn hand_authored_cube_net_and_auto_net_reconstruct() {
    let mesh = cube();
    let explicit = from_layout(&mesh, cube_layout(), 0.0).unwrap();
    check_cube(&explicit);
    assert_eq!(explicit.lines().len(), 19);
    let auto = unfold(&mesh, &[], 0.0).unwrap();
    check_cube(&auto);
    assert_eq!(auto, unfold(&mesh, &[], 0.0).unwrap());
    assert_eq!(
        explicit
            .lines()
            .iter()
            .filter(|l| l.kind == LineKind::Cut)
            .count(),
        14
    );
}

#[test]
fn tabs_have_paired_number_base_and_three_cut_sides() {
    let pattern = from_layout(&cube(), cube_layout(), 2.0).unwrap();
    check_cube(&pattern);
    assert!(!pattern.tabs().is_empty());
    let mut counts = BTreeMap::new();
    for line in pattern.lines() {
        if let Some(n) = line.seam {
            let count = counts.entry(n).or_insert((0, 0));
            match line.kind {
                LineKind::TabFold => count.0 += 1,
                LineKind::Cut => count.1 += 1,
                _ => panic!("seam has incorrect kind"),
            }
        }
    }
    for seam in pattern.seams() {
        let expected = if seam.tab_panel.is_some() {
            (1, 4)
        } else {
            (0, 2)
        };
        assert_eq!(counts[&seam.number], expected);
    }
    for t in pattern.tabs() {
        assert_eq!(t.polygon.len(), 4);
        let base = t.polygon[0].dist(t.polygon[1]);
        close(base, 10.0);
        close(t.polygon[1].dist(t.polygon[2]), 8.0_f64.sqrt());
        assert_eq!(pattern.seams()[t.seam - 1].tab_panel, Some(t.panel));
    }
}

#[test]
fn miura_analytic_vertices_have_both_fold_signs_and_preserve_area() {
    for fold in [0.0, 0.1, 0.5, 0.95] {
        let pattern = miura([2.0, 3.0, 13.0, 21.0, 55.0, fold], &[], 0.0).unwrap();
        assert_eq!(pattern.layout().panels.len(), 6);
        assert_eq!(pattern.hinges().len(), 7);
        assert_eq!(pattern.lines().len(), 17);
        assert!(pattern.seams().is_empty());
        assert!(!pattern.metrics().closed_edge_incidence);
        close(
            pattern.metrics().flat_area_mm2,
            6.0 * 13.0 * 21.0 * 55_f64.to_radians().sin(),
        );
        close(pattern.metrics().max_distance_error_mm, 0.0);
        close(pattern.metrics().max_seam_gap_mm, 0.0);
        close(pattern.metrics().max_hinge_reconstruction_error_mm, 0.0);
        close(pattern.metrics().max_hinge_seam_gap_mm, 0.0);
        assert_eq!(pattern.metrics().hinge_components, 1);
        assert_eq!(
            pattern
                .assembly_steps()
                .iter()
                .filter(|step| matches!(step, AssemblyStep::CheckHinge { .. }))
                .count(),
            2
        );
        if fold == 0.0 {
            assert!(pattern.hinges().iter().all(|h| h.angle_rad.abs() < 1e-9));
        } else {
            assert!(pattern.hinges().iter().any(|h| h.angle_rad > 1e-9));
            assert!(pattern.hinges().iter().any(|h| h.angle_rad < -1e-9));
        }
    }
}

#[test]
fn kirigami_slit_changes_hinge_to_one_cut_without_a_tab() {
    let pattern = miura([2.0, 2.0, 10.0, 10.0, 60.0, 0.5], &[[1, 4]], 2.0).unwrap();
    assert_eq!(pattern.hinges().len(), 3);
    assert_eq!(pattern.seams().len(), 1);
    assert_eq!(pattern.seams()[0].edge, [1, 4]);
    assert_eq!(pattern.seams()[0].tab_panel, None);
    assert!(pattern.seams()[0].coincident_slit);
    assert!(
        !pattern
            .assembly_steps()
            .iter()
            .any(|step| matches!(step, AssemblyStep::CloseSeam { .. }))
    );
    assert!(pattern.tabs().is_empty());
    assert_eq!(
        pattern.lines().iter().filter(|l| l.seam == Some(1)).count(),
        1
    );
    assert!(
        pattern
            .lines()
            .iter()
            .any(|l| l.seam == Some(1) && l.kind == LineKind::Cut)
    );
    assert!(miura([2.0, 2.0, 10.0, 10.0, 60.0, 0.5], &[[0, 1]], 0.0).is_err());
}

#[test]
fn faceted_cylinder_strip_preserves_chord_and_discrete_area() {
    let n = 8;
    let r = 5.0;
    let h = 12.0;
    let mut vertices = Vec::new();
    for z in [0.0, h] {
        for i in 0..n {
            let a = TAU * i as f64 / n as f64;
            vertices.push(Vec3::new(r * a.cos(), r * a.sin(), z));
        }
    }
    let chord = 2.0 * r * (TAU / (2 * n) as f64).sin();
    let mut faces = Vec::new();
    let mut panels = Vec::new();
    for i in 0..n {
        let j = (i + 1) % n;
        faces.push(vec![i, j, j + n, i + n]);
        let x = i as f64 * chord;
        let next = (i + 1) as f64 * chord;
        panels.push(vec![
            Vec2::new(x, 0.0),
            Vec2::new(next, 0.0),
            Vec2::new(next, h),
            Vec2::new(x, h),
        ]);
    }
    let pattern = from_layout(
        &PanelMesh { vertices, faces },
        Layout {
            panels,
            cuts: vec![[0, n]],
        },
        1.0,
    )
    .unwrap();
    close(pattern.metrics().source_area_mm2, n as f64 * chord * h);
    close(pattern.metrics().flat_area_mm2, n as f64 * chord * h);
    close(pattern.metrics().max_seam_gap_mm, 0.0);
    assert!(pattern.metrics().flat_area_mm2 < TAU * r * h);
    assert_eq!(pattern.hinges().len(), n - 1);
    assert_eq!(pattern.seams().len(), 1);
    assert!(!pattern.metrics().closed_edge_incidence);
}

#[test]
fn faceted_cone_fan_preserves_triangles_not_smooth_sector_area() {
    let n = 8;
    let r = 5.0_f64;
    let h = 12.0_f64;
    let slant = r.hypot(h);
    let chord = 2.0 * r * (TAU / (2 * n) as f64).sin();
    let step = 2.0 * (chord / (2.0 * slant)).asin();
    let mut vertices = Vec::new();
    for i in 0..n {
        let a = TAU * i as f64 / n as f64;
        vertices.push(Vec3::new(r * a.cos(), r * a.sin(), 0.0));
    }
    vertices.push(Vec3::new(0.0, 0.0, h));
    let faces = (0..n).map(|i| vec![i, (i + 1) % n, n]).collect();
    let panels = (0..n)
        .map(|i| {
            vec![
                Vec2::from_angle(i as f64 * step) * slant,
                Vec2::from_angle((i + 1) as f64 * step) * slant,
                Vec2::ZERO,
            ]
        })
        .collect();
    let pattern = from_layout(
        &PanelMesh { vertices, faces },
        Layout {
            panels,
            cuts: vec![[0, n]],
        },
        1.0,
    )
    .unwrap();
    let expected = n as f64 * 0.5 * chord * (slant * slant - chord * chord / 4.0).sqrt();
    close(pattern.metrics().source_area_mm2, expected);
    close(pattern.metrics().flat_area_mm2, expected);
    close(pattern.metrics().max_distance_error_mm, 0.0);
    assert!(expected < TAU * r * slant / 2.0);
    assert_eq!(pattern.hinges().len(), n - 1);
}

#[test]
fn round_trip_and_rigid_layout_edit_keep_ids() {
    let mesh = cube();
    let original = cube_layout();
    let pattern = from_layout(&mesh, original.clone(), 2.0).unwrap();
    let json = serde_json::to_string(&(mesh.clone(), original)).unwrap();
    let (restored_mesh, mut layout): (PanelMesh, Layout) = serde_json::from_str(&json).unwrap();
    assert_eq!(restored_mesh, mesh);
    assert_eq!(
        pattern,
        from_layout(&restored_mesh, layout.clone(), 2.0).unwrap()
    );
    for p in layout.panels.iter_mut().flatten() {
        *p = p.perp() + Vec2::new(100.0, 100.0);
    }
    let edited = from_layout(&mesh, layout, 2.0).unwrap();
    check_cube(&edited);
    assert_eq!(pattern.hinges(), edited.hinges());
    assert_eq!(pattern.seams(), edited.seams());
}

#[test]
fn reject_overlap_stretched_mirrored_unconnected_and_nonplanar_inputs() {
    let mesh = cube();
    let mut overlapping = cube_layout();
    overlapping.panels[1] = overlapping.panels[0].clone();
    assert!(from_layout(&mesh, overlapping, 0.0).is_err());
    let mut stretched = cube_layout();
    stretched.panels[1][2].x -= 0.5;
    assert!(from_layout(&mesh, stretched, 0.0).is_err());
    let mut mirrored = cube_layout();
    for p in &mut mirrored.panels[1] {
        p.x = -p.x;
    }
    assert!(from_layout(&mesh, mirrored, 0.0).is_err());
    let mut disconnected = cube_layout();
    for p in &mut disconnected.panels[1] {
        p.x -= 100.0;
    }
    assert!(from_layout(&mesh, disconnected, 0.0).is_err());
    let mut warped = mesh.clone();
    warped.vertices[7].z += 0.5;
    assert!(unfold(&warped, &[], 0.0).is_err());
    let mut reversed = mesh.clone();
    reversed.faces[1].reverse();
    assert!(unfold(&reversed, &[], 0.0).is_err());
    let mut bad = mesh.clone();
    bad.vertices[0].x = f64::NAN;
    assert!(unfold(&bad, &[], 0.0).is_err());
    assert!(unfold(&mesh, &[[0, 4], [4, 0]], 0.0).is_err());
    assert!(unfold(&mesh, &[], f64::INFINITY).is_err());
    assert!(miura([64.0, 64.0, 10.0, 10.0, 60.0, 0.5], &[], 0.0).is_err());
}

#[test]
fn independent_coincident_boundaries_are_not_silently_exported() {
    let vertices = vec![
        Vec3::new(0.0, 0.0, 0.0),
        Vec3::new(10.0, 0.0, 0.0),
        Vec3::new(10.0, 10.0, 0.0),
        Vec3::new(0.0, 10.0, 0.0),
        Vec3::new(10.0, 0.0, 0.0),
        Vec3::new(20.0, 0.0, 0.0),
        Vec3::new(20.0, 10.0, 0.0),
        Vec3::new(10.0, 10.0, 0.0),
    ];
    let panels = vertices
        .as_chunks::<4>()
        .0
        .iter()
        .map(|p| p.iter().map(|v| Vec2::new(v.x, v.y)).collect())
        .collect();
    let mesh = PanelMesh {
        vertices,
        faces: vec![vec![0, 1, 2, 3], vec![4, 5, 6, 7]],
    };
    assert!(
        from_layout(
            &mesh,
            Layout {
                panels,
                cuts: vec![]
            },
            0.0
        )
        .is_err()
    );
    assert!(unfold(&mesh, &[], 1.0).is_ok());
}

#[test]
fn svg_xml_and_dxf_group_pairs_preserve_line_coordinates_and_units() {
    use xml::reader::{EventReader, XmlEvent};

    let pattern = from_layout(&cube(), cube_layout(), 2.0).unwrap();
    let svg = pattern.svg();
    let mut lines = Vec::new();
    let mut text_count = 0;
    for event in EventReader::from_str(&svg) {
        if let XmlEvent::StartElement {
            name, attributes, ..
        } = event.unwrap()
        {
            let attrs: BTreeMap<_, _> = attributes
                .iter()
                .map(|a| (a.name.local_name.as_str(), a.value.as_str()))
                .collect();
            match name.local_name.as_str() {
                "svg" => assert!(attrs["width"].ends_with("mm") && attrs["height"].ends_with("mm")),
                "line" => {
                    let num = |key| attrs[key].parse::<f64>().unwrap();
                    lines.push([
                        Vec2::new(num("x1"), -num("y1")),
                        Vec2::new(num("x2"), -num("y2")),
                    ]);
                }
                "text" => text_count += 1,
                _ => {}
            }
        }
    }
    assert_eq!(
        lines,
        pattern.lines().iter().map(|l| l.points).collect::<Vec<_>>()
    );
    assert_eq!(text_count, 6 + 2 * 7);
    let dxf = pattern.dxf();
    let raw: Vec<_> = dxf.lines().collect();
    assert_eq!(raw.len() % 2, 0);
    let tags: Vec<_> = raw
        .as_chunks::<2>()
        .0
        .iter()
        .map(|p| (p[0], p[1]))
        .collect();
    assert!(
        tags.windows(2)
            .any(|w| w == [("9", "$INSUNITS"), ("70", "4")])
    );
    let entities: Vec<_> = tags
        .split(|p| p.0 == "0")
        .filter(|p| !p.is_empty())
        .collect();
    let mut dxf_lines = Vec::new();
    for (i, tag) in tags.iter().enumerate() {
        if *tag == ("0", "LINE") {
            let fields: BTreeMap<_, _> = tags[i + 1..]
                .iter()
                .copied()
                .take_while(|p| p.0 != "0")
                .collect();
            let num = |key| fields[key].parse::<f64>().unwrap();
            assert!(["CUT", "MOUNTAIN", "TAB_FOLD"].contains(&fields["8"]));
            dxf_lines.push([
                Vec2::new(num("10"), num("20")),
                Vec2::new(num("11"), num("21")),
            ]);
        }
    }
    assert!(!entities.is_empty());
    assert_eq!(dxf_lines, lines);
    assert_eq!(tags.last(), Some(&("0", "EOF")));
}

#[test]
fn auto_flat_grid_keeps_non_tree_hinge_and_respects_explicit_slit() {
    let mut vertices = Vec::new();
    for y in 0..3 {
        for x in 0..3 {
            vertices.push(Vec3::new(x as f64 * 10.0, y as f64 * 10.0, 0.0));
        }
    }
    let mesh = PanelMesh {
        vertices,
        faces: vec![
            vec![0, 1, 4, 3],
            vec![1, 2, 5, 4],
            vec![3, 4, 7, 6],
            vec![4, 5, 8, 7],
        ],
    };
    let all = unfold(&mesh, &[], 0.0).unwrap();
    assert_eq!(all.hinges().len(), 4);
    assert!(all.seams().is_empty());
    assert_eq!(all.lines().len(), 12);
    assert_eq!(all.metrics().hinge_components, 1);
    close(all.metrics().flat_area_mm2, 400.0);
    let cut = unfold(&mesh, &[[1, 4]], 1.0).unwrap();
    assert_eq!(cut.hinges().len(), 3);
    assert_eq!(cut.seams().len(), 1);
    assert!(cut.seams()[0].coincident_slit);
    assert!(cut.tabs().is_empty());
    assert_eq!(cut.lines().len(), 12);
}
