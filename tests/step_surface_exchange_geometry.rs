use nodes::kernel_bridge as kb;
const HEAD: &str = "ISO-10303-21;\nHEADER;\nFILE_DESCRIPTION((''),'2;1');\nFILE_NAME('t','',(''),(''),'','hand','');\nFILE_SCHEMA(('AUTOMOTIVE_DESIGN { 1 0 10303 214 1 1 1 1 }'));\nENDSEC;\nDATA;\n";

const TAIL: &str = "ENDSEC;\nEND-ISO-10303-21;\n";

fn shallow_cylinder_patch_at_radius(sense: bool, outer: bool, r: f64) -> String {
    let (angle, h) = (6.0 / r, 7.0);
    let (x, y) = (10.0 + r * (angle.cos() - 1.0), r * angle.sin());
    let origin = 10.0 - r;
    let bound = if outer {
        "FACE_OUTER_BOUND"
    } else {
        "FACE_BOUND"
    };
    let sense = if sense { "T" } else { "F" };
    format!(
        "{HEAD}
#1=CARTESIAN_POINT('',({origin},0.,0.));
#2=DIRECTION('',(0.,0.,1.));
#3=DIRECTION('',(1.,0.,0.));
#4=AXIS2_PLACEMENT_3D('',#1,#2,#3);
#5=CYLINDRICAL_SURFACE('',#4,{r});
#6=CARTESIAN_POINT('',(10.,0.,0.));
#7=CARTESIAN_POINT('',({x},{y},0.));
#8=CARTESIAN_POINT('',({x},{y},{h}));
#9=CARTESIAN_POINT('',(10.,0.,{h}));
#10=VERTEX_POINT('',#6);
#11=VERTEX_POINT('',#7);
#12=VERTEX_POINT('',#8);
#13=VERTEX_POINT('',#9);
#14=CIRCLE('',#4,{r});
#15=CARTESIAN_POINT('',({origin},0.,{h}));
#16=AXIS2_PLACEMENT_3D('',#15,#2,#3);
#17=CIRCLE('',#16,{r});
#18=VECTOR('',#2,1.);
#19=LINE('',#7,#18);
#20=LINE('',#6,#18);
#21=EDGE_CURVE('',#10,#11,#14,.T.);
#22=EDGE_CURVE('',#11,#12,#19,.T.);
#23=EDGE_CURVE('',#12,#13,#17,.F.);
#24=EDGE_CURVE('',#13,#10,#20,.F.);
#25=ORIENTED_EDGE('',*,*,#21,.T.);
#26=ORIENTED_EDGE('',*,*,#22,.T.);
#27=ORIENTED_EDGE('',*,*,#23,.T.);
#28=ORIENTED_EDGE('',*,*,#24,.T.);
#29=EDGE_LOOP('',(#25,#26,#27,#28));
#30={bound}('',#29,.T.);
#31=ADVANCED_FACE('',(#30),#5,.{sense}.);
#32=OPEN_SHELL('',(#31));
#33=SHELL_BASED_SURFACE_MODEL('Strip',(#32));
#34=SHAPE_REPRESENTATION('',(#33),$);
{TAIL}"
    )
}

fn permute_frame(text: &str) -> String {
    text.lines()
        .map(|line| {
            if !(line.contains("=CARTESIAN_POINT(") || line.contains("=DIRECTION(")) {
                return line.to_owned();
            }
            let (lead, rest) = line.rsplit_once(",(").unwrap();
            let (coords, trail) = rest.split_once(')').unwrap();
            let c: Vec<f64> = coords.split(',').map(|x| x.parse().unwrap()).collect();
            // A non-axis-aligned, positive-determinant rigid rotation (3-4-5)
            // followed by cycling the axes.
            let ux = 0.6 * c[0] - 0.8 * c[1];
            let uy = 0.8 * c[0] + 0.6 * c[1];
            format!("{lead},({},{ux},{uy}){trail}", c[2])
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn cylindrical_sheet_keeps_radius_trim_and_open_classification_after_write() {
    let go = || false;
    for radius in [3000., 188_980.] {
        for rotate in [false, true] {
            let original = shallow_cylinder_patch_at_radius(true, true, radius);
            let original = if rotate {
                permute_frame(&original)
            } else {
                original
            };
            let b = kb::step_import(&original, &go).unwrap().pop().unwrap();
            for shift in [0., 65_536.] {
                let v = if shift == 0. {
                    b.clone()
                } else {
                    kb::translate(&b, [shift, -shift, shift / 2.], &go).unwrap()
                };
                let text = kb::step_export(&[&v], &go).unwrap();
                assert!(text.contains("CYLINDRICAL_SURFACE") && text.contains("OPEN_SHELL"));
                let doc = kb::step_import_document(&text, &go).unwrap();
                assert_eq!((doc.bodies.len(), doc.warnings.len()), (1, 0));
                let reopened = kb::step_import(&text, &go).unwrap().pop().unwrap();
                assert_eq!(
                    (
                        reopened.face_count(),
                        reopened.edge_count(),
                        reopened.native_is_closed(),
                        reopened.volume()
                    ),
                    (1, 4, false, None)
                );
                let m = solidcraft_kernel::measure(reopened.body()).unwrap();
                assert!(
                    (m.area - 42.).abs() < 0.00001,
                    "{radius},{rotate},{shift}: {m:?}"
                );
            }
        }
    }
}

#[test]
fn tilted_step_open_hole_area_is_independent_of_face_bound_order() {
    let go = || false;
    for source in [
        include_str!("fixtures/step/tilted-normal.step"),
        include_str!("fixtures/step/tilted-swapped.step"),
    ] {
        let d = kb::step_import_document(source, &go).unwrap();
        assert_eq!((d.bodies.len(), d.warnings.len()), (1, 0));
        let b = kb::step_import(source, &go).unwrap().pop().unwrap();
        let text = kb::step_export(&[&b], &go).unwrap();
        for b in [b, kb::step_import(&text, &go).unwrap().pop().unwrap()] {
            assert_eq!(
                (
                    b.face_count(),
                    b.edge_count(),
                    b.native_is_closed(),
                    b.volume()
                ),
                (1, 8, false, None)
            );
            assert!((solidcraft_kernel::measure(b.body()).unwrap().area - 68.).abs() < 1e-8);
        }
    }
}
