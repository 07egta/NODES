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

const SENDER_EMPTY: &str = "送信名を入力してください。";

/// Senders named `name` (exact match), in node order.
fn senders<'a>(graph: &'a Graph, name: &str) -> Vec<&'a Node> {
    graph
        .nodes
        .iter()
        .filter(|n| n.kind == NodeKind::RemoteSend && n.script == name)
        .collect()
}

/// The one sender a receiver reads, or the reason there is none.
pub fn sender_of<'a>(graph: &'a Graph, receiver: &Node) -> Result<&'a Node, String> {
    let name = receiver.script.as_str();
    if name.trim().is_empty() {
        return Err(SENDER_EMPTY.into());
    }
    let found = senders(graph, name);
    match found.as_slice() {
        [one] => Ok(*one),
        [] => Err(format!("送信名「{name}」の無線送信ノードがありません。")),
        _ => Err(format!(
            "送信名「{name}」の無線送信ノードが{}個あります。送信名は1つだけにしてください。",
            found.len()
        )),
    }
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
    graph
        .nodes
        .iter()
        .filter(|n| n.kind == NodeKind::RemoteReceive && n.baked.is_none())
        .filter_map(|receiver| {
            let sender = sender_of(graph, receiver).ok()?;
            Some((receiver.id, published_source(sender)?))
        })
        .collect()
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
    let state = match node.kind {
        NodeKind::RemoteReceive => match sender_of(graph, node) {
            Ok(sender) => format!("sender:{}", sender.off),
            Err(err) => err,
        },
        _ => senders(graph, &node.script).len().to_string(),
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
    match node.kind {
        NodeKind::RemoteSend => {
            if node.script.trim().is_empty() {
                return Err(SENDER_EMPTY.into());
            }
            let count = senders(graph, &node.script).len();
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
            let sender = sender_of(graph, node)?;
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
