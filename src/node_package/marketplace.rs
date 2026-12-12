//! Versioned, offline catalog of explicitly approved data-only Cluster packages.
//! No evaluation, network, native loader, or change to the project codec.
use super::{MAX_PACKAGE_BYTES, Manifest, Package, read_regular};
use crate::model::Graph;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

pub const MAX_LIBRARY_BYTES: usize = 16 * 1024 * 1024;
pub const MAX_RELEASES: usize = 64;
const FORMAT: &str = "nodes-local-marketplace";
pub const MARKETPLACE_VERSION: u32 = 1;

#[derive(Debug, Clone, Serialize)]
pub struct ReleaseInfo {
    pub manifest: Manifest,
    pub sha256: String,
    pub active: bool,
    pub license_supported: bool,
    pub permissions: &'static str,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Release {
    id: String,
    version: String,
    sha256: String,
    active: bool,
    package_json: String,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Catalog {
    format: String,
    schema_version: u32,
    releases: Vec<Release>,
}

#[derive(Debug)]
pub struct Marketplace {
    catalog: Catalog,
}

impl Default for Marketplace {
    fn default() -> Self {
        Self {
            catalog: Catalog {
                format: FORMAT.into(),
                schema_version: MARKETPLACE_VERSION,
                releases: Vec::new(),
            },
        }
    }
}

pub fn sha256(bytes: &[u8]) -> String {
    let hex = b"0123456789abcdef";
    let mut result = String::with_capacity(64);
    for &byte in Sha256::digest(bytes).iter() {
        result.push(char::from(hex[usize::from(byte >> 4)]));
        result.push(char::from(hex[usize::from(byte & 15)]));
    }
    result
}

fn allowed_license(license: &str) -> bool {
    matches!(
        license,
        "MIT" | "Apache-2.0" | "BSD-2-Clause" | "BSD-3-Clause" | "0BSD" | "MIT OR Apache-2.0"
    )
}

fn info(package: &Package, digest: String, active: bool) -> ReleaseInfo {
    let manifest: Manifest = package.info().manifest.clone();
    ReleaseInfo {
        license_supported: allowed_license(&manifest.license),
        manifest,
        sha256: digest,
        active,
        permissions: "data-only Cluster; no script, native code or automatic evaluation",
    }
}

impl Release {
    fn package(&self) -> Result<Package, String> {
        let bytes = self.package_json.as_bytes();
        if bytes.len() > MAX_PACKAGE_BYTES || sha256(bytes) != self.sha256 {
            return Err("パッケージのサイズまたは SHA-256 が一致しません。".into());
        }
        let package = Package::decode(bytes)?;
        let manifest = package.info().manifest;
        if manifest.id != self.id
            || manifest.version != self.version
            || !allowed_license(&manifest.license)
        {
            return Err("登録情報またはライセンスが一致しません。".into());
        }
        Ok(package)
    }
}

impl Marketplace {
    /// Inspect exact input bytes without installing or executing them.
    pub fn inspect(bytes: &[u8]) -> Result<ReleaseInfo, String> {
        let package = Package::decode(bytes)?;
        Ok(info(&package, sha256(bytes), false))
    }

    pub fn read_package(path: &Path) -> Result<Vec<u8>, String> {
        read_regular(path, MAX_PACKAGE_BYTES)
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, String> {
        if bytes.len() > MAX_LIBRARY_BYTES {
            return Err("ライブラリのサイズ上限を超えています。".into());
        }
        let catalog: Catalog = serde_json::from_slice(bytes)
            .map_err(|e| format!("ライブラリ JSON が正しくありません: {e}"))?;
        if catalog.format != FORMAT || catalog.schema_version != MARKETPLACE_VERSION {
            return Err("未対応のライブラリ形式です。".into());
        }
        if catalog.releases.len() > MAX_RELEASES {
            return Err("登録件数の上限を超えています。".into());
        }
        let mut identities = BTreeSet::new();
        let mut active = BTreeMap::new();
        for release in &catalog.releases {
            release.package()?;
            if !identities.insert((&release.id, &release.version)) {
                return Err("同一 ID・バージョンが重複しています。".into());
            }
            let count = active.entry(&release.id).or_insert(0usize);
            if release.active {
                *count += 1;
            }
        }
        if active.values().any(|&count| count != 1) {
            return Err("各パッケージに選択済みバージョンが一つ必要です。".into());
        }
        drop(identities);
        drop(active);
        Ok(Self { catalog })
    }

    pub fn encode(&self) -> Result<Vec<u8>, String> {
        let bytes = serde_json::to_vec(&self.catalog)
            .map_err(|e| format!("ライブラリを保存できません: {e}"))?;
        if bytes.len() > MAX_LIBRARY_BYTES {
            return Err("ライブラリのサイズ上限を超えています。".into());
        }
        Ok(bytes)
    }

    pub fn load(path: &Path) -> Result<Self, String> {
        Self::decode(&read_regular(path, MAX_LIBRARY_BYTES)?)
    }

    /// The caller must serialize writers to the same path.
    pub fn save(&self, path: &Path) -> Result<(), String> {
        crate::persistence::save_bytes_atomic(path, &self.encode()?)
    }

    /// The caller must obtain explicit approval for this exact digest and license.
    /// A new release never replaces an existing ID/version or auto-selects an upgrade.
    pub fn install(
        &mut self,
        bytes: &[u8],
        approved_sha256: &str,
        approved_license: &str,
    ) -> Result<ReleaseInfo, String> {
        let package = Package::decode(bytes)?;
        let digest = sha256(bytes);
        let manifest = package.info().manifest;
        if digest != approved_sha256 {
            return Err("承認した SHA-256 とパッケージが一致しません。".into());
        }
        if manifest.license != approved_license || !allowed_license(approved_license) {
            return Err("ライセンスの承認または互換性を確認できません。".into());
        }
        if self.catalog.releases.len() >= MAX_RELEASES {
            return Err("登録件数の上限を超えています。".into());
        }
        if self
            .catalog
            .releases
            .iter()
            .any(|r| r.id == manifest.id && r.version == manifest.version)
        {
            return Err("同一 ID・バージョンは既に登録されています。".into());
        }
        let active = !self.catalog.releases.iter().any(|r| r.id == manifest.id);
        let release = Release {
            id: manifest.id.clone(),
            version: manifest.version.clone(),
            sha256: digest.clone(),
            active,
            package_json: std::str::from_utf8(bytes)
                .map_err(|_| "UTF-8 パッケージが必要です。".to_string())?
                .into(),
        };
        // Bound the escaped JSON representation, not just the source package size.
        let encoded_release = serde_json::to_vec(&release).map_err(|e| e.to_string())?;
        if self.encode()?.len() + encoded_release.len() + 1 > MAX_LIBRARY_BYTES {
            return Err("ライブラリのサイズ上限を超えています。".into());
        }
        self.catalog.releases.push(release);
        Ok(info(&package, digest, active))
    }

    /// Literal, case-insensitive metadata search; Japanese text is retained.
    /// Tags act as local categories. No network or evaluation occurs.
    pub fn search(&self, query: &str) -> Result<Vec<ReleaseInfo>, String> {
        let query = query.to_lowercase();
        let mut results = Vec::new();
        for release in &self.catalog.releases {
            let package = release.package()?;
            let manifest = package.info().manifest;
            if [
                &manifest.id,
                &manifest.title,
                &manifest.author,
                &manifest.description,
                &manifest.license,
            ]
            .into_iter()
            .chain(manifest.tags.iter())
            .any(|field| field.to_lowercase().contains(&query))
            {
                results.push(info(&package, release.sha256.clone(), release.active));
            }
        }
        results.sort_by(|a, b| {
            a.manifest.id.cmp(&b.manifest.id).then_with(|| {
                let key = |v: &str| {
                    let mut parts = v.split('.').filter_map(|s| s.parse::<u64>().ok());
                    (parts.next(), parts.next(), parts.next())
                };
                key(&b.manifest.version).cmp(&key(&a.manifest.version))
            })
        });
        Ok(results)
    }

    /// Explicit update or rollback. Already imported graphs are independent copies.
    pub fn select(&mut self, id: &str, version: &str) -> Result<(), String> {
        self.release(id, version)?;
        for release in &mut self.catalog.releases {
            if release.id == id {
                release.active = release.version == version;
            }
        }
        Ok(())
    }

    /// Removing a selected release is refused while other versions remain.
    pub fn uninstall(&mut self, id: &str, version: &str) -> Result<(), String> {
        let release = self.release(id, version)?;
        if release.active
            && self
                .catalog
                .releases
                .iter()
                .any(|r| r.id == id && r.version != version)
        {
            return Err("先に別のバージョンを選択してください。".into());
        }
        self.catalog
            .releases
            .retain(|r| r.id != id || r.version != version);
        Ok(())
    }

    fn release(&self, id: &str, version: &str) -> Result<&Release, String> {
        self.catalog
            .releases
            .iter()
            .find(|r| r.id == id && r.version == version)
            .ok_or_else(|| "指定の ID・バージョンは登録されていません。".into())
    }

    /// Export original bytes, preserving the approved digest and v1 format.
    pub fn package_bytes(&self, id: &str, version: &str) -> Result<&[u8], String> {
        let release = self.release(id, version)?;
        release.package()?;
        Ok(release.package_json.as_bytes())
    }

    /// Import an explicitly pinned release via the existing transactional importer.
    pub fn import_into(&self, graph: &mut Graph, id: &str, version: &str) -> Result<u64, String> {
        self.release(id, version)?.package()?.import_into(graph)
    }

    pub fn active_version(&self, id: &str) -> Option<&str> {
        self.catalog
            .releases
            .iter()
            .find(|r| r.id == id && r.active)
            .map(|r| r.version.as_str())
    }
}
