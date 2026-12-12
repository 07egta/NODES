use nodes::cluster;
use nodes::model::{Graph, NodeKind};
use nodes::node_package::marketplace::{MAX_LIBRARY_BYTES, MAX_RELEASES, Marketplace, sha256};
use nodes::node_package::{MAX_PACKAGE_BYTES, Manifest, Package};
use nodes::persistence::{Project, decode_project, encode_normal_copy};

fn manifest() -> Manifest {
    Manifest {
        id: "studio.number".into(),
        version: "1.2.3".into(),
        title: "数値部品".into(),
        author: "Example studio".into(),
        description: "A reusable number node.".into(),
        license: "MIT".into(),
        tags: vec!["math".into()],
    }
}

fn part() -> String {
    let mut graph = Graph::default();
    let id = graph.add(NodeKind::Number, [0., 0.]).unwrap();
    let instance = cluster::group_nodes(&mut graph, &[id], "Number part").unwrap();
    let root = graph.node(instance).unwrap().cluster.unwrap();
    cluster::export_part(&graph, root).unwrap()
}

#[test]
fn exact_part_round_trip_and_import() {
    let source = part();
    let package = Package::from_part(manifest(), source.as_bytes()).unwrap();
    let encoded = package.encode().unwrap();
    let decoded = Package::decode(&encoded).unwrap();
    assert_eq!(decoded.part_bytes(), source.as_bytes());
    assert_eq!(decoded.info().manifest, &manifest());
    assert_eq!(decoded.info().definition_count, 1);
    assert_eq!(decoded.info().node_count, 1);
    assert!(!decoded.info().evaluation_performed);
    let mut target = Graph::default();
    let first = decoded.import_into(&mut target).unwrap();
    let second = decoded.import_into(&mut target).unwrap();
    assert_ne!(first, second);
    cluster::instantiate(&mut target, first, [0., 0.]).unwrap();
    target.validate().unwrap();
}

#[test]
fn metadata_limits_and_version_identity() {
    for id in ["../x", "A.name", "a..b", "a/b.c", "a.b-"] {
        let mut bad = manifest();
        bad.id = id.into();
        assert!(bad.validate().is_err());
    }
    for version in ["1.2", "01.2.3", "1.2.3-beta", "1.2.3+foo", "1.+2.3"] {
        let mut bad = manifest();
        bad.version = version.into();
        assert!(bad.validate().is_err());
    }
    let mut bad = manifest();
    bad.license.clear();
    assert!(bad.validate().is_err());
    let mut bad = manifest();
    bad.description = "x".repeat(4097);
    assert!(bad.validate().is_err());
}

#[test]
fn malformed_future_and_oversized_envelopes_fail_closed() {
    let package = Package::from_part(manifest(), part().as_bytes()).unwrap();
    assert!(Package::decode(b"{").is_err());
    assert!(Package::decode(&vec![b' '; MAX_PACKAGE_BYTES + 1]).is_err());
    let mut json: serde_json::Value = serde_json::from_slice(&package.encode().unwrap()).unwrap();
    json["schema_version"] = 2.into();
    assert!(Package::decode(&serde_json::to_vec(&json).unwrap()).is_err());
    json["schema_version"] = 1.into();
    json["native_plugin"] = "untrusted.dll".into();
    assert!(Package::decode(&serde_json::to_vec(&json).unwrap()).is_err());
}

#[test]
fn rejects_unknown_nodes_and_recursive_definitions() {
    let source = part();
    let mut raw: serde_json::Value = serde_json::from_str(&source).unwrap();
    raw["clusters"][0]["graph"]["nodes"][0]["kind"] = "future_unknown_node".into();
    assert!(Package::from_part(manifest(), &serde_json::to_vec(&raw).unwrap()).is_err());

    let mut parsed = cluster::parse_part(source.as_bytes()).unwrap();
    let root = parsed.root;
    let node = &mut parsed.clusters[0].graph.nodes[0];
    node.kind = NodeKind::Cluster;
    node.cluster = Some(root);
    node.params.clear();
    parsed.clusters[0].inputs.clear();
    let bytes = serde_json::to_vec(&parsed).unwrap();
    assert!(cluster::parse_part(&bytes).is_err());
    assert!(Package::from_part(manifest(), &bytes).is_err());
}

#[test]
fn denies_script_even_when_disabled_and_in_unused_definition() {
    let source = part();
    let mut parsed = cluster::parse_part(source.as_bytes()).unwrap();
    let mut unused = parsed.clusters[0].clone();
    unused.id = parsed.root + 1;
    unused.inputs.clear();
    let node = &mut unused.graph.nodes[0];
    node.kind = NodeKind::Script;
    node.params.clear();
    node.off = true;
    node.script = "42.0".into();
    parsed.clusters.push(unused);
    let bytes = serde_json::to_vec(&parsed).unwrap();
    // Prove the policy rejects an otherwise structurally readable part.
    assert!(cluster::parse_part(&bytes).is_ok());
    assert!(Package::from_part(manifest(), &bytes).is_err());
}

fn release(version: &str, license: &str) -> Vec<u8> {
    let mut meta = manifest();
    meta.version = version.into();
    meta.license = license.into();
    Package::from_part(meta, part().as_bytes())
        .unwrap()
        .encode()
        .unwrap()
}

#[test]
fn marketplace_digest_approval_and_license_are_required() {
    assert_eq!(
        sha256(b"abc"),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
    let mut market = Marketplace::default();
    let bytes = release("1.0.0", "MIT");
    let initial = market.encode().unwrap();
    let preview = Marketplace::inspect(&bytes).unwrap();
    assert!(preview.license_supported);
    assert!(!preview.active);
    assert!(market.install(&bytes, "wrong", "MIT").is_err());
    assert!(
        market
            .install(&bytes, &preview.sha256, "Apache-2.0")
            .is_err()
    );
    let unsupported = release("1.0.0", "Proprietary");
    assert!(
        !Marketplace::inspect(&unsupported)
            .unwrap()
            .license_supported
    );
    assert!(
        market
            .install(&unsupported, &sha256(&unsupported), "Proprietary")
            .is_err()
    );
    assert_eq!(market.encode().unwrap(), initial);
    market.install(&bytes, &preview.sha256, "MIT").unwrap();
    let committed = market.encode().unwrap();
    assert!(market.install(&bytes, &preview.sha256, "MIT").is_err());
    // Same version, different bytes, valid but must never replace the approved release.
    let mut changed = bytes.clone();
    changed.push(b' ');
    assert!(market.install(&changed, &sha256(&changed), "MIT").is_err());
    assert_eq!(market.encode().unwrap(), committed);
}

#[test]
fn marketplace_pinned_versions_update_rollback_and_uninstall() {
    let old = release("1.2.9", "MIT");
    let new = release("1.2.10", "MIT");
    let mut market = Marketplace::default();
    assert!(market.install(&old, &sha256(&old), "MIT").unwrap().active);
    assert!(!market.install(&new, &sha256(&new), "MIT").unwrap().active);
    assert_eq!(market.active_version("studio.number"), Some("1.2.9"));
    let results = market.search("数値").unwrap();
    assert_eq!(results.len(), 2);
    assert_eq!(results[0].manifest.version, "1.2.10");
    assert_eq!(market.search("MATH").unwrap().len(), 2);
    assert!(market.search("不一致").unwrap().is_empty());
    assert!(market.uninstall("studio.number", "1.2.9").is_err());

    let mut graph = Graph::default();
    let definition = market
        .import_into(&mut graph, "studio.number", "1.2.9")
        .unwrap();
    cluster::instantiate(&mut graph, definition, [0., 0.]).unwrap();
    let project = Project::new("旧作品", graph);
    let saved = encode_normal_copy(&project).unwrap();

    market.select("studio.number", "1.2.10").unwrap();
    assert_eq!(market.active_version("studio.number"), Some("1.2.10"));
    let mut market = Marketplace::decode(&market.encode().unwrap()).unwrap();
    assert_eq!(
        market.package_bytes("studio.number", "1.2.9").unwrap(),
        old.as_slice()
    );
    assert_eq!(
        market.package_bytes("studio.number", "1.2.10").unwrap(),
        new.as_slice()
    );
    market.select("studio.number", "1.2.9").unwrap();
    market.uninstall("studio.number", "1.2.10").unwrap();
    market.uninstall("studio.number", "1.2.9").unwrap();
    assert_eq!(market.active_version("studio.number"), None);
    assert!(market.search("").unwrap().is_empty());
    let reloaded = decode_project(&saved).unwrap();
    assert_eq!(reloaded.graph, project.graph);
}

#[test]
fn marketplace_rejects_corruption_duplicate_releases_and_future_schema() {
    let bytes = release("1.0.0", "MIT");
    let mut market = Marketplace::default();
    market.install(&bytes, &sha256(&bytes), "MIT").unwrap();
    let good: serde_json::Value = serde_json::from_slice(&market.encode().unwrap()).unwrap();
    for field in ["id", "version", "sha256", "package_json"] {
        let mut bad = good.clone();
        bad["releases"][0][field] = "tampered".into();
        assert!(Marketplace::decode(&serde_json::to_vec(&bad).unwrap()).is_err());
    }
    let mut bad = good.clone();
    bad["releases"][0]["active"] = false.into();
    assert!(Marketplace::decode(&serde_json::to_vec(&bad).unwrap()).is_err());
    let mut bad = good.clone();
    let duplicate = bad["releases"][0].clone();
    bad["releases"].as_array_mut().unwrap().push(duplicate);
    assert!(Marketplace::decode(&serde_json::to_vec(&bad).unwrap()).is_err());
    let mut bad = good;
    bad["schema_version"] = 2.into();
    assert!(Marketplace::decode(&serde_json::to_vec(&bad).unwrap()).is_err());
    assert!(Marketplace::decode(&vec![b' '; MAX_LIBRARY_BYTES + 1]).is_err());
}

#[test]
fn marketplace_release_limit_preserves_existing_entries() {
    let mut market = Marketplace::default();
    for patch in 0..MAX_RELEASES {
        let bytes = release(&format!("1.0.{patch}"), "MIT");
        market.install(&bytes, &sha256(&bytes), "MIT").unwrap();
    }
    let before = market.encode().unwrap();
    let extra = release("2.0.0", "MIT");
    assert!(market.install(&extra, &sha256(&extra), "MIT").is_err());
    assert_eq!(market.encode().unwrap(), before);
    assert_eq!(
        Marketplace::decode(&before)
            .unwrap()
            .search("")
            .unwrap()
            .len(),
        MAX_RELEASES
    );
}

#[test]
fn legacy_palette_aliases_survive_full_project_round_trip() {
    let pairs = [
        (NodeKind::ImplicitSchwarzP, NodeKind::TpmsLattice),
        (NodeKind::ImplicitSchwarzD, NodeKind::TpmsLattice),
        (NodeKind::ImplicitSmoothUnion, NodeKind::ImplicitBlend),
        (
            NodeKind::OptParetoIndices,
            NodeKind::ScientificParetoIndices,
        ),
    ];
    let mut graph = Graph::default();
    let mut legacy = Vec::new();
    for (kind, canonical) in pairs {
        assert!(kind.is_library_alias());
        assert!(!NodeKind::library().contains(&kind));
        assert!(NodeKind::library().contains(&canonical));
        let id = graph.add(kind, [0., 0.]).unwrap();
        legacy.push((id, kind));
    }
    assert!(NodeKind::library().contains(&NodeKind::ImplicitSmoothDifference));
    assert!(NodeKind::library().contains(&NodeKind::ImplicitSmoothIntersection));
    let project = Project::new("旧ノード互換", graph);
    let encoded = encode_normal_copy(&project).unwrap();
    let reloaded = decode_project(&encoded).unwrap();
    for (id, kind) in legacy {
        assert_eq!(reloaded.graph.node(id).unwrap().kind, kind);
    }
    assert_eq!(reloaded.graph, project.graph);
}

#[test]
fn marketplace_cli_persists_verified_packages_and_refuses_overwrites() {
    use std::ffi::OsStr;
    use std::fs;
    use std::process::Command;
    use std::time::{SystemTime, UNIX_EPOCH};

    struct Scratch(std::path::PathBuf);
    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    let scratch = Scratch(std::env::temp_dir().join(format!(
        "nodes-market-test-{}-{}",
        std::process::id(),
        SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()
    )));
    fs::create_dir(&scratch.0).unwrap();
    let library = scratch.0.join("市場.json");
    let input = scratch.0.join("部品.nodespkg");
    let output = scratch.0.join("復元.nodespkg");
    let bytes = release("1.0.0", "MIT");
    fs::write(&input, &bytes).unwrap();
    let command = |args: &[&OsStr]| {
        Command::new(env!("CARGO_BIN_EXE_nodes-marketplace"))
            .args(args)
            .output()
            .unwrap()
    };
    let init = [OsStr::new("init"), library.as_os_str()];
    assert!(command(&init).status.success());
    let empty = fs::read(&library).unwrap();
    assert!(!command(&init).status.success());
    assert_eq!(fs::read(&library).unwrap(), empty);
    let digest = sha256(&bytes);
    let mut install = [
        OsStr::new("install"),
        library.as_os_str(),
        input.as_os_str(),
        OsStr::new("wrong"),
        OsStr::new("MIT"),
    ];
    assert!(!command(&install).status.success());
    assert_eq!(fs::read(&library).unwrap(), empty);
    install[3] = OsStr::new(&digest);
    assert!(command(&install).status.success());
    let committed = fs::read(&library).unwrap();
    let export = [
        OsStr::new("export"),
        library.as_os_str(),
        OsStr::new("studio.number"),
        OsStr::new("1.0.0"),
        output.as_os_str(),
    ];
    assert!(command(&export).status.success());
    assert_eq!(fs::read(&output).unwrap(), bytes);
    assert!(!command(&export).status.success());
    assert_eq!(fs::read(&library).unwrap(), committed);
    let mut lock = library.as_os_str().to_os_string();
    lock.push(".lock");
    fs::write(&lock, b"held").unwrap();
    assert!(!command(&install).status.success());
    assert_eq!(fs::read(&library).unwrap(), committed);
    assert_eq!(fs::read(&lock).unwrap(), b"held");
}
