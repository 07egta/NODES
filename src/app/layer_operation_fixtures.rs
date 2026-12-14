//! Independent operation sequences against the actual session layer API.
use super::*;

#[test]
fn inherited_visibility_and_lock_truth_table() {
    let mut graph = Graph::default();
    let node = graph.add(NodeKind::Number, [0., 0.]).unwrap();
    let sibling = graph.add(NodeKind::Number, [1., 0.]).unwrap();
    let original = graph.clone();
    let mut layers = Layers::default();
    let parent = layers.book.add("親", None).unwrap();
    let child = layers.book.add("子", Some(parent)).unwrap();
    let grandchild = layers.book.add("孫", Some(child)).unwrap();
    let other = layers.book.add("別", None).unwrap();
    assert!(
        layers
            .book
            .assign(&graph, &BTreeSet::from([node]), grandchild)
    );
    assert!(
        layers
            .book
            .assign(&graph, &BTreeSet::from([sibling]), other)
    );

    for parent_visible in [false, true] {
        for parent_locked in [false, true] {
            for child_visible in [false, true] {
                for child_locked in [false, true] {
                    layers.book.set_flags(
                        &BTreeSet::from([parent]),
                        Some(parent_visible),
                        Some(parent_locked),
                    );
                    layers.book.set_flags(
                        &BTreeSet::from([child]),
                        Some(child_visible),
                        Some(child_locked),
                    );
                    let expected_visible = parent_visible && child_visible;
                    let expected_selectable = expected_visible && !parent_locked && !child_locked;
                    assert_eq!(layers.visible(node), expected_visible);
                    assert_eq!(layers.selectable(node), expected_selectable);
                    assert!(layers.visible(sibling));
                    assert!(layers.selectable(sibling));
                    assert!(layers.book.layers[&grandchild].visible);
                    assert!(!layers.book.layers[&grandchild].locked);
                }
            }
        }
    }
    assert_eq!(graph, original);
}

#[test]
fn panel_selection_replaces_only_with_live_selectable_direct_members() {
    let mut graph = Graph::default();
    let parent_node = graph.add(NodeKind::Number, [0., 0.]).unwrap();
    let child_node = graph.add(NodeKind::Number, [1., 0.]).unwrap();
    let unrelated = graph.add(NodeKind::Number, [2., 0.]).unwrap();
    let original = graph.clone();
    let mut layers = Layers::default();
    let parent = layers.book.add("親", None).unwrap();
    let child = layers.book.add("子", Some(parent)).unwrap();
    layers
        .book
        .assign(&graph, &BTreeSet::from([parent_node]), parent);
    layers
        .book
        .assign(&graph, &BTreeSet::from([child_node]), child);

    layers.chosen = BTreeSet::from([parent]);
    let mut selection = BTreeSet::from([unrelated, u64::MAX]);
    assert!(layers.select_chosen_nodes(&graph, &mut selection));
    assert_eq!(selection, BTreeSet::from([parent_node]));
    assert!(!layers.select_chosen_nodes(&graph, &mut selection));

    layers.chosen.insert(child);
    assert!(layers.select_chosen_nodes(&graph, &mut selection));
    assert_eq!(selection, BTreeSet::from([parent_node, child_node]));

    layers
        .book
        .set_flags(&BTreeSet::from([child]), None, Some(true));
    assert!(layers.visible(child_node));
    assert!(!layers.selectable(child_node));
    assert!(layers.select_chosen_nodes(&graph, &mut selection));
    assert_eq!(selection, BTreeSet::from([parent_node]));

    layers
        .book
        .set_flags(&BTreeSet::from([parent]), Some(false), None);
    assert!(layers.select_chosen_nodes(&graph, &mut selection));
    assert!(selection.is_empty());
    assert!(!layers.select_chosen_nodes(&graph, &mut selection));

    layers
        .book
        .set_flags(&BTreeSet::from([parent]), Some(true), None);
    assert!(layers.select_chosen_nodes(&graph, &mut selection));
    assert_eq!(selection, BTreeSet::from([parent_node]));

    layers
        .book
        .set_flags(&BTreeSet::from([child]), None, Some(false));
    assert!(layers.select_chosen_nodes(&graph, &mut selection));
    assert_eq!(selection, BTreeSet::from([parent_node, child_node]));
    assert_eq!(graph, original);
}

#[test]
fn reparent_and_default_assignment_refresh_effective_state() {
    let mut graph = Graph::default();
    let node = graph.add(NodeKind::Number, [0., 0.]).unwrap();
    let original = graph.clone();
    let mut layers = Layers::default();
    let hidden = layers.book.add("非表示", None).unwrap();
    let locked = layers.book.add("ロック", None).unwrap();
    let child = layers.book.add("子", Some(hidden)).unwrap();
    layers
        .book
        .set_flags(&BTreeSet::from([hidden]), Some(false), None);
    layers
        .book
        .set_flags(&BTreeSet::from([locked]), None, Some(true));
    let nodes = BTreeSet::from([node]);
    assert!(layers.book.assign(&graph, &nodes, child));
    assert!(!layers.visible(node));
    assert!(!layers.selectable(node));

    assert!(layers.book.move_to(child, Some(locked)).unwrap());
    assert!(layers.visible(node));
    assert!(!layers.selectable(node));
    assert!(layers.book.move_to(child, None).unwrap());
    assert!(layers.visible(node));
    assert!(layers.selectable(node));

    layers
        .book
        .set_flags(&BTreeSet::from([DEFAULT_LAYER]), None, Some(true));
    assert!(layers.book.assign(&graph, &nodes, DEFAULT_LAYER));
    assert!(layers.visible(node));
    assert!(!layers.selectable(node));
    assert!(!layers.book.assign(&graph, &nodes, DEFAULT_LAYER));
    layers
        .book
        .set_flags(&BTreeSet::from([DEFAULT_LAYER]), None, Some(false));
    assert!(layers.selectable(node));
    assert_eq!(graph, original);
}
