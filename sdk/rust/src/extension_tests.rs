use super::super::{Access, Atom, AtomType, PROTOCOL, Payload};
use super::*;

const DIGEST_A: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const DIGEST_B: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
const V1: Release = Release {
    major: 1,
    minor: 0,
    patch: 0,
};

fn port(name: &str, kind: AtomType) -> PortSpec {
    PortSpec {
        key: name.into(),
        label: name.into(),
        kind,
        access: Access::Item,
    }
}

fn manifest(id: &str) -> ExtensionManifest {
    ExtensionManifest {
        schema_version: EXTENSION_SCHEMA,
        plugin_id: id.into(),
        release: V1,
        title: "CAD extension".into(),
        license: "MIT".into(),
        permissions: vec![Permission::EditProject],
        dependencies: vec![],
        nodes: None,
        commands: vec![CommandSpec {
            id: "place_point".into(),
            title: "Place point".into(),
            description: "Place a point in an approved project".into(),
            effect: CommandEffect::EditProject,
            inputs: vec![port("point", AtomType::Point)],
            outputs: vec![port("count", AtomType::Number)],
        }],
    }
}

fn pin(id: &str, sha256: &str) -> Dependency {
    Dependency {
        plugin_id: id.into(),
        release: V1,
        sha256: sha256.into(),
    }
}

fn request() -> CommandRequest {
    CommandRequest {
        call: CommandId {
            protocol: PROTOCOL,
            plugin_id: "example.cad".into(),
            release: V1,
            command_id: "place_point".into(),
            request_id: 12,
        },
        inputs: vec![NamedValue {
            key: "point".into(),
            value: Payload::Item(Atom::Point([1.0, 2.0, 3.0])),
        }],
    }
}

#[test]
fn command_only_extension_round_trip_and_strict_schema() {
    let m = manifest("example.cad");
    let bytes = encode_extension(&m).unwrap();
    assert_eq!(decode_extension(&bytes).unwrap(), m);
    let mut json: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    json["schema_version"] = 2.into();
    assert!(decode_extension(&serde_json::to_vec(&json).unwrap()).is_err());
    json["schema_version"] = 1.into();
    json["executable"] = "untrusted.exe".into();
    assert!(decode_extension(&serde_json::to_vec(&json).unwrap()).is_err());
    assert!(decode_extension(&vec![0; MAX_MANIFEST_BYTES + 1]).is_err());
}

#[test]
fn permission_must_be_declared_and_explicitly_approved() {
    let mut m = manifest("example.cad");
    let req = request();
    assert!(validate_command(&m, &req, None).is_err());
    assert!(validate_command(&m, &req, Some(Permission::ReadProject)).is_err());
    assert!(validate_command(&m, &req, Some(Permission::EditProject)).is_ok());
    m.permissions.push(Permission::ReadProject);
    assert!(m.validate().is_err());
    m.permissions = vec![Permission::ReadProject];
    m.commands[0].effect = CommandEffect::ReadOnly;
    assert!(validate_command(&m, &req, Some(Permission::ReadProject)).is_ok());
    assert!(validate_command(&m, &req, Some(Permission::EditProject)).is_err());
}

#[test]
fn command_validation_rejects_wrong_type_release_and_response() {
    let m = manifest("example.cad");
    let req = request();
    let approval = Some(Permission::EditProject);
    let bytes = encode_command(&m, &req, approval).unwrap();
    assert_eq!(decode_command(&m, &bytes, approval).unwrap(), req);
    let mut wrong = req.clone();
    wrong.inputs[0].value = Payload::Item(Atom::Number(1.0));
    assert!(validate_command(&m, &wrong, approval).is_err());
    wrong = req.clone();
    wrong.call.release.patch = 1;
    assert!(validate_command(&m, &wrong, approval).is_err());
    let mut reply = CommandResponse {
        call: req.call.clone(),
        outcome: Outcome::Ok(vec![NamedValue {
            key: "count".into(),
            value: Payload::Item(Atom::Number(1.0)),
        }]),
    };
    let bytes = encode_command_response(&m, &req, approval, &reply).unwrap();
    assert_eq!(
        decode_command_response(&m, &req, approval, &bytes).unwrap(),
        reply
    );
    reply.call.request_id += 1;
    assert!(validate_command_response(&m, &req, approval, &reply).is_err());
    reply.call = req.call.clone();
    reply.outcome = Outcome::Ok(vec![]);
    assert!(validate_command_response(&m, &req, approval, &reply).is_err());
}

#[test]
fn exact_local_dependency_order_and_missing_or_wrong_hash() {
    let mut root = manifest("example.root");
    let mut a = manifest("example.a");
    let b = manifest("example.b");
    a.dependencies.push(pin("example.b", DIGEST_B));
    root.dependencies.push(pin("example.a", DIGEST_A));
    root.dependencies.push(pin("example.b", DIGEST_B));
    let catalog = [
        InstalledExtension {
            manifest: &a,
            approved_sha256: DIGEST_A,
        },
        InstalledExtension {
            manifest: &b,
            approved_sha256: DIGEST_B,
        },
    ];
    assert_eq!(
        resolve_dependencies(&root, &catalog).unwrap(),
        vec![pin("example.b", DIGEST_B), pin("example.a", DIGEST_A)]
    );
    assert!(resolve_dependencies(&root, &catalog[..1]).is_err());
    root.dependencies[0].sha256 = DIGEST_B.into();
    assert!(resolve_dependencies(&root, &catalog).is_err());
}

#[test]
fn cycle_and_conflicting_transitive_releases_are_rejected() {
    let mut root = manifest("example.root");
    let mut a = manifest("example.a");
    let mut b = manifest("example.b");
    root.dependencies.push(pin("example.a", DIGEST_A));
    a.dependencies.push(pin("example.b", DIGEST_B));
    b.dependencies.push(pin("example.a", DIGEST_A));
    let catalog = [
        InstalledExtension {
            manifest: &a,
            approved_sha256: DIGEST_A,
        },
        InstalledExtension {
            manifest: &b,
            approved_sha256: DIGEST_B,
        },
    ];
    assert!(resolve_dependencies(&root, &catalog).is_err());

    b.dependencies.clear();
    let mut b2 = b.clone();
    b2.release.patch = 1;
    let mut second = pin("example.b", DIGEST_B);
    second.release = b2.release;
    root.dependencies.push(second);
    let catalog = [
        InstalledExtension {
            manifest: &a,
            approved_sha256: DIGEST_A,
        },
        InstalledExtension {
            manifest: &b,
            approved_sha256: DIGEST_B,
        },
        InstalledExtension {
            manifest: &b2,
            approved_sha256: DIGEST_B,
        },
    ];
    assert!(resolve_dependencies(&root, &catalog).is_err());
}

#[test]
fn duplicate_declarations_and_unbounded_catalog_are_rejected() {
    let mut root = manifest("example.root");
    root.dependencies = vec![pin("example.a", DIGEST_A), pin("example.a", DIGEST_A)];
    assert!(root.validate().is_err());
    root.dependencies.clear();
    root.commands.push(root.commands[0].clone());
    assert!(root.validate().is_err());
    root.commands.pop();
    let a = manifest("example.a");
    let catalog: Vec<_> = (0..=MAX_INSTALLED_RELEASES)
        .map(|_| InstalledExtension {
            manifest: &a,
            approved_sha256: DIGEST_A,
        })
        .collect();
    assert!(resolve_dependencies(&root, &catalog).is_err());
}

#[test]
fn compatibility_preserves_command_ports_and_review_boundary() {
    let before = manifest("example.cad");
    let mut after = before.clone();
    after.release.patch = 1;
    after.commands[0].title = "Place a point".into();
    assert!(after.check_upgrade_from(&before).is_ok());

    let mut changed = after.clone();
    changed.commands[0].inputs[0].kind = AtomType::Number;
    assert!(changed.check_upgrade_from(&before).is_err());
    changed = after.clone();
    changed.license = "Apache-2.0".into();
    assert!(changed.check_upgrade_from(&before).is_err());
    changed = after.clone();
    changed.dependencies.push(pin("example.a", DIGEST_A));
    assert!(changed.check_upgrade_from(&before).is_err());

    let mut added = after.commands[0].clone();
    added.id = "another_point".into();
    after.commands.push(added);
    assert!(after.check_upgrade_from(&before).is_err());
    after.release.minor = 1;
    assert!(after.check_upgrade_from(&before).is_ok());
    assert!(before.check_upgrade_from(&after).is_err());
}

#[test]
fn documented_command_fixture_validates_without_execution() {
    let bytes = include_bytes!("../fixtures/cad_extension.json");
    let m = decode_extension(bytes).unwrap();
    assert_eq!(m.plugin_id, "example.cad");
    assert!(validate_command(&m, &request(), None).is_err());
    assert!(validate_command(&m, &request(), Some(Permission::EditProject)).is_ok());
}
