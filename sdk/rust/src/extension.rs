//! Inert extension declarations, exact dependency pins and typed CAD calls.
//! This module never loads code, verifies a signature, or mutates a project.

use super::{
    ErrorCode, MAX_MANIFEST_BYTES, MAX_MESSAGE_BYTES, Manifest, NamedValue, Outcome, PortSpec,
    ProtocolVersion, Release, SdkError, bounded_json, decode, error, key, namespace, port_specs,
    protocol, signature_equal, text, valid_failure, values,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

pub const EXTENSION_SCHEMA: u32 = 1;
pub const MAX_DEPENDENCIES: usize = 32;
pub const MAX_INSTALLED_RELEASES: usize = 64;
pub const MAX_COMMANDS: usize = 128;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Permission {
    EvaluateNode,
    ReadProject,
    EditProject,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CommandEffect {
    ReadOnly,
    EditProject,
}

impl CommandEffect {
    pub fn permission(self) -> Permission {
        match self {
            Self::ReadOnly => Permission::ReadProject,
            Self::EditProject => Permission::EditProject,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CommandSpec {
    pub id: String,
    pub title: String,
    pub description: String,
    pub effect: CommandEffect,
    pub inputs: Vec<PortSpec>,
    pub outputs: Vec<PortSpec>,
}

/// Pin the exact bytes of a dependency, not a mutable catalog alias.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Dependency {
    pub plugin_id: String,
    pub release: Release,
    pub sha256: String,
}

/// Separate from the existing node wire protocol and .nodespkg format.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExtensionManifest {
    pub schema_version: u32,
    pub plugin_id: String,
    pub release: Release,
    pub title: String,
    pub license: String,
    pub permissions: Vec<Permission>,
    pub dependencies: Vec<Dependency>,
    pub nodes: Option<Manifest>,
    pub commands: Vec<CommandSpec>,
}

fn valid_digest(digest: &str) -> bool {
    digest.len() == 64
        && digest
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn invalid(message: &str) -> SdkError {
    error(ErrorCode::InvalidManifest, message)
}

impl ExtensionManifest {
    pub fn validate(&self) -> Result<(), SdkError> {
        if self.schema_version != EXTENSION_SCHEMA {
            return Err(error(
                ErrorCode::UnsupportedVersion,
                "unsupported extension schema",
            ));
        }
        if !namespace(&self.plugin_id)
            || self.release.major == 0
            || !text(&self.title, 256)
            || !text(&self.license, 256)
            || self.permissions.len() > 3
            || self.dependencies.len() > MAX_DEPENDENCIES
            || self.commands.len() > MAX_COMMANDS
            || (self.nodes.is_none() && self.commands.is_empty())
        {
            return Err(invalid("invalid extension declaration"));
        }
        let permissions: BTreeSet<_> = self.permissions.iter().copied().collect();
        if permissions.len() != self.permissions.len() {
            return Err(invalid("duplicate permission"));
        }
        let mut needed = BTreeSet::new();
        if let Some(nodes) = &self.nodes {
            nodes.validate()?;
            if nodes.plugin_id != self.plugin_id
                || nodes.release != self.release
                || nodes.license != self.license
            {
                return Err(invalid("node and extension identities differ"));
            }
            needed.insert(Permission::EvaluateNode);
        }
        let mut ids = BTreeSet::new();
        for command in &self.commands {
            if !key(&command.id, b'_')
                || !ids.insert(command.id.as_str())
                || !text(&command.title, 256)
                || !text(&command.description, 2048)
                || !port_specs(&command.inputs)
                || !port_specs(&command.outputs)
            {
                return Err(invalid("invalid or duplicate CAD command"));
            }
            needed.insert(command.effect.permission());
        }
        if needed != permissions {
            return Err(invalid(
                "declared permissions do not match the capabilities",
            ));
        }
        let mut deps = BTreeSet::new();
        for dep in &self.dependencies {
            if !namespace(&dep.plugin_id)
                || dep.plugin_id == self.plugin_id
                || dep.release.major == 0
                || !valid_digest(&dep.sha256)
                || !deps.insert(dep.plugin_id.as_str())
            {
                return Err(invalid("invalid, duplicate or self dependency"));
            }
        }
        bounded_json(self, MAX_MANIFEST_BYTES)?;
        Ok(())
    }

    /// Conservative compatibility: no implicit permission, license or dependency changes.
    /// The host must still verify bytes and explicitly approve the selected release.
    pub fn check_upgrade_from(&self, old: &Self) -> Result<(), SdkError> {
        self.validate()?;
        old.validate()?;
        let incompatible = || {
            error(
                ErrorCode::IncompatibleUpgrade,
                "extension release requires explicit migration or approval",
            )
        };
        if self.plugin_id != old.plugin_id
            || self.release.major != old.release.major
            || self.release < old.release
            || (self.release == old.release && self != old)
            || self.license != old.license
            || self.permissions.iter().copied().collect::<BTreeSet<_>>()
                != old.permissions.iter().copied().collect::<BTreeSet<_>>()
            || self.dependencies != old.dependencies
            || (self.release.minor == old.release.minor
                && self.commands.len() != old.commands.len())
        {
            return Err(incompatible());
        }
        match (&self.nodes, &old.nodes) {
            (Some(after), Some(before)) => after.check_upgrade_from(before)?,
            (None, None) => {}
            _ => return Err(incompatible()),
        }
        for before in &old.commands {
            let after = self
                .commands
                .iter()
                .find(|command| command.id == before.id)
                .ok_or_else(incompatible)?;
            if after.effect != before.effect
                || !signature_equal(&after.inputs, &before.inputs)
                || !signature_equal(&after.outputs, &before.outputs)
            {
                return Err(incompatible());
            }
        }
        Ok(())
    }
}

pub fn decode_extension(bytes: &[u8]) -> Result<ExtensionManifest, SdkError> {
    let manifest: ExtensionManifest = decode(bytes, MAX_MANIFEST_BYTES)?;
    manifest.validate()?;
    Ok(manifest)
}

pub fn encode_extension(manifest: &ExtensionManifest) -> Result<Vec<u8>, SdkError> {
    manifest.validate()?;
    bounded_json(manifest, MAX_MANIFEST_BYTES)
}

/// The host must establish this digest from approved, verified package bytes.
/// This reference is not proof of a signature or of trusted installation.
pub struct InstalledExtension<'a> {
    pub manifest: &'a ExtensionManifest,
    pub approved_sha256: &'a str,
}

struct Resolver<'a> {
    catalog: BTreeMap<(&'a str, Release), &'a InstalledExtension<'a>>,
    active: BTreeSet<String>,
    chosen: BTreeMap<String, (Release, String)>,
    ordered: Vec<Dependency>,
}

impl Resolver<'_> {
    fn visit(&mut self, dep: &Dependency) -> Result<(), SdkError> {
        if self.active.contains(&dep.plugin_id) {
            return Err(invalid("cyclic extension dependency"));
        }
        if let Some((release, digest)) = self.chosen.get(&dep.plugin_id) {
            if *release != dep.release || digest != &dep.sha256 {
                return Err(invalid("conflicting exact dependency pins"));
            }
            return Ok(());
        }
        let entry = *self
            .catalog
            .get(&(dep.plugin_id.as_str(), dep.release))
            .ok_or_else(|| invalid("missing exact dependency release"))?;
        if entry.approved_sha256 != dep.sha256 {
            return Err(invalid("dependency digest mismatch"));
        }
        self.active.insert(dep.plugin_id.clone());
        for child in &entry.manifest.dependencies {
            self.visit(child)?;
        }
        self.active.remove(&dep.plugin_id);
        self.chosen
            .insert(dep.plugin_id.clone(), (dep.release, dep.sha256.clone()));
        self.ordered.push(dep.clone());
        Ok(())
    }
}

/// Resolve only the given local catalog; dependencies precede their dependents.
/// Does not install, download, upgrade, grant permissions, or execute anything.
/// A single plugin identity cannot resolve to two releases in one closure.
pub fn resolve_dependencies(
    root: &ExtensionManifest,
    installed: &[InstalledExtension<'_>],
) -> Result<Vec<Dependency>, SdkError> {
    root.validate()?;
    if installed.len() > MAX_INSTALLED_RELEASES {
        return Err(invalid("local dependency catalog exceeds release limit"));
    }
    let mut resolver = Resolver {
        catalog: BTreeMap::new(),
        active: BTreeSet::from([root.plugin_id.clone()]),
        chosen: BTreeMap::new(),
        ordered: Vec::new(),
    };
    for entry in installed {
        entry.manifest.validate()?;
        if !valid_digest(entry.approved_sha256)
            || resolver
                .catalog
                .insert(
                    (entry.manifest.plugin_id.as_str(), entry.manifest.release),
                    entry,
                )
                .is_some()
        {
            return Err(invalid("invalid or duplicate local release"));
        }
    }
    for dep in &root.dependencies {
        resolver.visit(dep)?;
    }
    Ok(resolver.ordered)
}

/// A command has its own namespace and correlation identity, not a NodeKind.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CommandId {
    pub protocol: ProtocolVersion,
    pub plugin_id: String,
    pub release: Release,
    pub command_id: String,
    pub request_id: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CommandRequest {
    pub call: CommandId,
    pub inputs: Vec<NamedValue>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CommandResponse {
    pub call: CommandId,
    pub outcome: Outcome,
}

/// Approval must be supplied by the host for this exact invocation.
/// This check is not a substitute for the host's session/revision/permission gate.
pub fn validate_command<'a>(
    manifest: &'a ExtensionManifest,
    request: &CommandRequest,
    approved: Option<Permission>,
) -> Result<&'a CommandSpec, SdkError> {
    manifest.validate()?;
    protocol(request.call.protocol)?;
    if request.call.plugin_id != manifest.plugin_id || request.call.release != manifest.release {
        return Err(error(
            ErrorCode::IdentityMismatch,
            "command release identity mismatch",
        ));
    }
    let command = manifest
        .commands
        .iter()
        .find(|c| c.id == request.call.command_id)
        .ok_or_else(|| error(ErrorCode::UnknownNode, "unknown extension command"))?;
    if approved != Some(command.effect.permission()) {
        return Err(error(
            ErrorCode::InvalidInput,
            "command permission not explicitly approved",
        ));
    }
    values(&command.inputs, &request.inputs, ErrorCode::InvalidInput)?;
    bounded_json(request, MAX_MESSAGE_BYTES)?;
    Ok(command)
}

pub fn validate_command_response(
    manifest: &ExtensionManifest,
    request: &CommandRequest,
    approved: Option<Permission>,
    response: &CommandResponse,
) -> Result<(), SdkError> {
    let command = validate_command(manifest, request, approved)?;
    if request.call != response.call {
        return Err(error(
            ErrorCode::IdentityMismatch,
            "command response identity mismatch",
        ));
    }
    match &response.outcome {
        Outcome::Ok(output) => values(&command.outputs, output, ErrorCode::InvalidOutput)?,
        Outcome::Error(e) if valid_failure(e) => {}
        Outcome::Error(_) => {
            return Err(error(ErrorCode::InvalidOutput, "invalid structured error"));
        }
    }
    bounded_json(response, MAX_MESSAGE_BYTES)?;
    Ok(())
}

pub fn decode_command(
    manifest: &ExtensionManifest,
    bytes: &[u8],
    approved: Option<Permission>,
) -> Result<CommandRequest, SdkError> {
    let request = decode(bytes, MAX_MESSAGE_BYTES)?;
    validate_command(manifest, &request, approved)?;
    Ok(request)
}

pub fn decode_command_response(
    manifest: &ExtensionManifest,
    request: &CommandRequest,
    approved: Option<Permission>,
    bytes: &[u8],
) -> Result<CommandResponse, SdkError> {
    let response = decode(bytes, MAX_MESSAGE_BYTES)?;
    validate_command_response(manifest, request, approved, &response)?;
    Ok(response)
}

pub fn encode_command(
    manifest: &ExtensionManifest,
    request: &CommandRequest,
    approved: Option<Permission>,
) -> Result<Vec<u8>, SdkError> {
    validate_command(manifest, request, approved)?;
    bounded_json(request, MAX_MESSAGE_BYTES)
}

pub fn encode_command_response(
    manifest: &ExtensionManifest,
    request: &CommandRequest,
    approved: Option<Permission>,
    response: &CommandResponse,
) -> Result<Vec<u8>, SdkError> {
    validate_command_response(manifest, request, approved, response)?;
    bounded_json(response, MAX_MESSAGE_BYTES)
}

#[cfg(test)]
#[path = "extension_tests.rs"]
mod tests;
