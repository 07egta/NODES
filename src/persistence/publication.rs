//! Publish a fully written and synced staging file at a NEW destination
//! without ever replacing a file that already exists there.
//!
//! A hard link is the preferred atomic no-replace primitive. On filesystems
//! without hard links (exFAT, FAT32, some SMB shares) Windows uses
//! `MoveFileExW` with `MOVEFILE_WRITE_THROUGH` and no replace flag. Where no
//! atomic no-replace rename is available, the bytes are copied into a
//! destination created with `create_new` and removed again if the copy fails.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::Path;

/// Publish `staged` at `destination`, which must not exist yet.
///
/// The caller remains responsible for removing `staged` afterwards. On success
/// via a Windows rename the staging path may already be gone.
pub fn publish_staged_file_no_replace(staged: &Path, destination: &Path) -> io::Result<()> {
    publish_staged_file_no_replace_with(
        staged,
        destination,
        |from: &Path, to: &Path| fs::hard_link(from, to),
        publish_without_hard_link,
    )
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
    if matches!(
        error.kind(),
        io::ErrorKind::Unsupported | io::ErrorKind::PermissionDenied
    ) {
        return true;
    }
    // Windows ERROR_INVALID_FUNCTION (1) and ERROR_NOT_SUPPORTED (50) are
    // returned by filesystems that do not implement hard links. Some Unix
    // filesystems report EPERM instead, which is PermissionDenied above.
    #[cfg(windows)]
    {
        if matches!(error.raw_os_error(), Some(1) | Some(50)) {
            return true;
        }
    }
    false
}

fn publish_without_hard_link(staged: &Path, destination: &Path) -> io::Result<()> {
    #[cfg(windows)]
    match move_staged_file_no_replace(staged, destination) {
        Ok(()) => return Ok(()),
        Err(error) if is_already_exists_error(&error) => {
            return Err(normalize_already_exists(error));
        }
        // If the rename itself is unavailable or rejected, the exclusive-copy
        // fallback below is authoritative and still never replaces a file.
        Err(_) => {}
    }
    copy_exclusive_no_replace(staged, destination).map_err(normalize_already_exists)
}

#[cfg(windows)]
fn move_staged_file_no_replace(staged: &Path, destination: &Path) -> io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::{MOVEFILE_WRITE_THROUGH, MoveFileExW};

    let from: Vec<u16> = staged
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let to: Vec<u16> = destination
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    // SAFETY: both pointers refer to live NUL-terminated UTF-16 buffers for
    // the duration of the call. MOVEFILE_WRITE_THROUGH is a valid flag and
    // MOVEFILE_REPLACE_EXISTING is deliberately omitted, so an existing
    // destination is never replaced.
    let moved = unsafe { MoveFileExW(from.as_ptr(), to.as_ptr(), MOVEFILE_WRITE_THROUGH) };
    if moved == 0 {
        let error = io::Error::last_os_error();
        return Err(normalize_already_exists(error));
    }
    Ok(())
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

pub(crate) fn copy_exclusive_no_replace(staged: &Path, destination: &Path) -> io::Result<()> {
    copy_exclusive_no_replace_using(staged, destination, copy_all_bytes)
}

fn copy_all_bytes(source: &mut File, destination: &mut File) -> io::Result<()> {
    let mut buffer = [0u8; 64 * 1024];
    loop {
        let read = source.read(&mut buffer)?;
        if read == 0 {
            return Ok(());
        }
        destination.write_all(&buffer[..read])?;
    }
}

pub(crate) fn copy_exclusive_no_replace_using(
    staged: &Path,
    destination: &Path,
    copy: impl FnOnce(&mut File, &mut File) -> io::Result<()>,
) -> io::Result<()> {
    let mut source = File::open(staged)?;
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // Keep other handles from opening, renaming or deleting the incomplete
        // destination while it is being filled.
        options.share_mode(0);
    }
    let mut output = options
        .open(destination)
        .map_err(normalize_already_exists)?;
    let copied = copy(&mut source, &mut output)
        .and_then(|()| output.flush())
        .and_then(|()| output.sync_all());
    // Close before cleanup so Windows can remove the incomplete destination.
    drop(output);
    drop(source);
    if let Err(error) = copied {
        // destination was created exclusively by this call, so removing it can
        // only discard our own incomplete bytes, never a competing file.
        let _ = fs::remove_file(destination);
        return Err(normalize_already_exists(error));
    }
    Ok(())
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
    fn unsupported_hard_link_uses_exclusive_copy_fallback() {
        let scratch = Scratch::new("fallback");
        let staged = scratch.0.join("staged");
        let destination = scratch.0.join("copy.morph");
        fs::write(&staged, b"complete document").unwrap();
        let mut fallback_called = false;
        publish_staged_file_no_replace_with(
            &staged,
            &destination,
            |_, _| Err(io::Error::new(io::ErrorKind::Unsupported, "no hard links")),
            |staged, destination| {
                fallback_called = true;
                copy_exclusive_no_replace(staged, destination)
            },
        )
        .unwrap();
        assert!(fallback_called);
        assert_eq!(fs::read(&destination).unwrap(), b"complete document");
        assert_eq!(fs::read(&staged).unwrap(), b"complete document");
    }

    #[test]
    fn fallback_copy_failure_removes_only_the_partial_destination() {
        let scratch = Scratch::new("copy-failure");
        let staged = scratch.0.join("staged");
        let destination = scratch.0.join("partial.morph");
        fs::write(&staged, b"complete document").unwrap();
        let error = publish_staged_file_no_replace_with(
            &staged,
            &destination,
            |_, _| Err(io::Error::new(io::ErrorKind::Unsupported, "no hard links")),
            |staged, destination| {
                copy_exclusive_no_replace_using(staged, destination, |source, output| {
                    let mut first = [0u8; 4];
                    source.read_exact(&mut first)?;
                    output.write_all(&first)?;
                    Err(io::Error::other("injected copy failure"))
                })
            },
        )
        .unwrap_err();
        assert_eq!(error.to_string(), "injected copy failure");
        assert!(!destination.exists());
        assert_eq!(fs::read(&staged).unwrap(), b"complete document");
    }

    #[test]
    fn fallback_never_replaces_a_competing_destination() {
        let scratch = Scratch::new("competitor");
        let staged = scratch.0.join("staged");
        let destination = scratch.0.join("competing.morph");
        fs::write(&staged, b"new document").unwrap();
        fs::write(&destination, b"competing file").unwrap();
        let error = publish_staged_file_no_replace_with(
            &staged,
            &destination,
            |_, _| Err(io::Error::new(io::ErrorKind::Unsupported, "no hard links")),
            copy_exclusive_no_replace,
        )
        .unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(fs::read(&destination).unwrap(), b"competing file");
        assert_eq!(fs::read(&staged).unwrap(), b"new document");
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
