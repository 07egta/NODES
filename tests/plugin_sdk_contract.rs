use nodes::plugin_sdk::*;

fn port(key: &str, access: Access) -> PortSpec {
    PortSpec {
        key: key.into(),
        label: key.into(),
        kind: AtomType::Number,
        access,
    }
}

fn manifest() -> Manifest {
    Manifest {
        protocol: PROTOCOL,
        plugin_id: "test.geometry".into(),
        release: Release {
            major: 1,
            minor: 0,
            patch: 0,
        },
        title: "Test plugin".into(),
        license: "MIT".into(),
        nodes: vec![NodeSpec {
            id: "echo".into(),
            title: "Echo".into(),
            description: "Round trip".into(),
            inputs: vec![port("input", Access::Tree)],
            outputs: vec![port("output", Access::Tree)],
        }],
    }
}

fn request(m: &Manifest) -> Request {
    Request {
        call: CallId {
            protocol: PROTOCOL,
            plugin_id: m.plugin_id.clone(),
            release: m.release,
            node_id: "echo".into(),
            request_id: 41,
        },
        inputs: vec![NamedValue {
            key: "input".into(),
            value: Payload::Tree(vec![
                Branch {
                    path: vec![0],
                    items: vec![Atom::Number(-0.0)],
                },
                Branch {
                    path: vec![2, 3],
                    items: vec![],
                },
            ]),
        }],
    }
}

fn echo(_: &str, inputs: &[NamedValue]) -> Result<Vec<NamedValue>, SdkError> {
    let value = inputs
        .first()
        .ok_or_else(|| SdkError::new(ErrorCode::EvaluationFailed, "missing input"))?;
    Ok(vec![NamedValue {
        key: "output".into(),
        value: value.value.clone(),
    }])
}

#[test]
fn manifest_request_and_response_round_trip() {
    let m = manifest();
    assert_eq!(decode_manifest(&encode_manifest(&m).unwrap()).unwrap(), m);
    let req = request(&m);
    let decoded = decode_request(&m, &encode_request(&m, &req).unwrap()).unwrap();
    let response = dispatch(&m, &decoded, echo).unwrap();
    let bytes = encode_response(&m, &req, &response).unwrap();
    let decoded = decode_response(&m, &req, &bytes).unwrap();
    assert_eq!(decoded, response);
    let Outcome::Ok(output) = decoded.outcome else {
        panic!("expected success")
    };
    let Payload::Tree(branches) = &output[0].value else {
        panic!("expected tree")
    };
    let Atom::Number(x) = branches[0].items[0] else {
        panic!("expected number")
    };
    assert_eq!(x.to_bits(), (-0.0_f64).to_bits());
    assert!(branches[1].items.is_empty());
}

#[test]
fn malformed_manifest_fails_closed() {
    let mut m = manifest();
    m.nodes.push(m.nodes[0].clone());
    assert_eq!(m.validate().unwrap_err().code, ErrorCode::InvalidManifest);
    let mut m = manifest();
    let duplicate = m.nodes[0].outputs[0].clone();
    m.nodes[0].outputs.push(duplicate);
    assert_eq!(m.validate().unwrap_err().code, ErrorCode::InvalidManifest);
    let mut m = manifest();
    m.plugin_id = "../evil".into();
    assert_eq!(m.validate().unwrap_err().code, ErrorCode::InvalidManifest);
    let mut m = manifest();
    m.protocol.minor += 1;
    assert_eq!(
        m.validate().unwrap_err().code,
        ErrorCode::UnsupportedVersion
    );
    assert_eq!(
        decode_manifest(&vec![b' '; MAX_MANIFEST_BYTES + 1])
            .unwrap_err()
            .code,
        ErrorCode::TooLarge
    );
}

#[test]
fn upgrades_are_structural_and_conservative() {
    let old = manifest();
    let mut new = old.clone();
    new.release.minor = 1;
    let mut node = old.nodes[0].clone();
    node.id = "second".into();
    new.nodes.push(node);
    assert!(new.check_upgrade_from(&old).is_ok());
    new.nodes[0].inputs[0].kind = AtomType::Point;
    assert_eq!(
        new.check_upgrade_from(&old).unwrap_err().code,
        ErrorCode::IncompatibleUpgrade
    );
    let mut new = old.clone();
    new.release.patch = 1;
    new.nodes[0].outputs[0].label = "New label".into();
    assert!(new.check_upgrade_from(&old).is_ok());
    new.release.major += 1;
    assert!(new.check_upgrade_from(&old).is_err());
    let mut same = old.clone();
    same.title = "Changed without bump".into();
    assert!(same.check_upgrade_from(&old).is_err());
}

#[test]
fn bad_identity_or_port_never_calls_plugin() {
    let m = manifest();
    let mut req = request(&m);
    req.call.release.patch += 1;
    assert_eq!(
        dispatch(&m, &req, |_, _| panic!("must not execute"))
            .unwrap_err()
            .code,
        ErrorCode::IdentityMismatch
    );
    let mut req = request(&m);
    req.inputs[0].key = "unknown".into();
    assert_eq!(
        dispatch(&m, &req, |_, _| panic!("must not execute"))
            .unwrap_err()
            .code,
        ErrorCode::InvalidInput
    );
    let mut req = request(&m);
    req.call.protocol.major += 1;
    assert_eq!(
        validate_request(&m, &req).unwrap_err().code,
        ErrorCode::UnsupportedVersion
    );
}

#[test]
fn rejects_duplicate_paths_nonfinite_and_wrong_type() {
    let m = manifest();
    for branches in [
        vec![
            Branch {
                path: vec![1],
                items: vec![],
            },
            Branch {
                path: vec![1],
                items: vec![],
            },
        ],
        vec![
            Branch {
                path: vec![2],
                items: vec![],
            },
            Branch {
                path: vec![1],
                items: vec![],
            },
        ],
        vec![Branch {
            path: vec![0],
            items: vec![Atom::Number(f64::NAN)],
        }],
        vec![Branch {
            path: vec![0],
            items: vec![Atom::Point([1.0, 2.0, 3.0])],
        }],
        vec![Branch {
            path: vec![0; MAX_PATH_DEPTH + 1],
            items: vec![],
        }],
    ] {
        let mut req = request(&m);
        req.inputs[0].value = Payload::Tree(branches);
        assert_eq!(
            encode_request(&m, &req).unwrap_err().code,
            ErrorCode::InvalidInput
        );
    }
}

#[test]
fn rejects_aggregate_budgets() {
    let mut m = manifest();
    m.nodes[0].inputs.push(port("second", Access::List));
    let mut req = request(&m);
    req.inputs[0].value = Payload::Tree(vec![Branch {
        path: vec![0],
        items: vec![Atom::Number(1.0); MAX_ITEMS],
    }]);
    req.inputs.push(NamedValue {
        key: "second".into(),
        value: Payload::List(vec![Atom::Number(1.0)]),
    });
    assert_eq!(
        validate_request(&m, &req).unwrap_err().code,
        ErrorCode::InvalidInput
    );
    let m = manifest();
    let mut req = request(&m);
    req.inputs[0].value = Payload::Tree(
        (0..=MAX_BRANCHES as u32)
            .map(|i| Branch {
                path: vec![i],
                items: vec![],
            })
            .collect(),
    );
    assert_eq!(
        validate_request(&m, &req).unwrap_err().code,
        ErrorCode::InvalidInput
    );
}

#[test]
fn rejects_unknown_fields_duplicate_fields_and_oversized_json() {
    let m = manifest();
    let req = request(&m);
    let bytes = encode_request(&m, &req).unwrap();
    let raw = String::from_utf8(bytes).unwrap();
    let extra = format!("{{\"extra\":0,{}", &raw[1..]);
    assert_eq!(
        decode_request(&m, extra.as_bytes()).unwrap_err().code,
        ErrorCode::InvalidJson
    );
    let duplicate = format!("{{\"inputs\":[],{}", &raw[1..]);
    assert_eq!(
        decode_request(&m, duplicate.as_bytes()).unwrap_err().code,
        ErrorCode::InvalidJson
    );
    assert_eq!(
        decode_request(&m, &vec![b' '; MAX_MESSAGE_BYTES + 1])
            .unwrap_err()
            .code,
        ErrorCode::TooLarge
    );
}

#[test]
fn host_validates_untrusted_reply_and_correlation() {
    let m = manifest();
    let req = request(&m);
    let mut reply = dispatch(&m, &req, echo).unwrap();
    reply.call.request_id += 1;
    assert_eq!(
        validate_response(&m, &req, &reply).unwrap_err().code,
        ErrorCode::IdentityMismatch
    );
    reply.call = req.call.clone();
    reply.outcome = Outcome::Ok(vec![]);
    assert_eq!(
        validate_response(&m, &req, &reply).unwrap_err().code,
        ErrorCode::InvalidOutput
    );
    reply.outcome = Outcome::Error(SdkError::new(ErrorCode::Cancelled, "a".repeat(1025)));
    assert_eq!(
        validate_response(&m, &req, &reply).unwrap_err().code,
        ErrorCode::InvalidOutput
    );
}

#[test]
fn dispatch_errors_are_structured() {
    let m = manifest();
    let req = request(&m);
    for (reply, expected) in [
        (
            dispatch(&m, &req, |_, _| Ok(vec![])).unwrap(),
            ErrorCode::InvalidOutput,
        ),
        (
            dispatch(&m, &req, |_, _| {
                Err(SdkError::new(ErrorCode::Cancelled, "cancelled"))
            })
            .unwrap(),
            ErrorCode::Cancelled,
        ),
        (
            dispatch(&m, &req, |_, _| panic!("test unwind")).unwrap(),
            ErrorCode::PluginPanicked,
        ),
    ] {
        validate_response(&m, &req, &reply).unwrap();
        let Outcome::Error(e) = reply.outcome else {
            panic!("expected failure")
        };
        assert_eq!(e.code, expected);
    }
}

#[test]
fn existing_native_types_are_not_silently_coerced() {
    use nodes::model::DataType;
    use nodes::node_access::InputAccess;
    assert_eq!(native_atom_type(DataType::Number), Some(AtomType::Number));
    assert_eq!(native_atom_type(DataType::Point), Some(AtomType::Point));
    assert_eq!(native_atom_type(DataType::Brep), None);
    assert_eq!(native_atom_type(DataType::Any), None);
    assert_eq!(native_access(InputAccess::Tree), Some(Access::Tree));
    assert_eq!(native_access(InputAccess::FirstItem), None);
    assert_eq!(native_access(InputAccess::Custom), None);
}
