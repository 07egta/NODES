use std::{
    fs::{self, DirBuilder},
    io,
    os::unix::{
        fs::{DirBuilderExt, MetadataExt},
        net::{UnixListener, UnixStream},
    },
    path::{Path, PathBuf},
};

pub(super) struct Listener {
    socket: UnixListener,
    directory: PathBuf,
}

impl Listener {
    pub(super) fn bind(random: &str) -> io::Result<(Self, String)> {
        // Atomic creation, no reusable public socket path. The mode restricts
        // traversal to this OS user before the socket is ever created.
        // Keep the path short for sockaddr_un (including macOS).
        // Do not trust TMPDIR: another user must not be able to rename the
        // enclosing directory and replace the socket before a client connects.
        let parent = Path::new("/tmp");
        let metadata = fs::metadata(parent)?;
        if !metadata.is_dir() || metadata.uid() != 0 || metadata.mode() & 0o1000 == 0 {
            return Err(io::Error::other("IPC requires a root-owned sticky /tmp"));
        }
        let directory = parent.join(format!("nodes-ipc-{}", &random[..24]));
        DirBuilder::new().mode(0o700).create(&directory)?;
        let path = directory.join("gui.sock");
        let result = (|| {
            let socket = UnixListener::bind(&path)?;
            socket.set_nonblocking(true)?;
            let endpoint = path
                .to_str()
                .ok_or_else(|| io::Error::other("IPC path is not UTF-8"))?
                .to_owned();
            Ok((
                Self {
                    socket,
                    directory: directory.clone(),
                },
                endpoint,
            ))
        })();
        if result.is_err() {
            let _ = fs::remove_file(&path);
            let _ = fs::remove_dir(&directory);
        }
        result
    }

    pub(super) fn accept(&mut self) -> io::Result<Option<UnixStream>> {
        match self.socket.accept() {
            Ok((socket, _)) => {
                socket.set_nonblocking(true)?;
                Ok(Some(socket))
            }
            Err(error)
                if error.kind() == io::ErrorKind::WouldBlock
                    || error.kind() == io::ErrorKind::Interrupted =>
            {
                Ok(None)
            }
            Err(error) => Err(error),
        }
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        let _ = fs::remove_file(self.directory.join("gui.sock"));
        let _ = fs::remove_dir(&self.directory);
    }
}
