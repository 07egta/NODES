use super::*;
use crate::history::{EdgeProv, FaceProv};

#[test]
fn exact_merge_aliases_and_sticky_split_ambiguity() -> Result<()> {
    let a = Entity::Face(0);
    let b = Entity::Face(1);
    let origin = |face| FaceOrigin::Face { operand: 0, face };
    let history = History {
        operands: 1,
        faces: vec![FaceProv { origins: vec![origin(1), origin(0), origin(0)], change: Change::Merged }],
        edges: vec![EdgeProv { faces: vec![0], origins: vec![] }],
    };
    let links = history_links(&history)?;
    assert_eq!(links.resolve(a), Resolution::Resolved(a));
    assert_eq!(links.resolve(b), Resolution::Resolved(a));
    assert_eq!(links.resolve(Entity::Face(2)), Resolution::Deleted);
    assert_eq!(links.carry(&Resolution::Ambiguous(vec![a, b])), Resolution::Ambiguous(vec![a]));
    assert_eq!(links.carry(&Resolution::Deleted), Resolution::Deleted);
    assert_eq!(links.carry(&Resolution::Unverified), Resolution::Unverified);
    Ok(())
}

