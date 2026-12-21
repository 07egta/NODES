//! Versioned, data-only Rust plugin contract. No loader, FFI or graph mutation.
#![forbid(unsafe_code)]

use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::collections::BTreeSet;
use std::fmt;
use std::io::{self, Write};
use std::panic::{UnwindSafe, catch_unwind};

pub const MAX_MANIFEST_BYTES: usize = 64 * 1024;
pub const MAX_MESSAGE_BYTES: usize = 1024 * 1024;
pub const MAX_NODES: usize = 128;
pub const MAX_PORTS: usize = 32;
pub const MAX_ITEMS: usize = 16_384;
pub const MAX_BRANCHES: usize = 2_048;
pub const MAX_PATH_DEPTH: usize = 32;
const MAX_ERROR_BYTES: usize = 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProtocolVersion {
    pub major: u32,
    pub minor: u32,
}

pub const PROTOCOL: ProtocolVersion = ProtocolVersion { major: 1, minor: 0 };

/// Stable release identifiers, not a dependency resolver or prerelease parser.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Release {
    pub major: u32,
    pub minor: u32,
    pub patch: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AtomType {
    Number,
    Point,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Access {
    Item,
    List,
    Tree,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PortSpec {
    pub key: String,
    pub label: String,
    pub kind: AtomType,
    pub access: Access,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NodeSpec {
    pub id: String,
    pub title: String,
    pub description: String,
    pub inputs: Vec<PortSpec>,
    pub outputs: Vec<PortSpec>,
}

/// Inert declaration. Does not identify a file to load or grant any permission.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    pub protocol: ProtocolVersion,
    pub plugin_id: String,
    pub release: Release,
    pub title: String,
    pub license: String,
    pub nodes: Vec<NodeSpec>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "type",
    content = "value",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub enum Atom {
    Number(f64),
    Point([f64; 3]),
}

impl Atom {
    fn valid_for(self, kind: AtomType) -> bool {
        match (self, kind) {
            (Self::Number(x), AtomType::Number) => x.is_finite(),
            (Self::Point(p), AtomType::Point) => p.into_iter().all(f64::is_finite),
            _ => false,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Branch {
    pub path: Vec<u32>,
    pub items: Vec<Atom>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "access",
    content = "data",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub enum Payload {
    Item(Atom),
    List(Vec<Atom>),
    Tree(Vec<Branch>),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NamedValue {
    pub key: String,
    pub value: Payload,
}

/// Repeat the complete identity in a reply. A caller must verify it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CallId {
    pub protocol: ProtocolVersion,
    pub plugin_id: String,
    pub release: Release,
    pub node_id: String,
    pub request_id: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub call: CallId,
    pub inputs: Vec<NamedValue>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    InvalidJson,
    TooLarge,
    UnsupportedVersion,
    InvalidManifest,
    IncompatibleUpgrade,
    IdentityMismatch,
    UnknownNode,
    InvalidInput,
    InvalidOutput,
    EvaluationFailed,
    Cancelled,
    PluginPanicked,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SdkError {
    pub code: ErrorCode,
    pub message: String,
}

impl SdkError {
    pub fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }
}

impl fmt::Display for SdkError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:?}: {}", self.code, self.message)
    }
}

impl std::error::Error for SdkError {}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "status",
    content = "data",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub enum Outcome {
    Ok(Vec<NamedValue>),
    Error(SdkError),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Response {
    pub call: CallId,
    pub outcome: Outcome,
}

fn error(code: ErrorCode, message: &str) -> SdkError {
    SdkError::new(code, message)
}

fn protocol(version: ProtocolVersion) -> Result<(), SdkError> {
    if version != PROTOCOL {
        return Err(error(
            ErrorCode::UnsupportedVersion,
            "unsupported protocol version",
        ));
    }
    Ok(())
}

fn key(s: &str, separator: u8) -> bool {
    let bytes = s.as_bytes();
    !bytes.is_empty()
        && bytes.len() <= 64
        && bytes[0].is_ascii_lowercase()
        && bytes
            .iter()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || *b == separator)
        && !bytes.ends_with(&[separator])
}

fn namespace(s: &str) -> bool {
    s.len() <= 128 && s.contains('.') && s.split('.').all(|part| key(part, b'-'))
}

fn text(s: &str, max: usize) -> bool {
    !s.trim().is_empty() && s.len() <= max && !s.chars().any(char::is_control)
}

fn port_specs(ports: &[PortSpec]) -> bool {
    let mut keys = BTreeSet::new();
    ports.len() <= MAX_PORTS
        && ports
            .iter()
            .all(|p| key(&p.key, b'_') && text(&p.label, 128) && keys.insert(p.key.as_str()))
}

fn signature_equal(a: &[PortSpec], b: &[PortSpec]) -> bool {
    a.len() == b.len()
        && a.iter()
            .zip(b)
            .all(|(a, b)| a.key == b.key && a.kind == b.kind && a.access == b.access)
}

impl Manifest {
    pub fn validate(&self) -> Result<(), SdkError> {
        protocol(self.protocol)?;
        if !namespace(&self.plugin_id)
            || self.release.major == 0
            || !text(&self.title, 256)
            || !text(&self.license, 256)
            || self.nodes.is_empty()
            || self.nodes.len() > MAX_NODES
        {
            return Err(error(ErrorCode::InvalidManifest, "invalid plugin metadata"));
        }
        let mut ids = BTreeSet::new();
        for node in &self.nodes {
            if !key(&node.id, b'_')
                || !ids.insert(node.id.as_str())
                || !text(&node.title, 256)
                || !text(&node.description, 2048)
                || !port_specs(&node.inputs)
                || node.outputs.is_empty()
                || !port_specs(&node.outputs)
            {
                return Err(error(
                    ErrorCode::InvalidManifest,
                    "invalid node or port declaration",
                ));
            }
        }
        // Also bound manifests constructed directly through the Rust API.
        bounded_json(self, MAX_MANIFEST_BYTES)?;
        Ok(())
    }

    pub fn node(&self, id: &str) -> Option<&NodeSpec> {
        self.nodes.iter().find(|node| node.id == id)
    }

    /// Conservative structural check only; never grants trust or upgrades a graph.
    /// Existing ordered port signatures cannot change in a compatible release.
    pub fn check_upgrade_from(&self, old: &Self) -> Result<(), SdkError> {
        self.validate()?;
        old.validate()?;
        if self.plugin_id != old.plugin_id
            || self.release.major != old.release.major
            || self.release < old.release
            || (self.release == old.release && self != old)
            || (self.release.minor == old.release.minor && self.nodes.len() != old.nodes.len())
        {
            return Err(error(
                ErrorCode::IncompatibleUpgrade,
                "incompatible release identity",
            ));
        }
        for before in &old.nodes {
            let after = self
                .node(&before.id)
                .ok_or_else(|| error(ErrorCode::IncompatibleUpgrade, "existing node removed"))?;
            if !signature_equal(&before.inputs, &after.inputs)
                || !signature_equal(&before.outputs, &after.outputs)
            {
                return Err(error(
                    ErrorCode::IncompatibleUpgrade,
                    "existing port signature changed",
                ));
            }
        }
        Ok(())
    }
}

#[derive(Default)]
struct Budget {
    items: usize,
    branches: usize,
}

fn atoms(values: &[Atom], kind: AtomType, budget: &mut Budget) -> bool {
    budget.items = budget.items.saturating_add(values.len());
    budget.items <= MAX_ITEMS && values.iter().all(|v| v.valid_for(kind))
}

fn payload(value: &Payload, spec: &PortSpec, budget: &mut Budget) -> bool {
    match (value, spec.access) {
        (Payload::Item(v), Access::Item) => atoms(std::slice::from_ref(v), spec.kind, budget),
        (Payload::List(v), Access::List) => atoms(v, spec.kind, budget),
        (Payload::Tree(branches), Access::Tree) => {
            budget.branches = budget.branches.saturating_add(branches.len());
            budget.branches <= MAX_BRANCHES
                && branches.windows(2).all(|p| p[0].path < p[1].path)
                && branches
                    .iter()
                    .all(|b| b.path.len() <= MAX_PATH_DEPTH && atoms(&b.items, spec.kind, budget))
        }
        _ => false,
    }
}

fn values(specs: &[PortSpec], actual: &[NamedValue], code: ErrorCode) -> Result<(), SdkError> {
    let mut budget = Budget::default();
    if specs.len() != actual.len()
        || !specs
            .iter()
            .zip(actual)
            .all(|(spec, v)| spec.key == v.key && payload(&v.value, spec, &mut budget))
    {
        return Err(error(
            code,
            "port order, type, access, finite value or budget mismatch",
        ));
    }
    Ok(())
}

pub fn validate_request<'a>(
    manifest: &'a Manifest,
    request: &Request,
) -> Result<&'a NodeSpec, SdkError> {
    manifest.validate()?;
    protocol(request.call.protocol)?;
    if request.call.plugin_id != manifest.plugin_id || request.call.release != manifest.release {
        return Err(error(
            ErrorCode::IdentityMismatch,
            "plugin identity or exact release mismatch",
        ));
    }
    let spec = manifest
        .node(&request.call.node_id)
        .ok_or_else(|| error(ErrorCode::UnknownNode, "unknown node"))?;
    values(&spec.inputs, &request.inputs, ErrorCode::InvalidInput)?;
    bounded_json(request, MAX_MESSAGE_BYTES)?;
    Ok(spec)
}

fn valid_failure(e: &SdkError) -> bool {
    matches!(
        e.code,
        ErrorCode::EvaluationFailed
            | ErrorCode::Cancelled
            | ErrorCode::PluginPanicked
            | ErrorCode::InvalidOutput
    ) && text(&e.message, MAX_ERROR_BYTES)
}

/// Host-side validation is independent of the plugin's dispatch implementation.
pub fn validate_response(
    manifest: &Manifest,
    request: &Request,
    response: &Response,
) -> Result<(), SdkError> {
    let spec = validate_request(manifest, request)?;
    if request.call != response.call {
        return Err(error(
            ErrorCode::IdentityMismatch,
            "response identity mismatch",
        ));
    }
    match &response.outcome {
        Outcome::Ok(output) => values(&spec.outputs, output, ErrorCode::InvalidOutput)?,
        Outcome::Error(e) if valid_failure(e) => {}
        Outcome::Error(_) => {
            return Err(error(ErrorCode::InvalidOutput, "invalid structured error"));
        }
    }
    bounded_json(response, MAX_MESSAGE_BYTES)?;
    Ok(())
}

/// Call only a deliberately selected implementation, in its own executable.
/// Catching unwind is not an OS sandbox and cannot handle abort, hang or OOM.
pub fn dispatch<F>(
    manifest: &Manifest,
    request: &Request,
    evaluate: F,
) -> Result<Response, SdkError>
where
    F: FnOnce(&str, &[NamedValue]) -> Result<Vec<NamedValue>, SdkError> + UnwindSafe,
{
    let spec = validate_request(manifest, request)?;
    let outcome = match catch_unwind(|| evaluate(&request.call.node_id, &request.inputs)) {
        Ok(Ok(output)) => match values(&spec.outputs, &output, ErrorCode::InvalidOutput) {
            Ok(()) => Outcome::Ok(output),
            Err(e) => Outcome::Error(e),
        },
        Ok(Err(e)) if valid_failure(&e) => Outcome::Error(e),
        Ok(Err(_)) => Outcome::Error(error(ErrorCode::EvaluationFailed, "invalid plugin error")),
        Err(_) => Outcome::Error(error(ErrorCode::PluginPanicked, "plugin panicked")),
    };
    let mut response = Response {
        call: request.call.clone(),
        outcome,
    };
    if let Err(e) = bounded_json(&response, MAX_MESSAGE_BYTES) {
        if e.code != ErrorCode::TooLarge {
            return Err(e);
        }
        response.outcome = Outcome::Error(error(ErrorCode::InvalidOutput, "response byte limit"));
    }
    Ok(response)
}

fn decode<T: DeserializeOwned>(bytes: &[u8], max: usize) -> Result<T, SdkError> {
    if bytes.len() > max {
        return Err(error(ErrorCode::TooLarge, "JSON byte limit exceeded"));
    }
    serde_json::from_slice(bytes).map_err(|_| error(ErrorCode::InvalidJson, "invalid JSON message"))
}

struct BoundedWriter {
    bytes: Vec<u8>,
    max: usize,
    exceeded: bool,
}

impl Write for BoundedWriter {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if bytes.len() > self.max.saturating_sub(self.bytes.len()) {
            self.exceeded = true;
            return Err(io::Error::other("JSON byte limit exceeded"));
        }
        self.bytes.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn bounded_json<T: Serialize>(value: &T, max: usize) -> Result<Vec<u8>, SdkError> {
    let mut writer = BoundedWriter {
        bytes: Vec::new(),
        max,
        exceeded: false,
    };
    if serde_json::to_writer(&mut writer, value).is_err() {
        let code = if writer.exceeded {
            ErrorCode::TooLarge
        } else {
            ErrorCode::InvalidJson
        };
        return Err(error(code, "could not encode bounded JSON"));
    }
    Ok(writer.bytes)
}

pub fn decode_manifest(bytes: &[u8]) -> Result<Manifest, SdkError> {
    let manifest: Manifest = decode(bytes, MAX_MANIFEST_BYTES)?;
    manifest.validate()?;
    Ok(manifest)
}

pub fn encode_manifest(manifest: &Manifest) -> Result<Vec<u8>, SdkError> {
    manifest.validate()?;
    bounded_json(manifest, MAX_MANIFEST_BYTES)
}

pub fn decode_request(manifest: &Manifest, bytes: &[u8]) -> Result<Request, SdkError> {
    let request: Request = decode(bytes, MAX_MESSAGE_BYTES)?;
    validate_request(manifest, &request)?;
    Ok(request)
}

pub fn encode_request(manifest: &Manifest, request: &Request) -> Result<Vec<u8>, SdkError> {
    validate_request(manifest, request)?;
    bounded_json(request, MAX_MESSAGE_BYTES)
}

pub fn decode_response(
    manifest: &Manifest,
    request: &Request,
    bytes: &[u8],
) -> Result<Response, SdkError> {
    let response: Response = decode(bytes, MAX_MESSAGE_BYTES)?;
    validate_response(manifest, request, &response)?;
    Ok(response)
}

pub fn encode_response(
    manifest: &Manifest,
    request: &Request,
    response: &Response,
) -> Result<Vec<u8>, SdkError> {
    validate_response(manifest, request, response)?;
    bounded_json(response, MAX_MESSAGE_BYTES)
}

#[path = "extension.rs"]
pub mod extension;
