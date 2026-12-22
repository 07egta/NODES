//! Read-only aggregation for the existing CAD/node Inspector selection.
//! A missing attribute differs from an explicit value and from a declared default.
//! Never writes to Graph, Node, persistence, or history.
use nodes::model::{Graph, Node, NodeId};
use std::collections::BTreeSet;

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum DisplayValue {
    Common(String),
    Mixed,
    Missing,
    Partial(usize, usize),
}

impl DisplayValue {
    pub(crate) fn label(&self) -> String {
        match self {
            Self::Common(value) => value.clone(),
            Self::Mixed => "異なる値".into(),
            Self::Missing => "属性なし".into(),
            Self::Partial(present, total) => format!("一部なし ({present}/{total})"),
        }
    }
}

/// Selected nodes are looked up through the graph's existing property API;
/// stale selection IDs cannot impersonate live CAD objects.
pub(crate) fn selected_properties(
    graph: &Graph,
    selected: &BTreeSet<NodeId>,
) -> Vec<(&'static str, DisplayValue)> {
    let nodes: Vec<&Node> = selected.iter().filter_map(|id| graph.node(*id)).collect();
    if nodes.len() < 2 {
        return Vec::new();
    }
    let mut result = vec![
        (
            "種類",
            common(&nodes, |n| Some(n.kind.spec().label.to_owned())),
        ),
        ("表示名", common(&nodes, |n| Some(n.name.clone()))),
        (
            "3Dプレビュー",
            common(&nodes, |n| {
                Some(if n.preview { "表示" } else { "非表示" }.into())
            }),
        ),
        (
            "有効状態",
            common(&nodes, |n| Some(if n.off { "無効" } else { "有効" }.into())),
        ),
    ];
    // Include only declared numeric attributes. A value absent from a declared
    // input uses the same resolved default as evaluation (nested definitions
    // included); truly absent or required attributes stay missing.
    let mut keys = BTreeSet::new();
    for node in &nodes {
        for (index, input) in node.kind.spec().inputs.iter().enumerate() {
            if nodes::cluster::input_default(graph, node, index, input).is_some() {
                keys.insert(input.key);
            }
        }
    }
    for key in keys {
        let value = common(&nodes, |node| {
            let (index, spec) = node
                .kind
                .spec()
                .inputs
                .iter()
                .enumerate()
                .find(|(_, input)| input.key == key)?;
            let default = nodes::cluster::input_default(graph, node, index, spec)?;
            let value = node.params.get(key).copied().unwrap_or(default);
            Some(format!("{value}"))
        });
        result.push((key, value));
    }
    result
}

fn common(nodes: &[&Node], value: impl Fn(&Node) -> Option<String>) -> DisplayValue {
    let values: Vec<Option<String>> = nodes.iter().map(|node| value(node)).collect();
    let present: Vec<&String> = values.iter().filter_map(Option::as_ref).collect();
    if present.is_empty() {
        DisplayValue::Missing
    } else if present.len() != nodes.len() {
        DisplayValue::Partial(present.len(), nodes.len())
    } else if present.iter().all(|other| *other == present[0]) {
        DisplayValue::Common(present[0].clone())
    } else {
        DisplayValue::Mixed
    }
}

pub(crate) fn show(ui: &mut eframe::egui::Ui, graph: &Graph, selected: &BTreeSet<NodeId>) {
    let rows = selected_properties(graph, selected);
    if rows.is_empty() {
        return;
    }
    ui.collapsing(
        "選択したオブジェクトの共通属性（表示のみ）",
        |ui| {
            eframe::egui::Grid::new("cad_multi_properties")
                .striped(true)
                .show(ui, |ui| {
                    for (key, state) in rows {
                        ui.label(key);
                        let label = state.label();
                        ui.label(&label).on_hover_text(match state {
                            DisplayValue::Common(_) => "選択したすべてのオブジェクトで共通",
                            DisplayValue::Mixed => "選択したオブジェクト間で値が異なります",
                            DisplayValue::Missing => "選択したオブジェクトにこの属性がありません",
                            DisplayValue::Partial(_, _) => {
                                "一部のオブジェクトにはこの属性がありません"
                            }
                        });
                        ui.end_row();
                    }
                });
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use nodes::model::NodeKind;

    fn fixture(kinds: &[NodeKind]) -> (Graph, BTreeSet<NodeId>) {
        let mut graph = Graph::default();
        let ids = kinds
            .iter()
            .map(|kind| graph.add(*kind, [0., 0.]).unwrap())
            .collect();
        (graph, ids)
    }
    fn state(graph: &Graph, selected: &BTreeSet<NodeId>, key: &str) -> DisplayValue {
        selected_properties(graph, selected)
            .into_iter()
            .find(|(name, _)| *name == key)
            .unwrap()
            .1
    }
    #[test]
    fn common_and_mixed_values_use_existing_graph_properties() {
        let (mut graph, ids) = fixture(&[NodeKind::Number, NodeKind::Number]);
        assert_eq!(
            state(&graph, &ids, "種類"),
            DisplayValue::Common("数値".into())
        );
        assert!(matches!(
            state(&graph, &ids, "value"),
            DisplayValue::Common(_)
        ));
        let second = *ids.iter().next_back().unwrap();
        graph
            .node_mut(second)
            .unwrap()
            .params
            .insert("value".into(), 19.);
        assert_eq!(state(&graph, &ids, "value"), DisplayValue::Mixed);
        assert_eq!(
            state(&graph, &ids, "有効状態"),
            DisplayValue::Common("有効".into())
        );
    }
    #[test]
    fn missing_attribute_and_different_kinds_are_distinguished() {
        let (graph, ids) = fixture(&[NodeKind::Number, NodeKind::Box]);
        assert_eq!(state(&graph, &ids, "種類"), DisplayValue::Mixed);
        assert_eq!(state(&graph, &ids, "value"), DisplayValue::Partial(1, 2));
    }
    #[test]
    fn selection_cleared_or_single_selected_has_no_bulk_properties() {
        let (graph, mut ids) = fixture(&[NodeKind::Number, NodeKind::Number]);
        ids.clear();
        assert!(selected_properties(&graph, &ids).is_empty());
        ids.insert(graph.nodes[0].id);
        assert!(selected_properties(&graph, &ids).is_empty());
    }
    #[test]
    fn stale_ids_and_preview_state_never_mutate_graph() {
        let (mut graph, mut ids) = fixture(&[NodeKind::Number, NodeKind::Number]);
        let before = graph.clone();
        assert!(!selected_properties(&graph, &ids).is_empty());
        assert_eq!(graph, before);
        graph.nodes[0].preview = false;
        assert_eq!(state(&graph, &ids, "3Dプレビュー"), DisplayValue::Mixed);
        ids.insert(u64::MAX);
        assert_eq!(state(&graph, &ids, "3Dプレビュー"), DisplayValue::Mixed);
    }
}
