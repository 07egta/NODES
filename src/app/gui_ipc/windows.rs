//! Windows named pipe with a DACL restricted to the actual process user SID.
//! No TCP listener, default DACL, remotely reachable pipe or inherited handle.
use std::{
    ffi::c_void,
    io::{self, Read, Write},
    mem::size_of,
    ptr::null_mut,
};
use windows_sys::Win32::{
    Foundation::{
        CloseHandle, ERROR_INSUFFICIENT_BUFFER, ERROR_NO_DATA, ERROR_PIPE_CONNECTED,
        ERROR_PIPE_LISTENING, HANDLE, INVALID_HANDLE_VALUE, LocalFree,
    },
    Security::{
        Authorization::{
            ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW,
            SDDL_REVISION_1,
        },
        GetTokenInformation, SECURITY_ATTRIBUTES, TOKEN_QUERY, TOKEN_USER, TokenUser,
    },
    Storage::FileSystem::{FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_DUPLEX, ReadFile, WriteFile},
    System::{
        Pipes::{
            ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PIPE_NOWAIT,
            PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PeekNamedPipe,
        },
        Threading::{GetCurrentProcess, OpenProcessToken},
    },
};

struct Handle(HANDLE);

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: created by OpenProcessToken or CreateNamedPipeW, exclusively owned.
        unsafe { CloseHandle(self.0) };
    }
}

struct LocalAllocation(*mut c_void);

impl Drop for LocalAllocation {
    fn drop(&mut self) {
        // SAFETY: allocated by a Win32 API documented to require LocalFree.
        unsafe { LocalFree(self.0) };
    }
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

fn user_sid() -> io::Result<String> {
    // SAFETY: valid current-process pseudo-handle, writable out parameter.
    let mut token = null_mut();
    if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) } == 0 {
        return Err(io::Error::last_os_error());
    }
    let token = Handle(token);
    let mut length = 0;
    // SAFETY: null buffer/zero length is the documented size query.
    if unsafe { GetTokenInformation(token.0, TokenUser, null_mut(), 0, &mut length) } == 0
        && io::Error::last_os_error().raw_os_error() != Some(ERROR_INSUFFICIENT_BUFFER as i32)
    {
        return Err(io::Error::last_os_error());
    }
    if length < size_of::<TOKEN_USER>() as u32 || length > 65_536 {
        return Err(io::Error::other("invalid token user size"));
    }
    // usize storage provides pointer alignment for TOKEN_USER on Windows.
    let mut storage = vec![0_usize; (length as usize).div_ceil(size_of::<usize>())];
    // SAFETY: storage is aligned, initialized, and at least length bytes.
    if unsafe {
        GetTokenInformation(
            token.0,
            TokenUser,
            storage.as_mut_ptr().cast(),
            length,
            &mut length,
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    let mut string = null_mut();
    // SAFETY: successful GetTokenInformation initialized TOKEN_USER and its SID
    // within the live storage buffer. ConvertSidToStringSidW allocates its result.
    if unsafe {
        ConvertSidToStringSidW(
            (*storage.as_ptr().cast::<TOKEN_USER>()).User.Sid,
            &mut string,
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    let _allocation = LocalAllocation(string.cast());
    // A SID string returned by the API is NUL-terminated and at most 184 chars.
    let mut len = 0;
    // SAFETY: API guarantees a NUL-terminated UTF-16 buffer; stop at the first NUL.
    while unsafe { *string.add(len) } != 0 {
        len += 1;
    }
    // SAFETY: len counts the initialized characters before the terminator.
    String::from_utf16(unsafe { std::slice::from_raw_parts(string, len) }).map_err(io::Error::other)
}

pub(super) struct Listener {
    pipe: Handle,
}

impl Listener {
    pub(super) fn bind(random: &str) -> io::Result<(Self, String)> {
        let endpoint = format!(r"\\.\pipe\NODES-gui-{random}");
        // Explicit actual user SID (not default object owner or Administrators).
        // Deny the network logon SID as defense in depth; also reject remote clients.
        let sddl = wide(&format!("D:P(D;;GA;;;NU)(A;;GA;;;{})", user_sid()?));
        let mut descriptor = null_mut();
        // SAFETY: input is NUL-terminated; descriptor is a valid out pointer.
        if unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                sddl.as_ptr(),
                SDDL_REVISION_1,
                &mut descriptor,
                null_mut(),
            )
        } == 0
        {
            return Err(io::Error::last_os_error());
        }
        let _allocation = LocalAllocation(descriptor);
        let attributes = SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: descriptor,
            bInheritHandle: 0,
        };
        let name = wide(&endpoint);
        // SAFETY: name/attributes/descriptor are live for the call. Single
        // non-inheritable instance; FIRST_PIPE_INSTANCE prevents name squatting.
        // NOWAIT is used only for bounded polling on a dedicated worker, not UI.
        let pipe = unsafe {
            CreateNamedPipeW(
                name.as_ptr(),
                PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE,
                PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_NOWAIT | PIPE_REJECT_REMOTE_CLIENTS,
                1,
                65_536,
                65_536,
                50,
                &attributes,
            )
        };
        if pipe == INVALID_HANDLE_VALUE {
            return Err(io::Error::last_os_error());
        }
        Ok((Self { pipe: Handle(pipe) }, endpoint))
    }

    pub(super) fn accept(&mut self) -> io::Result<Option<Connection<'_>>> {
        // SAFETY: live pipe handle; synchronous nonblocking mode needs no OVERLAPPED.
        if unsafe { ConnectNamedPipe(self.pipe.0, null_mut()) } != 0 {
            // PIPE_NOWAIT: success can mean a disconnected instance has only
            // entered the listening state. Only ERROR_PIPE_CONNECTED confirms
            // a client; treating readiness as a connection can drop a new peer.
            return Ok(None);
        }
        let error = io::Error::last_os_error();
        match error.raw_os_error() {
            Some(code) if code == ERROR_PIPE_CONNECTED as i32 => Ok(Some(Connection(&self.pipe))),
            Some(code) if code == ERROR_PIPE_LISTENING as i32 => Ok(None),
            Some(code) if code == ERROR_NO_DATA as i32 => {
                // SAFETY: reset a client that disconnected before accept.
                unsafe { DisconnectNamedPipe(self.pipe.0) };
                Ok(None)
            }
            _ => Err(error),
        }
    }
}

pub(super) struct Connection<'a>(&'a Handle);

impl Read for Connection<'_> {
    fn read(&mut self, output: &mut [u8]) -> io::Result<usize> {
        if output.is_empty() {
            return Ok(0);
        }
        let mut read = 0;
        let count = output.len().min(u32::MAX as usize) as u32;
        // SAFETY: writable buffer of count bytes and live nonblocking pipe.
        if unsafe { ReadFile(self.0.0, output.as_mut_ptr(), count, &mut read, null_mut()) } == 0 {
            let error = io::Error::last_os_error();
            if error.raw_os_error() == Some(ERROR_NO_DATA as i32) {
                // NOWAIT reports NO_DATA for an empty live pipe as well as a
                // closing pipe. Verify the connection before treating it as idle.
                // SAFETY: zero-sized probe with optional output pointers omitted.
                if unsafe {
                    PeekNamedPipe(self.0.0, null_mut(), 0, null_mut(), null_mut(), null_mut())
                } != 0
                {
                    return Err(io::ErrorKind::WouldBlock.into());
                }
                return Err(io::Error::last_os_error());
            }
            return Err(error);
        }
        Ok(read as usize)
    }
}

impl Write for Connection<'_> {
    fn write(&mut self, input: &[u8]) -> io::Result<usize> {
        if input.is_empty() {
            return Ok(0);
        }
        let mut written = 0;
        let count = input.len().min(65_536) as u32;
        // SAFETY: initialized input of count bytes and live nonblocking pipe.
        if unsafe { WriteFile(self.0.0, input.as_ptr(), count, &mut written, null_mut()) } == 0 {
            return Err(io::Error::last_os_error());
        }
        if written == 0 {
            return Err(io::ErrorKind::WouldBlock.into());
        }
        Ok(written as usize)
    }

    fn flush(&mut self) -> io::Result<()> {
        // A real FlushFileBuffers may block indefinitely; the protocol ACK
        // confirms the client consumed the response instead.
        Ok(())
    }
}

impl Drop for Connection<'_> {
    fn drop(&mut self) {
        // SAFETY: borrowed pipe is live and this is its only connection.
        unsafe { DisconnectNamedPipe(self.0.0) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn idle_listener_is_not_a_connection_and_reaccepts_clients() {
        let (mut listener, endpoint) =
            Listener::bind(&super::super::random_hex().unwrap()).unwrap();
        for byte in [1_u8, 2, 3] {
            // Exercise initial listening and the transition after disconnect.
            assert!(listener.accept().unwrap().is_none());
            assert!(listener.accept().unwrap().is_none());
            let mut client = std::fs::OpenOptions::new()
                .read(true)
                .write(true)
                .open(&endpoint)
                .unwrap();
            let mut server = listener.accept().unwrap().expect("connected peer");
            client.write_all(&[byte]).unwrap();
            let mut received = [0_u8; 1];
            server.read_exact(&mut received).unwrap();
            assert_eq!(received, [byte]);
            drop(server);
            drop(client);
        }
    }
}
