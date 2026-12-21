//! Read-only inspection of an already published Tree. No retained Values or paths.
use nodes::model::{DataType, Tree, Value};
use std::fmt::Write;

const KINDS: [DataType; 13] = [
    DataType::Number,
    DataType::Point,
    DataType::Curve,
    DataType::Mesh,
    DataType::Surface,
    DataType::Solid,
    DataType::Brep,
    DataType::Cage,
    DataType::Gcode,
    DataType::Plane,
    DataType::Path,
    DataType::Null,
    DataType::Text,
];

#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Summary {
    pub(super) branches: usize,
    pub(super) items: usize,
    pub(super) empty_branches: usize,
    pub(super) counts: [usize; KINDS.len()],
}

impl Summary {
    /// Exact counts, O(branches + items) time and constant auxiliary space.
    /// Geometry payloads are never traversed, cloned, or retained.
    pub(super) fn from_tree(tree: &Tree) -> Self {
        let mut summary = Self {
            branches: tree.branches.len(),
            ..Self::default()
        };
        for values in tree.branches.values() {
            summary.items += values.len();
            if values.is_empty() {
                summary.empty_branches += 1;
            }
            for value in values {
                let index = match value {
                    Value::Number(_) => 0,
                    Value::Point(_) => 1,
                    Value::Curve(_) => 2,
                    Value::Mesh(_) => 3,
                    Value::Surface(_) => 4,
                    Value::Solid(_) => 5,
                    Value::Brep(_) => 6,
                    Value::Cage(_) => 7,
                    Value::Gcode(_) => 8,
                    Value::Plane(_) => 9,
                    Value::Path(_) => 10,
                    Value::Null => 11,
                    Value::Text(_) => 12,
                };
                summary.counts[index] += 1;
            }
        }
        summary
    }

    pub(super) fn kind_text(&self) -> String {
        let mut text = String::from("型（全要素）: ");
        if self.items == 0 {
            text.push_str("値なし");
            return text;
        }
        let mut separator = "";
        for (kind, count) in KINDS.into_iter().zip(self.counts) {
            if count != 0 {
                write!(&mut text, "{separator}{} {count}", kind.label())
                    .expect("writing into String");
                separator = " · ";
            }
        }
        text
    }
}

/// Only for the compact hover. Pinned inspection retains the exact path.
pub(super) fn path_preview(path: &[u32]) -> String {
    const LIMIT: usize = 4;
    let mut text = String::from("{");
    for (index, component) in path.iter().take(LIMIT).enumerate() {
        if index != 0 {
            text.push(';');
        }
        write!(&mut text, "{component}").expect("writing into String");
    }
    if path.len() > LIMIT {
        text.push_str(";…");
    }
    text.push('}');
    if path.len() > LIMIT {
        write!(&mut text, " ({} 段)", path.len()).expect("writing into String");
    }
    text
}
