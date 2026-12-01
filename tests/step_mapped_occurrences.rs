use nodes::kernel_bridge::{step_import, step_import_document};

const MAPPED: &str = include_str!("fixtures/step/mapped-occurrences.step");

fn assert_same_geometry(text: &str) {
    let doc = step_import_document(text, &|| false).unwrap();
    assert!(doc.warnings.is_empty(), "{:?}", doc.warnings);
    assert_eq!(doc.tree.len(), 1);
    assert_eq!(doc.tree[0].bodies, [0, 1]);
    assert_eq!(doc.bodies.len(), 2);
    assert!(doc.bodies.iter().all(|b| b.closed && b.file_faces == 6));
    assert_eq!(doc.bodies[0].source_item, doc.bodies[1].source_item);

    let bodies = step_import(text, &|| false).unwrap();
    assert_eq!(bodies.len(), 2);
    for (b, want) in bodies.iter().zip([[20., 30.], [55., 65.]]) {
        let xs = b.preview().vertices.iter().map(|p| p[0]);
        let limits = xs.fold([f64::INFINITY, f64::NEG_INFINITY], |[lo, hi], x| {
            [lo.min(x), hi.max(x)]
        });
        assert_eq!(limits, want);
    }
}

#[test]
fn step_retains_both_placements_of_one_mapped_solid() {
    assert_same_geometry(MAPPED);
}

#[test]
fn step_suppresses_linked_aliases_without_suppressing_mapped_occurrences() {
    const TAIL: &str = "ENDSEC;\nEND-ISO-10303-21;";
    const ALIASES: &str = "#20135=SHAPE_REPRESENTATION('Linked parent',(#132),#9);
#20136=SHAPE_REPRESENTATION_RELATIONSHIP('','',#18,#20135);
#20137=SHAPE_REPRESENTATION('Linked source',(#124),#9);
#20138=SHAPE_REPRESENTATION_RELATIONSHIP('','',#125,#20137);";
    assert!(MAPPED.contains(TAIL));
    assert_same_geometry(&MAPPED.replace(TAIL, &format!("{ALIASES}\n{TAIL}")));
}
