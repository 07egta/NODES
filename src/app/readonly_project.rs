//! Non-mutating, session-local protection for an opened desktop project.
use std::fs::{self, OpenOptions};
use std::io::ErrorKind;
use std::path::Path;

/// A missing destination is left to the existing atomic-save path. For an
/// existing file, require a regular file and an effective write-access probe.
/// Never create, truncate, or hold an advisory/exclusive lock here.
pub(super) fn protected(path: &Path) -> bool {
    let metadata = match fs::symlink_metadata(path) {
        Ok(metadata) => metadata,
        Err(error) => return error.kind() != ErrorKind::NotFound,
    };
    if !metadata.is_file() || metadata.permissions().readonly() {
        return true;
    }
    // Windows directory read-only attributes are not access control.
    #[cfg(unix)]
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty())
        && fs::metadata(parent).is_ok_and(|m| m.permissions().readonly())
    {
        return true;
    }
    let mut options = OpenOptions::new();
    options.write(true);
    // Atomic replacement also needs DELETE access and sharing permission.
    // Ask for access without changing bytes or attributes; drop immediately.
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        const GENERIC_WRITE: u32 = 0x4000_0000;
        const DELETE: u32 = 0x0001_0000;
        options.access_mode(GENERIC_WRITE | DELETE);
    }
    options.open(path).is_err()
}

/// Compare the selected destination with the original, including aliases via
/// relative components or symlinks. Existing destinations with failed access
/// probes are independently rejected by the save boundary.
pub(super) fn same_source(source: &Path, destination: &Path) -> bool {
    source == destination
        || fs::canonicalize(source)
            .ok()
            .zip(fs::canonicalize(destination).ok())
            .is_some_and(|(source, destination)| source == destination)
}
