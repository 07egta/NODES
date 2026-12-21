use nodes_plugin_sdk::{
    Access, Atom, AtomType, ErrorCode, MAX_MESSAGE_BYTES, Manifest, NamedValue, NodeSpec, PROTOCOL,
    Payload, PortSpec, Release, SdkError, decode_request, dispatch, encode_manifest,
    encode_response,
};
use std::io::{self, Read, Write};

fn port(key: &str, label: &str, kind: AtomType, access: Access) -> PortSpec {
    PortSpec {
        key: key.into(),
        label: label.into(),
        kind,
        access,
    }
}

fn manifest() -> Manifest {
    Manifest {
        protocol: PROTOCOL,
        plugin_id: "example.point-report".into(),
        release: Release {
            major: 1,
            minor: 0,
            patch: 0,
        },
        title: "Point report".into(),
        license: "MIT OR Apache-2.0".into(),
        nodes: vec![NodeSpec {
            id: "point_report".into(),
            title: "Point report".into(),
            description: "Report signed height, datum projection and XYZ coordinates.".into(),
            inputs: vec![
                port("point", "Point", AtomType::Point, Access::Item),
                port("datum", "Datum", AtomType::Number, Access::Item),
            ],
            outputs: vec![
                port(
                    "height_delta",
                    "Height delta",
                    AtomType::Number,
                    Access::Item,
                ),
                port(
                    "projected",
                    "Projected point",
                    AtomType::Point,
                    Access::Item,
                ),
                port("coordinates", "XYZ", AtomType::Number, Access::List),
            ],
        }],
    }
}

fn evaluate(id: &str, inputs: &[NamedValue]) -> Result<Vec<NamedValue>, SdkError> {
    let ("point_report", [point, datum]) = (id, inputs) else {
        return Err(SdkError::new(
            ErrorCode::EvaluationFailed,
            "unexpected node",
        ));
    };
    let (Payload::Item(Atom::Point(p)), Payload::Item(Atom::Number(z))) =
        (&point.value, &datum.value)
    else {
        return Err(SdkError::new(
            ErrorCode::EvaluationFailed,
            "unexpected input",
        ));
    };
    let height = p[2] - z;
    if !height.is_finite() {
        return Err(SdkError::new(
            ErrorCode::EvaluationFailed,
            "height delta is outside the finite number range",
        ));
    }
    Ok(vec![
        NamedValue {
            key: "height_delta".into(),
            value: Payload::Item(Atom::Number(height)),
        },
        NamedValue {
            key: "projected".into(),
            value: Payload::Item(Atom::Point([p[0], p[1], *z])),
        },
        NamedValue {
            key: "coordinates".into(),
            value: Payload::List(p.iter().copied().map(Atom::Number).collect()),
        },
    ])
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let manifest = manifest();
    let mut args = std::env::args().skip(1);
    let output = match (args.next().as_deref(), args.next()) {
        (Some("--manifest"), None) => encode_manifest(&manifest)?,
        (None, None) => {
            let mut bytes = Vec::new();
            io::stdin()
                .lock()
                .take((MAX_MESSAGE_BYTES + 1) as u64)
                .read_to_end(&mut bytes)?;
            let request = decode_request(&manifest, &bytes)?;
            let response = dispatch(&manifest, &request, evaluate)?;
            encode_response(&manifest, &request, &response)?
        }
        _ => return Err("usage: multi_output_report [--manifest]".into()),
    };
    let mut stdout = io::stdout().lock();
    stdout.write_all(&output)?;
    stdout.write_all(b"\n")?;
    stdout.flush()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use nodes_plugin_sdk::{Outcome, Request, decode_manifest, decode_response, validate_response};
    use serde_json::{Value, json};

    const REQUEST: &[u8] = include_bytes!("../fixtures/point_report_request.json");
    const EXPECTED: &[u8] = include_bytes!("../fixtures/point_report_response.json");

    fn request(m: &Manifest) -> Request {
        decode_request(m, REQUEST).unwrap()
    }

    #[test]
    fn declaration_roundtrip_and_stable_keys() {
        let m = manifest();
        let decoded = decode_manifest(&encode_manifest(&m).unwrap()).unwrap();
        assert_eq!(decoded, m);
        let spec = decoded.node("point_report").unwrap();
        let ports: Vec<_> = spec
            .outputs
            .iter()
            .map(|p| (p.key.as_str(), p.kind, p.access))
            .collect();
        assert_eq!(
            ports,
            [
                ("height_delta", AtomType::Number, Access::Item),
                ("projected", AtomType::Point, Access::Item),
                ("coordinates", AtomType::Number, Access::List),
            ]
        );
        assert!(decoded.node("unknown").is_none());

        let mut next = decoded.clone();
        next.release.patch = 1;
        next.nodes[0].outputs[0].label = "Height (renamed)".into();
        next.check_upgrade_from(&decoded).unwrap();
        next.nodes[0].outputs.swap(0, 1);
        assert_eq!(
            next.check_upgrade_from(&decoded).unwrap_err().code,
            ErrorCode::IncompatibleUpgrade
        );
    }

    #[test]
    fn duplicate_node_and_port_declarations_are_rejected() {
        let mut m = manifest();
        let duplicate_node = m.nodes[0].clone();
        m.nodes.push(duplicate_node);
        assert_eq!(m.validate().unwrap_err().code, ErrorCode::InvalidManifest);

        let mut m = manifest();
        m.nodes[0].outputs[1].key = "height_delta".into();
        assert_eq!(m.validate().unwrap_err().code, ErrorCode::InvalidManifest);
    }

    #[test]
    fn literal_request_and_response_match() {
        let m = manifest();
        let req = request(&m);
        let reply = dispatch(&m, &req, evaluate).unwrap();
        let encoded = encode_response(&m, &req, &reply).unwrap();
        let actual: Value = serde_json::from_slice(&encoded).unwrap();
        let expected: Value = serde_json::from_slice(EXPECTED).unwrap();
        assert_eq!(actual, expected);
        assert_eq!(decode_response(&m, &req, EXPECTED).unwrap(), reply);
    }

    #[test]
    fn negative_and_zero_height_preserve_other_ports() {
        let m = manifest();
        for (datum, expected) in [(20.0, -8.0), (12.0, 0.0)] {
            let mut req = request(&m);
            req.inputs[1].value = Payload::Item(Atom::Number(datum));
            let reply = dispatch(&m, &req, evaluate).unwrap();
            validate_response(&m, &req, &reply).unwrap();
            let Outcome::Ok(outputs) = reply.outcome else {
                panic!("expected successful report");
            };
            assert_eq!(outputs[0].value, Payload::Item(Atom::Number(expected)));
            assert_eq!(
                outputs[1].value,
                Payload::Item(Atom::Point([3.0, -4.0, datum]))
            );
            assert_eq!(
                outputs[2].value,
                Payload::List(vec![
                    Atom::Number(3.0),
                    Atom::Number(-4.0),
                    Atom::Number(12.0),
                ])
            );
        }
    }

    #[test]
    fn malformed_requests_fail_before_evaluation() {
        let m = manifest();
        let mut missing = request(&m);
        missing.inputs.pop();
        let mut reordered = request(&m);
        reordered.inputs.swap(0, 1);
        let mut wrong_type = request(&m);
        wrong_type.inputs[0].value = Payload::Item(Atom::Number(3.0));
        let mut nonfinite = request(&m);
        nonfinite.inputs[1].value = Payload::Item(Atom::Number(f64::NAN));
        let mut unknown = request(&m);
        unknown.call.node_id = "unknown".into();
        for (req, code) in [
            (missing, ErrorCode::InvalidInput),
            (reordered, ErrorCode::InvalidInput),
            (wrong_type, ErrorCode::InvalidInput),
            (nonfinite, ErrorCode::InvalidInput),
            (unknown, ErrorCode::UnknownNode),
        ] {
            let result = dispatch(&m, &req, |_, _| panic!("must not evaluate"));
            assert_eq!(result.unwrap_err().code, code);
        }
    }

    #[test]
    fn finite_input_overflow_returns_only_correlated_error() {
        let m = manifest();
        let mut req = request(&m);
        req.inputs[0].value = Payload::Item(Atom::Point([3.0, -4.0, f64::MAX]));
        req.inputs[1].value = Payload::Item(Atom::Number(-f64::MAX));
        let reply = dispatch(&m, &req, evaluate).unwrap();
        assert_eq!(reply.call, req.call);
        let Outcome::Error(error) = &reply.outcome else {
            panic!("overflow must not publish partial outputs");
        };
        assert_eq!(error.code, ErrorCode::EvaluationFailed);
        let encoded = encode_response(&m, &req, &reply).unwrap();
        assert_eq!(decode_response(&m, &req, &encoded).unwrap(), reply);
    }

    #[test]
    fn host_rejects_wrong_output_order_count_type_and_identity() {
        let m = manifest();
        let req = request(&m);
        let reply = dispatch(&m, &req, evaluate).unwrap();
        let Outcome::Ok(outputs) = &reply.outcome else {
            panic!("expected outputs");
        };
        let mut reordered = outputs.clone();
        reordered.swap(0, 1);
        let mut missing = outputs.clone();
        missing.pop();
        let mut wrong_type = outputs.clone();
        wrong_type[1].value = Payload::Item(Atom::Number(12.0));
        let mut wrong_access = outputs.clone();
        wrong_access[2].value = Payload::Item(Atom::Number(12.0));
        let mut duplicate = outputs.clone();
        duplicate[1].key = "height_delta".into();
        for invalid in [reordered, missing, wrong_type, wrong_access, duplicate] {
            let mut tampered = reply.clone();
            tampered.outcome = Outcome::Ok(invalid);
            assert_eq!(
                validate_response(&m, &req, &tampered).unwrap_err().code,
                ErrorCode::InvalidOutput
            );
        }
        let mut tampered = reply;
        tampered.call.request_id += 1;
        assert_eq!(
            validate_response(&m, &req, &tampered).unwrap_err().code,
            ErrorCode::IdentityMismatch
        );
    }

    #[test]
    fn sdk_v1_does_not_accept_string_data_ports() {
        let m = manifest();
        let req = request(&m);
        let mut declaration = serde_json::to_value(&m).unwrap();
        let mut response: Value = serde_json::from_slice(EXPECTED).unwrap();
        for unsupported in ["text", "string"] {
            declaration["nodes"][0]["outputs"][0]["kind"] = json!(unsupported);
            assert_eq!(
                decode_manifest(&serde_json::to_vec(&declaration).unwrap())
                    .unwrap_err()
                    .code,
                ErrorCode::InvalidJson
            );
            response["outcome"]["data"][0]["value"]["data"] =
                json!({"type": unsupported, "value": "height"});
            assert_eq!(
                decode_response(&m, &req, &serde_json::to_vec(&response).unwrap())
                    .unwrap_err()
                    .code,
                ErrorCode::InvalidJson
            );
        }
    }
}
