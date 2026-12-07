//! Read-only bridge to the independent SDK contract; does not register nodes.
#[path = "../sdk/rust/src/lib.rs"]
mod contract;

pub use contract::*;

pub fn native_atom_type(kind: crate::model::DataType) -> Option<AtomType> {
    match kind {
        crate::model::DataType::Number => Some(AtomType::Number),
        crate::model::DataType::Point => Some(AtomType::Point),
        _ => None,
    }
}

pub fn native_access(access: crate::node_access::InputAccess) -> Option<Access> {
    use crate::node_access::InputAccess;
    match access {
        InputAccess::Item => Some(Access::Item),
        InputAccess::List => Some(Access::List),
        InputAccess::Tree => Some(Access::Tree),
        InputAccess::FirstItem | InputAccess::SingleItem | InputAccess::Custom => None,
    }
}
