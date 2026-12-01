use solidcraft_kernel::step_import;

const HEAD: &str = "ISO-10303-21;\nHEADER;\nFILE_DESCRIPTION((''),'2;1');\nFILE_NAME('t','',(''),(''),'','hand','');\nFILE_SCHEMA(('AUTOMOTIVE_DESIGN { 1 0 10303 214 1 1 1 1 }'));\nENDSEC;\nDATA;\n";
const TAIL: &str = "ENDSEC;\nEND-ISO-10303-21;\n";
fn ring_edge_tube_step(r: f64, h: f64, off: f64, uncertainty: f64) -> String {
    let corner = |k: usize, radius: f64| {
        let a = std::f64::consts::TAU * (k % 5) as f64 / 5.0;
        (radius * a.cos(), radius * a.sin())
    };
    let mut t = String::from(HEAD);
    // Control net: the corners around (the first repeated to close it) x the two ends.
    let mut rows = Vec::new();
    for k in 0..=5 {
        let (x, y) = corner(k, r);
        let id = 100 + 2 * k as u64;
        t += &format!("#{id}=CARTESIAN_POINT('',({x:.9},{y:.9},0.));\n#{}=CARTESIAN_POINT('',({x:.9},{y:.9},{h:.9}));\n", id + 1);
        rows.push(format!("(#{id},#{})", id + 1));
    }
    t += &format!(
        "#200=B_SPLINE_SURFACE_WITH_KNOTS('',1,1,({}),.UNSPECIFIED.,.T.,.F.,.F.,(2,1,1,1,1,2),(2,2),(0.,1.,2.,3.,4.,5.),(0.,1.),.UNSPECIFIED.);\n",
        rows.join(",")
    );
    // The rings, `off` mm outside the surface: each is one closed polyline edge.
    for k in 0..5u64 {
        let (x, y) = corner(k as usize, r + off);
        t += &format!("#{}=CARTESIAN_POINT('',({x:.9},{y:.9},0.));\n#{}=CARTESIAN_POINT('',({x:.9},{y:.9},{h:.9}));\n", 300 + k, 310 + k);
    }
    t += "#320=VERTEX_POINT('',#300);\n#321=VERTEX_POINT('',#310);\n";
    t += "#330=POLYLINE('',(#300,#301,#302,#303,#304,#300));\n#331=POLYLINE('',(#310,#311,#312,#313,#314,#310));\n";
    t += "#340=DIRECTION('',(0.,0.,1.));\n#341=VECTOR('',#340,1.);\n#342=LINE('',#300,#341);\n";
    t += "#350=EDGE_CURVE('',#320,#320,#330,.T.);\n#351=EDGE_CURVE('',#321,#321,#331,.T.);\n#352=EDGE_CURVE('',#320,#321,#342,.T.);\n";
    // The band's loop: around the bottom ring, up the seam, back around the top, down the seam.
    t += "#360=ORIENTED_EDGE('',*,*,#350,.T.);\n#361=ORIENTED_EDGE('',*,*,#352,.T.);\n#362=ORIENTED_EDGE('',*,*,#351,.F.);\n#363=ORIENTED_EDGE('',*,*,#352,.F.);\n";
    t += "#364=EDGE_LOOP('',(#360,#361,#362,#363));\n#365=FACE_OUTER_BOUND('',#364,.T.);\n#366=ADVANCED_FACE('',(#365),#200,.T.);\n";
    // The two ends, on the planes the rings lie in.
    t += "#370=CARTESIAN_POINT('',(0.,0.,0.));\n#371=DIRECTION('',(1.,0.,0.));\n#372=AXIS2_PLACEMENT_3D('',#370,#340,#371);\n#373=PLANE('',#372);\n";
    t += "#374=ORIENTED_EDGE('',*,*,#350,.F.);\n#375=EDGE_LOOP('',(#374));\n#376=FACE_OUTER_BOUND('',#375,.T.);\n#377=ADVANCED_FACE('',(#376),#373,.F.);\n";
    t += &format!("#380=CARTESIAN_POINT('',(0.,0.,{h:.9}));\n#381=AXIS2_PLACEMENT_3D('',#380,#340,#371);\n#382=PLANE('',#381);\n");
    t += "#383=ORIENTED_EDGE('',*,*,#351,.T.);\n#384=EDGE_LOOP('',(#383));\n#385=FACE_OUTER_BOUND('',#384,.T.);\n#386=ADVANCED_FACE('',(#385),#382,.T.);\n";
    t += "#390=CLOSED_SHELL('',(#366,#377,#386));\n#391=MANIFOLD_SOLID_BREP('Tube',#390);\n#392=SHAPE_REPRESENTATION('',(#391),#20);\n";
    // What the file declares about its own numbers. This, and not the part's size, is how far a
    // reader may let the ring edges lie off the surface.
    t += "#20=(GEOMETRIC_REPRESENTATION_CONTEXT(3)GLOBAL_UNCERTAINTY_ASSIGNED_CONTEXT((#21))GLOBAL_UNIT_ASSIGNED_CONTEXT((#22,#23))REPRESENTATION_CONTEXT('',''));\n";
    t += &format!("#21=UNCERTAINTY_MEASURE_WITH_UNIT(LENGTH_MEASURE({uncertainty:.9}),#22,'','');\n");
    t += "#22=(LENGTH_UNIT()NAMED_UNIT(*)SI_UNIT(.MILLI.,.METRE.));\n#23=(NAMED_UNIT(*)PLANE_ANGLE_UNIT()SI_UNIT($,.RADIAN.));\n";
    t += TAIL;
    t
}

/// The units in a context's unordered uncertainty set must not mix angles
/// into the distance budget used for the geometry.
#[test]
fn angle_uncertainty_cannot_override_linear_step_tolerance() {
    let tube = ring_edge_tube_step(10.0, 8.0, 0.003, 0.003);
    let angle = "#24=UNCERTAINTY_MEASURE_WITH_UNIT(PLANE_ANGLE_MEASURE(1.E-9),#23,'','');\n";
    for order in ["#21,#24", "#24,#21"] {
        let text = tube
            .replace("GLOBAL_UNCERTAINTY_ASSIGNED_CONTEXT((#21))", &format!("GLOBAL_UNCERTAINTY_ASSIGNED_CONTEXT(({order}))"))
            .replace(TAIL, &format!("{angle}{TAIL}"));
        let result = step_import(&text).unwrap();
        assert_eq!(result.bodies.len(), 1);
        assert!(result.warnings.is_empty(), "{order}: {:?}", result.warnings);
        let body = &result.bodies[0];
        assert!(body.closed);
        assert_eq!(body.file_faces, 3);
        assert_eq!(body.body.face_count(), 4, "{order}: the band should split in two");
        assert_eq!(body.body.unmeshed_faces(), 0);
    }
}
