//! Canvas annotations stored in a work: coloured groups behind nodes and free text notes.
//!
//! They never affect evaluation. Old `.morph` files have neither (both fields use
//! `#[serde(default)]`), and empty lists are not written, so files without annotations
//! stay byte-for-byte compatible with older versions of the app.
use crate::model::{Graph, MAX_NODES, NodeId};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

pub const MAX_GROUPS: usize = 256;
pub const MAX_NOTES: usize = 256;
/// Bytes, UTF-8. Long enough for a paragraph of Japanese text.
pub const MAX_NOTE_BYTES: usize = 4_096;
pub const MAX_GROUP_NAME_BYTES: usize = 256;
pub const MAX_GROUP_DESCRIPTION_BYTES: usize = 4_096;
pub const MAX_NOTE_TITLE_BYTES: usize = 256;

/// Colours offered for groups (soft tints; drawn translucent behind the cards).
pub const GROUP_COLORS: [[u8; 3]; 6] = [
    [92, 160, 140],
    [96, 140, 200],
    [200, 150, 80],
    [170, 120, 200],
    [210, 110, 110],
    [130, 140, 150],
];

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Group {
    pub name: String,
    pub color: [u8; 3],
    /// Member node ids. Ids of deleted nodes are tolerated (ignored when drawing) and
    /// removed by [`prune`].
    pub nodes: Vec<NodeId>,
    /// Optional design explanation; not part of graph evaluation.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    /// Hide member cards and their wires in the canvas only.
    #[serde(default, skip_serializing_if = "is_false")]
    pub collapsed: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Note {
    pub text: String,
    /// Top-left corner in canvas (world) coordinates.
    pub position: [f32; 2],
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub title: String,
}

/// `skip_serializing_if` helper for boolean flags that default to `false`.
pub fn is_false(value: &bool) -> bool {
    !*value
}

/// Size caps and basic sanity for hostile files. Called from `Graph::validate`.
pub fn validate(graph: &Graph) -> Result<(), String> {
    if graph.groups.len() > MAX_GROUPS {
        return Err(format!("グループは {MAX_GROUPS} 個までです。"));
    }
    if graph.notes.len() > MAX_NOTES {
        return Err(format!("メモは {MAX_NOTES} 個までです。"));
    }
    for group in &graph.groups {
        if group.name.len() > MAX_GROUP_NAME_BYTES || group.name.contains('\0') {
            return Err("グループ名が長すぎるか、使えない文字が含まれています。".into());
        }
        if group.description.len() > MAX_GROUP_DESCRIPTION_BYTES || group.description.contains('\0')
        {
            return Err("グループの説明が長すぎるか、使えない文字が含まれています。".into());
        }
        if group.nodes.len() > MAX_NODES {
            return Err(format!(
                "1 つのグループに入れられるノードは {MAX_NODES} 個までです。"
            ));
        }
    }
    for note in &graph.notes {
        if note.title.len() > MAX_NOTE_TITLE_BYTES || note.title.contains('\0') {
            return Err("メモの見出しが長すぎるか、使えない文字が含まれています。".into());
        }
        if note.text.len() > MAX_NOTE_BYTES || note.text.contains('\0') {
            return Err(format!(
                "メモが長すぎるか、使えない文字が含まれています（上限 {MAX_NOTE_BYTES} バイト）。"
            ));
        }
        if !note
            .position
            .iter()
            .all(|v| v.is_finite() && v.abs() <= 1_000_000.)
        {
            return Err("メモの位置が無効です。".into());
        }
    }
    Ok(())
}

/// Drop ids of nodes that no longer exist, then groups that became empty.
pub fn prune(graph: &mut Graph) {
    let live: BTreeSet<NodeId> = graph.nodes.iter().map(|n| n.id).collect();
    for group in &mut graph.groups {
        group.nodes.retain(|id| live.contains(id));
    }
    graph.groups.retain(|g| !g.nodes.is_empty());
}

/// Create a group from `ids` (existing, de-duplicated). Returns its index.
pub fn add_group(graph: &mut Graph, ids: &[NodeId], name: &str) -> Result<usize, String> {
    if graph.groups.len() >= MAX_GROUPS {
        return Err(format!("グループは {MAX_GROUPS} 個までです。"));
    }
    let live: BTreeSet<NodeId> = graph.nodes.iter().map(|n| n.id).collect();
    let members: BTreeSet<NodeId> = ids.iter().copied().filter(|id| live.contains(id)).collect();
    if members.is_empty() {
        return Err("グループにするノードを選んでください。".into());
    }
    let name: String = truncate_bytes(name, MAX_GROUP_NAME_BYTES);
    let color = GROUP_COLORS[graph.groups.len() % GROUP_COLORS.len()];
    graph.groups.push(Group {
        name,
        color,
        nodes: members.into_iter().collect(),
        description: String::new(),
        collapsed: false,
    });
    Ok(graph.groups.len() - 1)
}

/// An explicit edit of the membership of one existing group.
#[derive(Clone, Copy)]
pub enum MembershipEdit {
    Add,
    Remove,
}

/// Edit only the addressed group's live membership. No-op edits leave the
/// original representation untouched. The last removal dissolves the group,
/// matching the existing prune policy; it never deletes a node or connection.
pub fn edit_group_members(
    graph: &mut Graph,
    index: usize,
    ids: &BTreeSet<NodeId>,
    edit: MembershipEdit,
) -> bool {
    let Some(group) = graph.groups.get(index) else {
        return false;
    };
    let live: BTreeSet<_> = graph.nodes.iter().map(|node| node.id).collect();
    let selected: BTreeSet<_> = ids.intersection(&live).copied().collect();
    let before: BTreeSet<_> = group
        .nodes
        .iter()
        .copied()
        .filter(|id| live.contains(id))
        .collect();
    let mut after = before.clone();
    match edit {
        MembershipEdit::Add => after.extend(selected),
        MembershipEdit::Remove => after.retain(|id| !selected.contains(id)),
    }
    if after == before || after.len() > MAX_NODES {
        return false;
    }
    if after.is_empty() {
        graph.groups.remove(index);
    } else {
        graph.groups[index].nodes = after.into_iter().collect();
    }
    true
}

/// Remove one legacy empty group (including groups with only stale IDs).
/// A live group or an invalid index is never removed by this operation.
pub fn delete_empty_group(graph: &mut Graph, index: usize) -> bool {
    let Some(group) = graph.groups.get(index) else {
        return false;
    };
    let live: BTreeSet<_> = graph.nodes.iter().map(|node| node.id).collect();
    if group.nodes.iter().any(|id| live.contains(id)) {
        return false;
    }
    graph.groups.remove(index);
    true
}

/// Remove every group that holds one of `ids` (the nodes themselves stay).
/// Returns how many groups were removed.
pub fn ungroup(graph: &mut Graph, ids: &[NodeId]) -> usize {
    let target: BTreeSet<NodeId> = ids.iter().copied().collect();
    let before = graph.groups.len();
    graph
        .groups
        .retain(|g| !g.nodes.iter().any(|id| target.contains(id)));
    before - graph.groups.len()
}

/// Add a note at `position`. Returns its index.
pub fn add_note(graph: &mut Graph, text: &str, position: [f32; 2]) -> Result<usize, String> {
    if graph.notes.len() >= MAX_NOTES {
        return Err(format!("メモは {MAX_NOTES} 個までです。"));
    }
    if !position
        .iter()
        .all(|v| v.is_finite() && v.abs() <= 1_000_000.)
    {
        return Err("メモの位置が無効です。".into());
    }
    graph.notes.push(Note {
        text: truncate_bytes(text, MAX_NOTE_BYTES),
        position,
        title: String::new(),
    });
    Ok(graph.notes.len() - 1)
}

/// The union of folded groups' live members. Overlapping groups hide shared
/// cards until every folded group containing them has been expanded.
pub fn collapsed_members(graph: &Graph) -> BTreeSet<NodeId> {
    if !graph.groups.iter().any(|group| group.collapsed) {
        return BTreeSet::new();
    }
    let live: BTreeSet<_> = graph.nodes.iter().map(|node| node.id).collect();
    graph
        .groups
        .iter()
        .filter(|group| group.collapsed)
        .flat_map(|group| group.nodes.iter().copied())
        .filter(|id| live.contains(id))
        .collect()
}

/// Cut a string to at most `max` bytes on a character boundary.
pub fn truncate_bytes(text: &str, max: usize) -> String {
    let mut out = String::new();
    for c in text.chars() {
        if c == '\0' {
            continue;
        }
        if out.len() + c.len_utf8() > max {
            break;
        }
        out.push(c);
    }
    out
}

#[cfg(test)]
mod ungroup_tests {
    use super::*;
    use crate::model::{Graph, NodeKind};

    #[test]
    fn ungroup_removes_only_groups_that_hold_a_selected_node() {
        let mut graph = Graph::default();
        let a = graph.add(NodeKind::Number, [0., 0.]).unwrap();
        let b = graph.add(NodeKind::Number, [0., 200.]).unwrap();
        add_group(&mut graph, &[a], "left").unwrap();
        add_group(&mut graph, &[b], "right").unwrap();
        assert_eq!(ungroup(&mut graph, &[a]), 1);
        assert_eq!(graph.groups.len(), 1);
        assert_eq!(graph.groups[0].name, "right");
        assert_eq!(ungroup(&mut graph, &[a]), 0);
    }
}
