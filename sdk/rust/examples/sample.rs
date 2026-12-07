use nodes_plugin_sdk::{
    Access, Atom, AtomType, ErrorCode, Manifest, NamedValue, NodeSpec, PROTOCOL, Payload,
    PortSpec, Release, SdkError, MAX_MESSAGE_BYTES, decode_request, dispatch, encode_manifest,
    encode_response,
};
use std::io::{self, Read, Write};

fn port(key: &str, label: &str, kind: AtomType) -> PortSpec {
    PortSpec { key: key.into(), label: label.into(), kind, access: Access::Item }
}

fn manifest() -> Manifest {
    Manifest {
        protocol: PROTOCOL,
        plugin_id: "example.geometry".into(),
        release: Release { major: 1, minor: 0, patch: 0 },
        title: "Geometry example".into(),
        license: "MIT OR Apache-2.0".into(),
        nodes: vec![NodeSpec {
            id: "scale_point".into(),
            title: "Scale point".into(),
            description: "Scale a point around the origin and return its distance.".into(),
            inputs: vec![
                port("point", "Point", AtomType::Point),
                port("factor", "Factor", AtomType::Number),
            ],
            outputs: vec![
                port("point", "Point", AtomType::Point),
                port("distance", "Distance", AtomType::Number),
            ],
        }],
    }
}

fn evaluate(id: &str, inputs: &[NamedValue]) -> Result<Vec<NamedValue>, SdkError> {
    match (id, inputs) {
        ("scale_point", [point, factor]) => {
            if let (Payload::Item(Atom::Point(p)), Payload::Item(Atom::Number(k))) =
                (&point.value, &factor.value)
            {
                let p = p.map(|v| v * k);
                let distance = p[0].hypot(p[1]).hypot(p[2]);
                return Ok(vec![
                    NamedValue { key: "point".into(), value: Payload::Item(Atom::Point(p)) },
                    NamedValue { key: "distance".into(), value: Payload::Item(Atom::Number(distance)) },
                ]);
            }
        }
        _ => {}
    }
    Err(SdkError::new(ErrorCode::EvaluationFailed, "unexpected input"))
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let manifest = manifest();
    let mut args = std::env::args().skip(1);
    let output = match (args.next().as_deref(), args.next()) {
        (Some("--manifest"), None) => encode_manifest(&manifest)?,
        (None, None) => {
            let mut bytes = Vec::new();
            io::stdin().lock().take((MAX_MESSAGE_BYTES + 1) as u64).read_to_end(&mut bytes)?;
            let request = decode_request(&manifest, &bytes)?;
            let reply = dispatch(&manifest, &request, evaluate)?;
            encode_response(&manifest, &request, &reply)?
        }
        _ => return Err("usage: sample [--manifest]".into()),
    };
    io::stdout().lock().write_all(&output)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use nodes_plugin_sdk::{Outcome, decode_response};

    #[test]
    fn example_returns_two_typed_outputs() -> Result<(), SdkError> {
        let manifest = manifest();
        let request = decode_request(
            &manifest,
            include_bytes!("../fixtures/scale_point.json"),
        )?;
        let reply = dispatch(&manifest, &request, evaluate)?;
        let bytes = encode_response(&manifest, &request, &reply)?;
        let reply = decode_response(&manifest, &request, &bytes)?;
        assert_eq!(
            reply.outcome,
            Outcome::Ok(vec![
                NamedValue { key: "point".into(), value: Payload::Item(Atom::Point([6.0, 8.0, 0.0])) },
                NamedValue { key: "distance".into(), value: Payload::Item(Atom::Number(10.0)) },
            ])
        );
        Ok(())
    }
}
