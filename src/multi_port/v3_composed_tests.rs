//! Exact product graph + persistence + metadata composition, no launcher.
use crate::model::{Graph, NodeKind};
use crate::multi_port::{self, PortRef, list_item, native_file::NativePortProject};
use crate::persistence::{
    Project,
    ports::{
        PortFile, SourceFormat,
        native::{NativePortFile, save_copy, save_legacy_copy},
    },
};
use serde_json::{Value as Json, json};
use std::{fs, path::PathBuf};
struct Scratch(PathBuf);
impl Scratch {
    fn new() -> Self {
        let t = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let p = std::env::temp_dir().join(format!("nodes-v3-copy-{}-{t}", std::process::id()));
        fs::create_dir(&p).unwrap();
        Self(p)
    }
    fn path(&self, label: &str) -> PathBuf {
        self.0.join(label)
    }
    fn entries(&self) -> usize {
        fs::read_dir(&self.0).unwrap().count()
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn authored() -> (Project, u64, u64, u64, u64) {
    let mut g = Graph::default();
    let a = g.add(NodeKind::Number, [0., 0.]).unwrap();
    let b = g.add(NodeKind::Number, [0., 0.]).unwrap();
    let l = g.add(NodeKind::ListItem, [0., 0.]).unwrap();
    let sink = g.add(NodeKind::Add, [0., 0.]).unwrap();
    g.node_mut(a).unwrap().params.insert("value".into(), 12.);
    g.node_mut(b).unwrap().params.insert("value".into(), 34.);
    (Project::new("別名で保存", g), l, a, b, sink)
}
fn doc() -> (NativePortProject, u64, u64, u64, u64) {
    let (p, l, a, b, sink) = authored();
    let mut d = NativePortProject::from_legacy(p).unwrap();
    d.graph.connect(PortRef::primary(b), l, "list").unwrap();
    d.graph.connect(PortRef::primary(a), l, "list").unwrap();
    (d, l, a, b, sink)
}
fn sign(d: &mut NativePortProject, l: u64, sink: u64) -> PortRef {
    list_item::resize(&mut d.graph, l, (0, 0), (1, 1)).unwrap();
    let m = PortRef {
        node: l,
        port: list_item::port_id(-1).unwrap(),
    };
    d.graph.connect(m, sink, "a").unwrap();
    m
}
#[test]
fn requested_signed_wire_keeps_value_and_sparse_paths_after_explicit_v3_save_reopen() {
    use crate::data_tree::BranchMatch;
    use crate::model::Value;
    use std::collections::BTreeSet;

    let tmp = Scratch::new();
    let (mut d, l, _, _, sink) = doc();
    let expected = sign(&mut d, l, sink);
    let at = tmp.path("要求だけ評価.morph");
    save_copy(&at, &d).unwrap();
    let original = fs::read(&at).unwrap();
    drop(d);

    let reopened = NativePortFile::open(&at).unwrap();
    assert_eq!(reopened.source_format(), SourceFormat::NativeV3);
    let graph = &reopened.document().graph;
    let signed_wire = graph.wires().last().unwrap().from;
    assert_eq!(signed_wire, expected);
    let list = [Value::Number(-0.0), Value::Number(7.0)];
    let index = [Value::Number(1.0)];
    let no_wrap = [Value::Number(0.0)];
    let input = || {
        [vec![2], vec![2, 7]].into_iter().map(|path| BranchMatch {
            path,
            lists: vec![&list, &index, &no_wrap],
        })
    };
    let all = list_item::solve_matched(graph, l, input(), &|| false).unwrap();
    assert!(
        all[&PortRef {
            node: l,
            port: list_item::port_id(1).unwrap()
        }]
            .is_err()
    );
    let requested = BTreeSet::from([signed_wire.port]);
    let selected =
        list_item::solve_requested_matched(graph, l, &requested, input(), &|| false).unwrap();
    assert_eq!(selected.keys().copied().collect::<Vec<_>>(), [expected]);
    let branches = &selected[&expected].as_ref().unwrap().branches;
    assert_eq!(
        branches.keys().cloned().collect::<Vec<_>>(),
        [vec![2], vec![2, 7]]
    );
    for values in branches.values() {
        let [Value::Number(value)] = values.as_slice() else {
            panic!("reopened requested output must have exactly one number");
        };
        assert_eq!(value.to_bits(), (-0.0f64).to_bits());
    }
    drop(reopened);
    assert_eq!(fs::read(at).unwrap(), original);
}

#[test]
fn inspector_metadata_keeps_visual_and_wire_order_separate_on_real_v3_input() {
    let tmp = Scratch::new();
    let (mut d, l, a, b, sink) = doc();
    let minus = sign(&mut d, l, sink);
    let plus = PortRef {
        node: l,
        port: list_item::port_id(1).unwrap(),
    };
    d.graph.connect(plus, sink, "b").unwrap();
    let file = tmp.path("接続を確認.morph");
    save_copy(&file, &d).unwrap();
    let original = fs::read(&file).unwrap();
    drop(d);
    let reopened = NativePortFile::open(&file).unwrap();
    assert_eq!(reopened.source_format(), SourceFormat::NativeV3);
    let graph = &reopened.document().graph;
    let source = multi_port::native_inspect::inspect_node(graph, l).unwrap();
    assert_eq!(
        source
            .outputs
            .iter()
            .map(|p| (p.label, p.id))
            .collect::<Vec<_>>(),
        [("-1", minus.port), ("i", 0), ("+1", plus.port)]
    );
    assert_eq!(
        source.input_sources("list").collect::<Vec<_>>(),
        [PortRef::primary(b), PortRef::primary(a)]
    );
    assert_eq!(
        source
            .outgoing
            .iter()
            .map(|w| (w.from, w.to, w.input.as_str()))
            .collect::<Vec<_>>(),
        [(minus, sink, "a"), (plus, sink, "b")]
    );
    let target = multi_port::native_inspect::inspect_node(graph, sink).unwrap();
    assert_eq!(target.input_sources("a").collect::<Vec<_>>(), [minus]);
    assert_eq!(target.input_sources("b").collect::<Vec<_>>(), [plus]);
    assert_eq!(fs::read(&file).unwrap(), original);
    assert_eq!(tmp.entries(), 1);
}

#[test]
fn v2_signs_require_new_v3_copy_and_preserve_ordered_wires_and_sidecars() {
    const SENTINEL: &[u8] = b"older distinct backup";
    let tmp = Scratch::new();
    let (v2, l, a, b, sink) = doc();
    let original = tmp.path("元.morph");
    save_copy(&original, &v2).unwrap();
    let baseline = fs::read(&original).unwrap();
    assert_eq!(
        NativePortFile::open(&original).unwrap().source_format(),
        SourceFormat::TaggedV2
    );
    let archive = tmp.path(".nodes-backups/元.morph");
    fs::create_dir_all(&archive).unwrap();
    fs::write(archive.join("previous.morph"), SENTINEL).unwrap();
    let mut opened = NativePortFile::open(&original).unwrap();
    let m = sign(opened.document_mut(), l, sink);
    assert!(opened.save().unwrap_err().contains("別名"));
    assert_eq!(opened.source_format(), SourceFormat::TaggedV2);
    assert_eq!(fs::read(&original).unwrap(), baseline);
    assert_eq!(fs::read(archive.join("previous.morph")).unwrap(), SENTINEL);
    let fresh = tmp.path("符号付きV3.morph");
    assert!(save_copy(&original, opened.document()).is_err());
    save_copy(&fresh, opened.document()).unwrap();
    let new = fs::read(&fresh).unwrap();
    assert!(
        PortFile::open(&fresh).is_err(),
        "V2 owner must not acquire V3 authority"
    );
    let mut n = NativePortFile::open(&fresh).unwrap();
    assert_eq!(n.source_format(), SourceFormat::NativeV3);
    assert_eq!(
        n.document()
            .graph
            .wires()
            .iter()
            .map(|w| w.from)
            .collect::<Vec<_>>(),
        [PortRef::primary(b), PortRef::primary(a), m]
    );
    assert_eq!(
        list_item::layout(&n.document().graph, l)
            .unwrap()
            .iter()
            .map(|p| p.label)
            .collect::<Vec<_>>(),
        ["-1", "i", "+1"]
    );
    assert_eq!(n.document().encode().unwrap(), new);
    assert!(save_legacy_copy(&tmp.path("lossy-v1.morph"), n.document()).is_err());
    assert!(!tmp.path("lossy-v1.morph").exists());
    n.document_mut().name = "different read-only document".into();
    assert!(n.save().unwrap_err().contains("別名"));
    assert!(!tmp.path(".nodes-backups/符号付きV3.morph").exists());
    assert_eq!(fs::read(&fresh).unwrap(), new);
    assert!(save_copy(&fresh, n.document()).is_err());
    assert_eq!(fs::read(&fresh).unwrap(), new);
    assert_eq!(tmp.entries(), 3);
}

#[test]
fn strict_bad_v3_payloads_do_not_replace_loaded_format_or_bytes() {
    let tmp = Scratch::new();
    let (mut d, l, _, _, sink) = doc();
    sign(&mut d, l, sink);
    let good_path = tmp.path("読み込み元.morph");
    save_copy(&good_path, &d).unwrap();
    let good = fs::read(&good_path).unwrap();
    let mut opened = NativePortFile::open(&good_path).unwrap();
    let mut variants: Vec<Vec<u8>> = vec![];
    for bad in [
        json!([]),
        json!([{"node":l,"before":0,"after":0}]),
        json!([{"node":l,"before":33,"after":1}]),
        json!([{"node":l,"before":1,"after":1},{"node":l,"before":1,"after":1}]),
        json!([{"node":sink,"before":1,"after":1}]),
        json!([{"node":l,"before":0,"after":1}]),
        json!([{"node":l,"before":1,"after":1,"unexpected":true}]),
    ] {
        let mut input: Json = serde_json::from_slice(&good).unwrap();
        input["list_item_offsets"] = bad;
        variants.push(serde_json::to_vec(&input).unwrap());
    }
    for (key, value) in [
        ("schema_version", json!(4)),
        ("format", json!("not-a-NODES-format")),
    ] {
        let mut input: Json = serde_json::from_slice(&good).unwrap();
        input[key] = value;
        variants.push(serde_json::to_vec(&input).unwrap());
    }
    let mut input: Json = serde_json::from_slice(&good).unwrap();
    input["wires"][2]["from"]["port"] = json!(999);
    variants.push(serde_json::to_vec(&input).unwrap());
    let duplicate = String::from_utf8(good.clone()).unwrap().replacen(
        "\"schema_version\":3",
        "\"schema_version\":3,\"schema_version\":3",
        1,
    );
    variants.push(duplicate.into_bytes());
    for (i, invalid) in variants.into_iter().enumerate() {
        assert_ne!(invalid, good, "variant {i}");
        fs::write(&good_path, &invalid).unwrap();
        assert!(opened.reload().is_err(), "variant {i}");
        assert_eq!(opened.source_format(), SourceFormat::NativeV3);
        assert_eq!(opened.document().encode().unwrap(), good, "variant {i}");
        assert_eq!(fs::read(&good_path).unwrap(), invalid, "variant {i}");
        assert_eq!(tmp.entries(), 1);
    }
}

#[test]
fn unrelated_extra_declarations_cannot_be_serialized_as_signed_list_offsets() {
    let tmp = Scratch::new();
    let (mut d, _, a, _, _) = doc();
    let extra = multi_port::OutputPort {
        id: 2,
        label: "-1",
        kind: crate::model::DataType::Any,
    };
    d.graph.replace_extra_outputs(a, &[], &[extra]).unwrap();
    assert!(d.encode().is_err());
    let at = tmp.path("unsupported.morph");
    assert!(save_copy(&at, &d).is_err());
    assert_eq!(tmp.entries(), 0);
}

#[test]
fn v3_inspector_snapshot_refuses_classic_formats_without_touching_any_source() {
    use crate::persistence::ports::native::open_v3_read_only;

    let files = Scratch::new();
    let (v1, _, _, _, _) = authored();
    let plain = files.path("普通の作品.morph");
    crate::persistence::save(&plain, &v1).unwrap();
    let plain_bytes = fs::read(&plain).unwrap();
    let (mut doc, list, _, _, target) = doc();
    let tagged = files.path("タグ付きV2.morph");
    save_copy(&tagged, &doc).unwrap();
    let tagged_bytes = fs::read(&tagged).unwrap();
    assert_eq!(
        NativePortFile::open(&tagged).unwrap().source_format(),
        SourceFormat::TaggedV2
    );

    let signed = files.path("複数出力V3.morph");
    let expected = sign(&mut doc, list, target);
    save_copy(&signed, &doc).unwrap();
    let signed_bytes = fs::read(&signed).unwrap();
    let snapshot = open_v3_read_only(&signed).unwrap();
    let inspected = multi_port::native_inspect::inspect_node(&snapshot.graph, list).unwrap();
    assert_eq!(inspected.outgoing[0].from, expected);
    for source in [&plain, &tagged] {
        assert!(
            open_v3_read_only(source)
                .unwrap_err()
                .contains("V3作品専用")
        );
    }

    let malformed = files.path("不正なV3.morph");
    let invalid = String::from_utf8(signed_bytes.clone()).unwrap().replacen(
        "\"schema_version\":3",
        "\"schema_version\":3,\"schema_version\":3",
        1,
    );
    assert_ne!(invalid.as_bytes(), signed_bytes.as_slice());
    fs::write(&malformed, &invalid).unwrap();
    assert!(open_v3_read_only(&malformed).is_err());
    assert_eq!(fs::read(&malformed).unwrap(), invalid.as_bytes());
    assert_eq!(fs::read(&plain).unwrap(), plain_bytes);
    assert_eq!(fs::read(&tagged).unwrap(), tagged_bytes);
    assert_eq!(fs::read(&signed).unwrap(), signed_bytes);
    assert_eq!(files.entries(), 4);
}
