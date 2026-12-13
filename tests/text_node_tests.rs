//! End-to-end text-node regression tests. No Rhino runtime is required.

use nodes::engine::Evaluator;
use nodes::model::{Graph, NodeId, NodeKind as K, Tree, Value};
use nodes::node_access::{InputAccess, for_input};

fn add(graph: &mut Graph, kind: K) -> NodeId {
    graph.add(kind, [0., 0.]).unwrap()
}

fn panel(graph: &mut Graph, text: &str) -> NodeId {
    let id = add(graph, K::TextPanel);
    graph.node_mut(id).unwrap().script = text.to_owned();
    id
}

fn set(graph: &mut Graph, id: NodeId, key: &str, value: f64) {
    graph.node_mut(id).unwrap().params.insert(key.into(), value);
}

fn texts(tree: &Tree) -> Vec<String> {
    tree.branches
        .values()
        .flatten()
        .map(|value| match value {
            Value::Text(text) => text.to_string(),
            other => panic!("expected text, got {other:?}"),
        })
        .collect()
}

fn numbers(tree: &Tree) -> Vec<f64> {
    tree.branches
        .values()
        .flatten()
        .map(|value| value.number().unwrap())
        .collect()
}

#[test]
fn registered_text_adapters_have_stable_ids_and_access() {
    for (kind, id) in [
        (K::TextJoinList, "text_join_list"),
        (K::TextSubstring, "text_substring"),
        (K::TextMatch, "text_match"),
        (K::TextTrim, "text_trim"),
        (K::TextFormatList, "text_format_list"),
    ] {
        assert!(K::all().contains(&kind));
        assert_eq!(serde_json::to_string(&kind).unwrap(), format!("\"{id}\""));
        assert!(!kind.spec().inputs.is_empty());
    }
    assert_eq!(for_input(K::TextJoinList, 0), Some(InputAccess::List));
    assert_eq!(for_input(K::TextJoinList, 1), Some(InputAccess::FirstItem));
    assert_eq!(for_input(K::TextFormatList, 0), Some(InputAccess::List));
    assert_eq!(
        for_input(K::TextFormatList, 1),
        Some(InputAccess::FirstItem)
    );
}

#[test]
fn unicode_split_join_and_indexed_format_in_one_graph() {
    let mut graph = Graph::default();
    let text = panel(&mut graph, "日本、。🙂、");
    let separators = panel(&mut graph, "、。");
    let split = add(&mut graph, K::TextSplit);
    graph.connect(text, split, "text").unwrap();
    graph.connect(separators, split, "separator").unwrap();
    set(&mut graph, split, "mode", 1.);
    let separator = panel(&mut graph, "|");
    let join = add(&mut graph, K::TextJoinList);
    graph.connect(split, join, "texts").unwrap();
    graph.connect(separator, join, "separator").unwrap();
    let template = panel(&mut graph, "{2}/{0}/{1}");
    let format = add(&mut graph, K::TextFormatList);
    graph.connect(split, format, "values").unwrap();
    graph.connect(template, format, "template").unwrap();
    let evaluation = Evaluator::default().evaluate(&graph, &|| false);
    assert_eq!(
        texts(evaluation.outputs[&split].as_ref().unwrap()),
        ["日本", "", "🙂", ""]
    );
    assert_eq!(
        texts(evaluation.outputs[&join].as_ref().unwrap()),
        ["日本||🙂|"]
    );
    assert_eq!(
        texts(evaluation.outputs[&format].as_ref().unwrap()),
        ["🙂/日本/"]
    );
}

#[test]
fn trim_substring_length_and_match_preserve_unicode_boundaries() {
    let mut graph = Graph::default();
    let input = panel(&mut graph, "\u{3000}日🙂É\n");
    let trim = add(&mut graph, K::TextTrim);
    graph.connect(input, trim, "text").unwrap();
    let fragment = add(&mut graph, K::TextSubstring);
    graph.connect(trim, fragment, "text").unwrap();
    set(&mut graph, fragment, "start", -2.);
    set(&mut graph, fragment, "count", 2.);
    let length = add(&mut graph, K::TextLength);
    graph.connect(fragment, length, "text").unwrap();
    set(&mut graph, length, "unit", 1.);
    let wildcard = panel(&mut graph, "?é");
    let regex = panel(&mut graph, r"^\p{So}\p{L}$");
    let matcher = add(&mut graph, K::TextMatch);
    graph.connect(fragment, matcher, "text").unwrap();
    graph.connect(wildcard, matcher, "wildcard").unwrap();
    graph.connect(regex, matcher, "regex").unwrap();
    set(&mut graph, matcher, "case", 0.);
    let evaluation = Evaluator::default().evaluate(&graph, &|| false);
    assert_eq!(
        texts(evaluation.outputs[&fragment].as_ref().unwrap()),
        ["🙂É"]
    );
    assert_eq!(numbers(evaluation.outputs[&length].as_ref().unwrap()), [3.]);
    assert_eq!(
        numbers(evaluation.outputs[&matcher].as_ref().unwrap()),
        [1.]
    );
}

#[test]
fn invalid_patterns_and_output_amplification_report_node_errors() {
    let mut graph = Graph::default();
    let text = panel(&mut graph, &"a".repeat(20_000));
    let pattern = panel(&mut graph, r"(a)\1");
    let wildcard = panel(&mut graph, "");
    let matcher = add(&mut graph, K::TextMatch);
    graph.connect(text, matcher, "text").unwrap();
    graph.connect(wildcard, matcher, "wildcard").unwrap();
    graph.connect(pattern, matcher, "regex").unwrap();
    let find = panel(&mut graph, "a");
    let replacement = panel(&mut graph, "日本");
    let replace = add(&mut graph, K::TextReplace);
    graph.connect(text, replace, "text").unwrap();
    graph.connect(find, replace, "from").unwrap();
    graph.connect(replacement, replace, "to").unwrap();
    let evaluation = Evaluator::default().evaluate(&graph, &|| false);
    assert!(evaluation.outputs[&matcher].is_err());
    assert!(evaluation.outputs[&replace].is_err());
}
