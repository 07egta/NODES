//! Remote parameters (無線入力): a `RemoteSend` publishes its input under a name, and a
//! `RemoteReceive` outputs the value of the sender with the same name.
//!
//! The name lives in `Node::script`. A receiver has no wire to its sender, so
//! `Graph::topological_nodes` gives it a hidden dependency on the published value's source
//! (see `sources`). Ordering, levels, cache revisions and cycle checks then work unchanged.
use crate::model::*;
use std::collections::BTreeMap;

/// Kinds implemented in this module.
pub const KINDS: &[NodeKind] = &[NodeKind::RemoteSend, NodeKind::RemoteReceive];
/// Input port of a sender that carries the published value.
pub const VALUE_KEY: &str = "value";

pub fn is_kind(kind: NodeKind) -> bool {
    KINDS.contains(&kind)
}

pub fn spec(kind: NodeKind) -> &'static NodeSpec {
    match kind {
        NodeKind::RemoteSend => {
            static SPEC: NodeSpec = NodeSpec {
                label: "無線送信",
                category: "データ",
                description: "入力された値に送信名を付けて送ります。同じ名前の無線受信ノードが、この値を受け取ります。送信名は1つだけにしてください。",
                keywords: "remote send wireless publish broadcast 無線 送信 送る 名前",
                inputs: &[g(VALUE_KEY, "値", DataType::Any)],
                output: DataType::Any,
            };
            &SPEC
        }
        _ => {
            static SPEC: NodeSpec = NodeSpec {
                label: "無線受信",
                category: "データ",
                description: "同じ送信名の無線送信ノードから値を受け取ります。線をつながなくても値が届きます。送信名に合う送信ノードは1つだけにしてください。",
                keywords: "remote receive wireless subscribe 無線 受信 受ける 名前",
                inputs: &[],
                output: DataType::Any,
            };
            &SPEC
        }
    }
}

/// Change a channel without activating a circular hidden dependency.
/// Duplicate names remain a diagnostic, not a rejected edit.
pub fn set_channel(graph: &mut Graph, id: NodeId, channel: &str) -> Result<(), String> {
    let node = graph.node_mut(id).ok_or("無線ノードが見つかりません。")?;
    if !is_kind(node.kind) {
        return Err("無線送信または無線受信ノードを選んでください。".into());
    }
    if node.script == channel {
        return Ok(());
    }
    let previous = std::mem::replace(&mut node.script, channel.to_owned());
    if let Err(err) = graph.topological_order() {
        if let Some(node) = graph.node_mut(id) {
            node.script = previous;
        }
        return Err(err);
    }
    Ok(())
}

const SENDER_EMPTY: &str = "送信名を入力してください。";

// Keep a count as well as the first sender: duplicates are errors, including
// disabled and baked senders. A single-name scan remains useful to UI callers.
#[derive(Clone, Copy, Default)]
struct SenderMatch<'a> {
    first: Option<&'a Node>,
    count: usize,
}

impl<'a> SenderMatch<'a> {
    fn add(&mut self, sender: &'a Node) {
        if self.first.is_none() {
            self.first = Some(sender);
        }
        self.count += 1;
    }

    fn unique(self, name: &str) -> Result<&'a Node, String> {
        if name.trim().is_empty() {
            return Err(SENDER_EMPTY.into());
        }
        match (self.count, self.first) {
            (1, Some(sender)) => Ok(sender),
            (0, _) => Err(format!("送信名「{name}」の無線送信ノードがありません。")),
            (count, _) => Err(format!(
                "送信名「{name}」の無線送信ノードが{count}個あります。送信名は1つだけにしてください。"
            )),
        }
    }
}

fn scan_senders<'a>(graph: &'a Graph, name: &str) -> SenderMatch<'a> {
    let mut found = SenderMatch::default();
    for node in &graph.nodes {
        if node.kind == NodeKind::RemoteSend && node.script == name {
            found.add(node);
        }
    }
    found
}

/// A read-only index for one graph snapshot. The borrow prevents stale results
/// after channel, wire, baked-state, or disabled-state edits. Only sender
/// references and counts are kept, never cloned nodes or cached output trees.
pub(crate) struct RemoteIndex<'a> {
    graph: &'a Graph,
    senders: BTreeMap<&'a str, SenderMatch<'a>>,
}

impl<'a> RemoteIndex<'a> {
    pub(crate) fn new(graph: &'a Graph) -> Self {
        let mut senders: BTreeMap<&str, SenderMatch<'_>> = BTreeMap::new();
        for node in &graph.nodes {
            if node.kind == NodeKind::RemoteSend {
                senders.entry(node.script.as_str()).or_default().add(node);
            }
        }
        Self { graph, senders }
    }

    fn find(&self, name: &str) -> SenderMatch<'a> {
        self.senders.get(name).copied().unwrap_or_default()
    }

    pub(crate) fn sources(&self) -> BTreeMap<NodeId, NodeId> {
        if self.senders.is_empty() {
            return BTreeMap::new();
        }
        self.graph
            .nodes
            .iter()
            .filter(|node| node.kind == NodeKind::RemoteReceive && node.baked.is_none())
            .filter_map(|node| {
                let name = node.script.as_str();
                let found = self.find(name);
                if name.trim().is_empty() || found.count != 1 {
                    return None;
                }
                Some((node.id, published_source(found.first?)?))
            })
            .collect()
    }

    pub(crate) fn key_extra(&self, node: &Node) -> String {
        key_extra_with(node, self.find(&node.script))
    }

    pub(crate) fn evaluate(
        &self,
        node: &Node,
        outputs: &BTreeMap<NodeId, Result<Tree, String>>,
    ) -> Result<Tree, String> {
        evaluate_with(node, outputs, self.find(&node.script))
    }
}

/// The one sender a receiver reads, or the reason there is none.
pub fn sender_of<'a>(graph: &'a Graph, receiver: &Node) -> Result<&'a Node, String> {
    scan_senders(graph, &receiver.script).unique(&receiver.script)
}

/// A live sender publishes its input; a fixed sender publishes its own stored output.
fn published_source(sender: &Node) -> Option<NodeId> {
    if sender.baked.is_some() {
        Some(sender.id)
    } else {
        sender.inputs.get(VALUE_KEY).copied()
    }
}

/// Hidden dependency of each live receiver on the value's source.
/// A fixed receiver has no live dependency; fixed senders are themselves sources.
pub fn sources(graph: &Graph) -> BTreeMap<NodeId, NodeId> {
    RemoteIndex::new(graph).sources()
}

/// Failed dependencies that the canvas should attribute to a live remote link.
/// Index relevant sender names once; duplicate senders count even if disabled
/// or fixed, exactly as in `sender_of`.
pub fn failed_live_inputs(
    graph: &Graph,
    is_failed: &dyn Fn(NodeId) -> bool,
) -> BTreeMap<NodeId, NodeId> {
    let receivers: Vec<_> = graph
        .nodes
        .iter()
        .filter(|node| {
            node.kind == NodeKind::RemoteReceive
                && !node.off
                && node.baked.is_none()
                && !node.script.trim().is_empty()
                && is_failed(node.id)
        })
        .collect();
    if receivers.is_empty() {
        return BTreeMap::new();
    }
    let names: std::collections::BTreeSet<_> =
        receivers.iter().map(|node| node.script.as_str()).collect();
    let mut unique: BTreeMap<&str, Option<&Node>> = BTreeMap::new();
    for node in &graph.nodes {
        if node.kind == NodeKind::RemoteSend && names.contains(node.script.as_str()) {
            unique
                .entry(node.script.as_str())
                .and_modify(|sender| *sender = None)
                .or_insert(Some(node));
        }
    }
    receivers
        .into_iter()
        .filter_map(|node| {
            let sender = unique.get(node.script.as_str()).copied().flatten()?;
            if sender.off || sender.baked.is_some() {
                return None;
            }
            let source = published_source(sender)?;
            (source != node.id && is_failed(source)).then_some((node.id, source))
        })
        .collect()
}

/// Cache-key text: the name, plus the wiring state that the node's own inputs do not show
/// (sender count for a sender, sender disabled flag or error for a receiver).
pub fn key_extra(graph: &Graph, node: &Node) -> String {
    key_extra_with(node, scan_senders(graph, &node.script))
}

fn key_extra_with(node: &Node, found: SenderMatch<'_>) -> String {
    let state = match node.kind {
        NodeKind::RemoteReceive => match found.unique(&node.script) {
            Ok(sender) => format!("sender:{}", sender.off),
            Err(err) => err,
        },
        _ => found.count.to_string(),
    };
    format!("{}\u{1}{state}", node.script)
}

fn value_of(
    outputs: &BTreeMap<NodeId, Result<Tree, String>>,
    source: NodeId,
) -> Result<Tree, String> {
    match outputs.get(&source) {
        Some(Ok(tree)) => Ok(tree.clone()),
        Some(Err(_)) => {
            Err("送信側の入力にエラーがあります。上流の赤いノードを確認してください。".into())
        }
        None => Err("送信側の計算結果がありません。".into()),
    }
}

/// Evaluates a remote node. Called with the graph so it can find the other end by name.
pub fn evaluate(
    graph: &Graph,
    node: &Node,
    outputs: &BTreeMap<NodeId, Result<Tree, String>>,
) -> Result<Tree, String> {
    evaluate_with(node, outputs, scan_senders(graph, &node.script))
}

fn evaluate_with(
    node: &Node,
    outputs: &BTreeMap<NodeId, Result<Tree, String>>,
    found: SenderMatch<'_>,
) -> Result<Tree, String> {
    match node.kind {
        NodeKind::RemoteSend => {
            if node.script.trim().is_empty() {
                return Err(SENDER_EMPTY.into());
            }
            let count = found.count;
            if count > 1 {
                return Err(format!(
                    "送信名「{}」の無線送信ノードが{count}個あります。送信名は1つだけにしてください。",
                    node.script
                ));
            }
            let source = node
                .inputs
                .get(VALUE_KEY)
                .ok_or("無線送信ノードの「値」を接続してください。")?;
            value_of(outputs, *source)
        }
        _ => {
            let sender = found.unique(&node.script)?;
            if sender.off {
                return Ok(Tree::default());
            }
            let source = published_source(sender).ok_or_else(|| {
                format!(
                    "送信名「{}」の送信ノードの「値」を接続してください。",
                    node.script
                )
            })?;
            value_of(outputs, source)
        }
    }
}

#[cfg(test)]
mod channel_edit_tests {
    use super::*;
    use crate::persistence::{self, Project};

    #[test]
    fn cyclic_channel_change_keeps_the_graph_and_wires_saveable() -> Result<(), String> {
        let mut graph = Graph::default();
        let sender = graph.add(NodeKind::RemoteSend, [0., 0.])?;
        let receiver = graph.add(NodeKind::RemoteReceive, [0., 100.])?;
        let add = graph.add(NodeKind::Add, [200., 100.])?;
        set_channel(&mut graph, sender, "測定")?;
        set_channel(&mut graph, receiver, "元の名前")?;
        graph.connect(receiver, add, "a")?;
        graph.connect(add, sender, VALUE_KEY)?;
        let before = graph.clone();

        let result = set_channel(&mut graph, receiver, "測定");
        assert!(result.is_err_and(|error| error.contains("循環")));
        assert_eq!(graph, before, "a rejected name must not change the graph");
        assert_eq!(
            graph
                .node(sender)
                .and_then(|node| node.inputs.get(VALUE_KEY)),
            Some(&add)
        );
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(|error| error.to_string())?
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "nodes-remote-channel-{}-{stamp}.morph",
            std::process::id()
        ));
        persistence::save(&path, &Project::new("無線入力", graph.clone()))?;
        let reload = persistence::load(&path);
        let _ = std::fs::remove_file(&path);
        assert_eq!(reload?.graph, before);
        set_channel(&mut graph, receiver, "別の名前")?;
        let original = before
            .node(receiver)
            .ok_or("受信ノードが見つかりません。")?;
        let renamed = graph.node(receiver).ok_or("受信ノードが見つかりません。")?;
        assert_eq!(renamed.script, "別の名前");
        assert_eq!(renamed.inputs, original.inputs);
        graph.topological_order()?;
        Ok(())
    }

    #[test]
    fn duplicate_channel_names_remain_a_receiver_diagnostic() -> Result<(), String> {
        let mut graph = Graph::default();
        let sender = graph.add(NodeKind::RemoteSend, [0., 0.])?;
        let duplicate = graph.add(NodeKind::RemoteSend, [200., 0.])?;
        let receiver = graph.add(NodeKind::RemoteReceive, [0., 100.])?;
        for id in [sender, duplicate, receiver] {
            set_channel(&mut graph, id, "測定")?;
        }
        let node = graph.node(receiver).ok_or("受信ノードが見つかりません。")?;
        let err = sender_of(&graph, node)
            .err()
            .ok_or("名前の重複が検出されませんでした。")?;
        assert_eq!(
            err,
            "送信名「測定」の無線送信ノードが2個あります。送信名は1つだけにしてください。"
        );
        set_channel(&mut graph, duplicate, "別の名前")?;
        let node = graph.node(receiver).ok_or("受信ノードが見つかりません。")?;
        assert_eq!(sender_of(&graph, node)?.id, sender);
        Ok(())
    }
}
