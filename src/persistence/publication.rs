//! Publish a fully written and synced staging file at a NEW destination
//! without ever replacing a file that already exists there.
//!
//! A hard link is the preferred atomic no-replace primitive. Platforms and
//! filesystems without hard links use an atomic no-replace rename instead:
//! `MoveFileExW` with `MOVEFILE_WRITE_THROUGH` and no replace flag on Windows,
//! `renameat2(RENAME_NOREPLACE)` on Linux, and `renamex_np(RENAME_EXCL)` on
//! macOS. The final path is never filled by copying. If no safe atomic
//! no-replace operation is available, publication fails closed.

use std::fs;
use std::io;
use std::path::Path;

/// Publish `staged` at `destination`, which must not exist yet.
///
/// The caller remains responsible for removing `staged` afterwards. On success
/// via a rename the staging path may already be gone.
pub fn publish_staged_file_no_replace(staged: &Path, destination: &Path) -> io::Result<()> {
    publish_staged_file_no_replace_with(
        staged,
        destination,
        hard_link_paths,
        publish_without_hard_link,
    )
}

fn hard_link_paths(staged: &Path, destination: &Path) -> io::Result<()> {
    fs::hard_link(staged, destination)
}

pub(crate) fn publish_staged_file_no_replace_with(
    staged: &Path,
    destination: &Path,
    hard_link: impl FnOnce(&Path, &Path) -> io::Result<()>,
    fallback: impl FnOnce(&Path, &Path) -> io::Result<()>,
) -> io::Result<()> {
    match hard_link(staged, destination) {
        Ok(()) => Ok(()),
        Err(error) if is_already_exists_error(&error) => Err(normalize_already_exists(error)),
        Err(error) if hard_link_failure_allows_fallback(&error) => fallback(staged, destination),
        Err(error) => Err(error),
    }
}

fn is_already_exists_error(error: &io::Error) -> bool {
    if error.kind() == io::ErrorKind::AlreadyExists {
        return true;
    }
    // ERROR_FILE_EXISTS (80) and ERROR_ALREADY_EXISTS (183).
    #[cfg(windows)]
    {
        if matches!(error.raw_os_error(), Some(80) | Some(183)) {
            return true;
        }
    }
    false
}

fn hard_link_failure_allows_fallback(error: &io::Error) -> bool {
    if error.kind() == io::ErrorKind::Unsupported {
        return true;
    }
    // Windows ERROR_INVALID_FUNCTION (1) and ERROR_NOT_SUPPORTED (50) are
    // returned by filesystems that do not implement hard links. Only those
    // specific filesystem errors allow fallback; access denied and path errors
    // are surfaced instead.
    #[cfg(windows)]
    {
        if matches!(error.raw_os_error(), Some(1) | Some(50)) {
            return true;
        }
    }
    // Unix filesystems without hard links report EPERM, ENOSYS or ENOTSUP /
    // EOPNOTSUPP. EACCES (PermissionDenied with another raw code) and path
    // errors are not treated as unsupported filesystems. Use the per-platform
    // errno values rather than unrelated numeric codes.
    #[cfg(target_os = "linux")]
    {
        if matches!(error.raw_os_error(), Some(1) | Some(38) | Some(95)) {
            return true;
        }
    }
    #[cfg(target_os = "macos")]
    {
        if matches!(error.raw_os_error(), Some(1) | Some(45) | Some(78)) {
            return true;
        }
    }
    #[cfg(all(unix, not(target_os = "linux"), not(target_os = "macos")))]
    {
        if matches!(error.raw_os_error(), Some(1) | Some(45) | Some(78)) {
            return true;
        }
    }
    false
}

fn publish_without_hard_link(staged: &Path, destination: &Path) -> io::Result<()> {
    rename_staged_file_no_replace(staged, destination).map_err(normalize_already_exists)
}

#[cfg(windows)]
fn rename_staged_file_no_replace(staged: &Path, destination: &Path) -> io::Result<()> {
    move_staged_file_no_replace(staged, destination)
}

#[cfg(windows)]
fn move_staged_file_no_replace(staged: &Path, destination: &Path) -> io::Result<()> {
    use windows_sys::Win32::Storage::FileSystem::{MOVEFILE_WRITE_THROUGH, MoveFileExW};

    let from = windows_wide_path(staged)?;
    let to = windows_wide_path(destination)?;
    // SAFETY: both pointers refer to live NUL-terminated UTF-16 buffers for
    // the duration of the call. MOVEFILE_WRITE_THROUGH is a valid flag and
    // MOVEFILE_REPLACE_EXISTING is deliberately omitted, so an existing
    // destination is never replaced. Unrelated failures are returned rather
    // than hidden by a non-atomic copy.
    let moved = unsafe { MoveFileExW(from.as_ptr(), to.as_ptr(), MOVEFILE_WRITE_THROUGH) };
    if moved == 0 {
        let error = io::Error::last_os_error();
        return Err(normalize_already_exists(error));
    }
    Ok(())
}

#[cfg(windows)]
fn windows_wide_path(path: &Path) -> io::Result<Vec<u16>> {
    use std::os::windows::ffi::OsStrExt;
    use std::path::{Component, Prefix};

    let raw: Vec<u16> = path.as_os_str().encode_wide().collect();
    if raw.contains(&0) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "path contains a NUL character",
        ));
    }
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::path::absolute(path)?
    };
    let wide: Vec<u16> = absolute.as_os_str().encode_wide().collect();
    if wide.contains(&0) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "path contains a NUL character",
        ));
    }
    let verbatim_or_device = matches!(
        absolute.components().next(),
        Some(Component::Prefix(prefix))
            if matches!(
                prefix.kind(),
                Prefix::Verbatim(_)
                    | Prefix::VerbatimDisk(_)
                    | Prefix::VerbatimUNC(_, _)
                    | Prefix::DeviceNS(_)
            )
    );
    let mut result = Vec::with_capacity(wide.len() + 8);
    if verbatim_or_device {
        result.extend_from_slice(&wide);
    } else if wide.starts_with(&[b'\\' as u16, b'\\' as u16]) {
        // \\server\share\... -> \\?\UNC\server\share\...
        result.extend("\\\\?\\UNC\\".encode_utf16());
        result.extend_from_slice(&wide[2..]);
    } else {
        result.extend("\\\\?\\".encode_utf16());
        result.extend_from_slice(&wide);
    }
    result.push(0);
    Ok(result)
}

#[cfg(target_os = "linux")]
fn rename_staged_file_no_replace(staged: &Path, destination: &Path) -> io::Result<()> {
    use core::ffi::c_char;
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;

    const AT_FDCWD: i32 = -100;
    const RENAME_NOREPLACE: u32 = 1;

    // SAFETY: declares the Linux renameat2(2) C ABI. Both path pointers refer
    // to live NUL-terminated buffers for the duration of the call.
    unsafe extern "C" {
        fn renameat2(
            olddirfd: i32,
            oldpath: *const c_char,
            newdirfd: i32,
            newpath: *const c_char,
            flags: u32,
        ) -> i32;
    }
    let old = CString::new(staged.as_os_str().as_bytes()).map_err(|_| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "staging path contains a NUL character",
        )
    })?;
    let new = CString::new(destination.as_os_str().as_bytes()).map_err(|_| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "destination path contains a NUL character",
        )
    })?;
    // SAFETY: both pointers refer to live NUL-terminated buffers; AT_FDCWD and
    // RENAME_NOREPLACE are valid flags for renameat2(2).
    let result = unsafe {
        renameat2(
            AT_FDCWD,
            old.as_ptr(),
            AT_FDCWD,
            new.as_ptr(),
            RENAME_NOREPLACE,
        )
    };
    if result == 0 {
        return Ok(());
    }
    let error = io::Error::last_os_error();
    match error.raw_os_error() {
        // EINVAL, ENOSYS or EOPNOTSUPP: this filesystem/kernel cannot perform
        // an atomic no-replace rename. Never fall back to copying into the
        // final path; fail closed with a clear error.
        Some(22) | Some(38) | Some(95) => Err(io::Error::new(
            io::ErrorKind::Unsupported,
            format!("atomic no-replace rename is unavailable: {error}"),
        )),
        _ => Err(normalize_already_exists(error)),
    }
}

#[cfg(target_os = "macos")]
fn rename_staged_file_no_replace(staged: &Path, destination: &Path) -> io::Result<()> {
    use core::ffi::c_char;
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;

    const RENAME_EXCL: u32 = 0x4;

    // SAFETY: declares the macOS renamex_np(2) C ABI. Both path pointers refer
    // to live NUL-terminated buffers for the duration of the call.
    unsafe extern "C" {
        fn renamex_np(from: *const c_char, to: *const c_char, flags: u32) -> i32;
    }
    let old = CString::new(staged.as_os_str().as_bytes()).map_err(|_| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "staging path contains a NUL character",
        )
    })?;
    let new = CString::new(destination.as_os_str().as_bytes()).map_err(|_| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "destination path contains a NUL character",
        )
    })?;
    // SAFETY: both pointers refer to live NUL-terminated buffers and
    // RENAME_EXCL is a valid flag for renamex_np(2).
    let result = unsafe { renamex_np(old.as_ptr(), new.as_ptr(), RENAME_EXCL) };
    if result == 0 {
        return Ok(());
    }
    let error = io::Error::last_os_error();
    match error.raw_os_error() {
        // ENOTSUP: this filesystem cannot perform an exclusive rename. Fail
        // closed instead of exposing a partial final file.
        Some(45) => Err(io::Error::new(
            io::ErrorKind::Unsupported,
            format!("atomic no-replace rename is unavailable: {error}"),
        )),
        _ => Err(normalize_already_exists(error)),
    }
}

#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
fn rename_staged_file_no_replace(_staged: &Path, _destination: &Path) -> io::Result<()> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "this platform has no atomic no-replace publication primitive",
    ))
}

fn normalize_already_exists(error: io::Error) -> io::Error {
    #[cfg(windows)]
    {
        if matches!(error.raw_os_error(), Some(80) | Some(183))
            && error.kind() != io::ErrorKind::AlreadyExists
        {
            return io::Error::new(io::ErrorKind::AlreadyExists, error);
        }
    }
    error
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT: AtomicU64 = AtomicU64::new(1);

    struct Scratch(PathBuf);

    impl Scratch {
        fn new(label: &str) -> Self {
            let path = std::env::temp_dir().join(format!(
                "nodes-publish-{label}-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn hard_link_publish_creates_new_destination_and_never_replaces() {
        let scratch = Scratch::new("hardlink");
        let staged = scratch.0.join("staged");
        let destination = scratch.0.join("linked.morph");
        fs::write(&staged, b"complete document").unwrap();
        publish_staged_file_no_replace(&staged, &destination).unwrap();
        assert_eq!(fs::read(&destination).unwrap(), b"complete document");

        let second = scratch.0.join("second");
        fs::write(&second, b"new document").unwrap();
        let error = publish_staged_file_no_replace(&second, &destination).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(fs::read(&destination).unwrap(), b"complete document");
        assert_eq!(fs::read(&second).unwrap(), b"new document");
    }

    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    #[test]
    fn unsupported_hard_link_uses_atomic_no_replace_rename_fallback() {
        let scratch = Scratch::new("fallback");
        let staged = scratch.0.join("staged");
        let destination = scratch.0.join("renamed.morph");
        fs::write(&staged, b"complete document").unwrap();
        let mut fallback_called = false;
        publish_staged_file_no_replace_with(
            &staged,
            &destination,
            |_, _| Err(io::Error::new(io::ErrorKind::Unsupported, "no hard links")),
            |staged, destination| {
                fallback_called = true;
                publish_without_hard_link(staged, destination)
            },
        )
        .unwrap();
        assert!(fallback_called);
        assert_eq!(fs::read(&destination).unwrap(), b"complete document");
        assert!(!staged.exists());
    }

    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    #[test]
    fn fallback_rename_never_replaces_a_competing_destination() {
        let scratch = Scratch::new("competitor");
        let staged = scratch.0.join("staged");
        let destination = scratch.0.join("competing.morph");
        fs::write(&staged, b"new document").unwrap();
        fs::write(&destination, b"competing file").unwrap();
        let error = publish_staged_file_no_replace_with(
            &staged,
            &destination,
            |_, _| Err(io::Error::new(io::ErrorKind::Unsupported, "no hard links")),
            publish_without_hard_link,
        )
        .unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(fs::read(&destination).unwrap(), b"competing file");
        assert_eq!(fs::read(&staged).unwrap(), b"new document");
    }

    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    #[test]
    fn fallback_rename_reports_unrelated_failure_without_touching_files() {
        let scratch = Scratch::new("rename-failure");
        let staged = scratch.0.join("staged");
        let destination = scratch.0.join("missing").join("never.morph");
        fs::write(&staged, b"new document").unwrap();
        let error = publish_without_hard_link(&staged, &destination).unwrap_err();
        assert_ne!(error.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(fs::read(&staged).unwrap(), b"new document");
        assert!(!destination.exists());
    }

    #[test]
    fn true_hard_link_failure_is_not_treated_as_unsupported() {
        let scratch = Scratch::new("true-failure");
        let staged = scratch.0.join("staged");
        let destination = scratch.0.join("never.morph");
        fs::write(&staged, b"new document").unwrap();
        let fallback_called = Cell::new(false);
        let error = publish_staged_file_no_replace_with(
            &staged,
            &destination,
            |_, _| Err(io::Error::new(io::ErrorKind::NotFound, "true failure")),
            |_, _| {
                fallback_called.set(true);
                Ok(())
            },
        )
        .unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::NotFound);
        assert!(!fallback_called.get());
        assert!(!destination.exists());
    }

    #[test]
    fn permission_denied_is_not_treated_as_unsupported_hard_link() {
        let scratch = Scratch::new("permission");
        let staged = scratch.0.join("staged");
        let destination = scratch.0.join("never.morph");
        fs::write(&staged, b"new document").unwrap();
        let fallback_called = Cell::new(false);
        let error = publish_staged_file_no_replace_with(
            &staged,
            &destination,
            |_, _| Err(io::Error::new(io::ErrorKind::PermissionDenied, "denied")),
            |_, _| {
                fallback_called.set(true);
                Ok(())
            },
        )
        .unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
        assert!(!fallback_called.get());
        assert!(!destination.exists());
    }

    #[cfg(unix)]
    #[test]
    fn unix_eacces_is_not_treated_as_unsupported_but_eperm_is() {
        let scratch = Scratch::new("unix-errno");
        let staged = scratch.0.join("staged");
        let destination = scratch.0.join("never.morph");
        fs::write(&staged, b"new document").unwrap();
        let fallback_called = Cell::new(false);
        let error = publish_staged_file_no_replace_with(
            &staged,
            &destination,
            |_, _| Err(io::Error::from_raw_os_error(13)),
            |_, _| {
                fallback_called.set(true);
                Ok(())
            },
        )
        .unwrap_err();
        assert_eq!(error.raw_os_error(), Some(13));
        assert!(!fallback_called.get());

        publish_staged_file_no_replace_with(
            &staged,
            &destination,
            |_, _| Err(io::Error::from_raw_os_error(1)),
            |_, _| {
                fallback_called.set(true);
                Ok(())
            },
        )
        .unwrap();
        assert!(fallback_called.get());
    }

    #[test]
    fn hard_link_collision_is_reported_without_fallback() {
        let scratch = Scratch::new("collision");
        let staged = scratch.0.join("staged");
        let destination = scratch.0.join("exists.morph");
        fs::write(&staged, b"new document").unwrap();
        let fallback_called = Cell::new(false);
        let error = publish_staged_file_no_replace_with(
            &staged,
            &destination,
            |_, _| Err(io::Error::new(io::ErrorKind::AlreadyExists, "exists")),
            |_, _| {
                fallback_called.set(true);
                Ok(())
            },
        )
        .unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
        assert!(!fallback_called.get());
    }

    #[cfg(windows)]
    fn wide_string(path: &Path) -> String {
        let wide = windows_wide_path(path).unwrap();
        assert_eq!(wide.last(), Some(&0));
        String::from_utf16(&wide[..wide.len() - 1]).unwrap()
    }

    #[cfg(windows)]
    #[test]
    fn windows_long_paths_are_verbatim_without_double_prefixing() {
        assert_eq!(
            wide_string(Path::new(r"C:\data\model.morph")),
            r"\\?\C:\data\model.morph"
        );
        assert_eq!(
            wide_string(Path::new(r"\\server\share\model.morph")),
            r"\\?\UNC\server\share\model.morph"
        );
        assert_eq!(
            wide_string(Path::new(r"\\?\C:\data\model.morph")),
            r"\\?\C:\data\model.morph"
        );
    }

    #[cfg(windows)]
    #[test]
    fn move_file_fallback_is_no_replace_and_write_through() {
        let scratch = Scratch::new("move");
        let staged = scratch.0.join("staged");
        let destination = scratch.0.join("moved.morph");
        fs::write(&staged, b"moved document").unwrap();
        move_staged_file_no_replace(&staged, &destination).unwrap();
        assert!(!staged.exists());
        assert_eq!(fs::read(&destination).unwrap(), b"moved document");

        let staged = scratch.0.join("staged-again");
        fs::write(&staged, b"must not replace").unwrap();
        let error = move_staged_file_no_replace(&staged, &destination).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(fs::read(&destination).unwrap(), b"moved document");
        assert_eq!(fs::read(&staged).unwrap(), b"must not replace");
    }
}
