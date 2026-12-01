//! One Slate per user. The first launch listens on an IPC endpoint; later
//! launches send it their file arguments and exit, so `slate notes.txt` opens
//! a tab in the window that's already running.

use std::io;
use std::path::{Path, PathBuf};

use futures::channel::mpsc;

/// What a later launch sends: its files, and the Wayland activation token it
/// was started with, so the running window is allowed to come forward.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Request {
    pub paths: Vec<PathBuf>,
    pub token: Option<String>,
}

/// What a launch should do after trying to claim the socket.
pub enum Claim {
    /// This is the only Slate. Requests from later launches arrive on the receiver.
    Primary(mpsc::UnboundedReceiver<Request>),
    /// Another Slate took the paths. This process should exit.
    Forwarded,
}

/// The endpoint name for the per-user Slate instance.
pub fn socket_path() -> PathBuf {
    #[cfg(unix)]
    {
        match std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from) {
            Some(dir) if dir.is_absolute() => dir.join("slate.sock"),
            _ => {
                let user = std::env::var("USER")
                    .or_else(|_| std::env::var("USERNAME"))
                    .unwrap_or_else(|_| "user".into());
                std::env::temp_dir().join(format!("slate-{user}.sock"))
            }
        }
    }
    #[cfg(windows)]
    {
        let user = std::env::var("USERNAME").unwrap_or_else(|_| "user".into());
        PathBuf::from(format!(r"\.pipeslate-{user}"))
    }
    #[cfg(not(any(unix, windows)))]
    {
        std::env::temp_dir().join("slate.sock")
    }
}

/// Hands `request` to a running Slate, or becomes the one that listens.
pub fn claim(socket: &Path, request: &Request) -> io::Result<Claim> {
    imp::claim(socket, request)
}

fn encode(request: &Request) -> Vec<u8> {
    let mut message = request.token.clone().unwrap_or_default().into_bytes();
    message.push(0);
    for path in &request.paths {
        message.extend_from_slice(path_bytes(path));
        message.push(0);
    }
    message
}

fn decode(message: &[u8]) -> Request {
    let mut parts = message.split(|&byte| byte == 0);
    let token = parts
        .next()
        .filter(|token| !token.is_empty())
        .map(|token| String::from_utf8_lossy(token).into_owned());
    let paths = parts
        .filter(|part| !part.is_empty())
        .map(path_from_bytes)
        .collect();
    Request { paths, token }
}

#[cfg(unix)]
fn path_bytes(path: &Path) -> &[u8] {
    use std::os::unix::ffi::OsStrExt as _;
    path.as_os_str().as_bytes()
}

#[cfg(unix)]
fn path_from_bytes(bytes: &[u8]) -> PathBuf {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt as _;
    PathBuf::from(OsStr::from_bytes(bytes))
}

#[cfg(windows)]
fn path_bytes(path: &Path) -> Vec<u8> {
    path.to_string_lossy().into_owned().into_bytes()
}

#[cfg(windows)]
fn path_from_bytes(bytes: &[u8]) -> PathBuf {
    PathBuf::from(String::from_utf8_lossy(bytes).into_owned())
}

#[cfg(not(any(unix, windows)))]
fn path_bytes(path: &Path) -> Vec<u8> {
    path.to_string_lossy().into_owned().into_bytes()
}

#[cfg(not(any(unix, windows)))]
fn path_from_bytes(bytes: &[u8]) -> PathBuf {
    PathBuf::from(String::from_utf8_lossy(bytes).into_owned())
}

#[cfg(unix)]
mod imp {
    use super::{decode, encode, Claim, Request};
    use futures::channel::mpsc;
    use std::io::{self, Read as _, Write as _};
    use std::os::unix::net::{UnixListener, UnixStream};
    use std::path::Path;

    pub fn claim(socket: &Path, request: &Request) -> io::Result<Claim> {
        let listener = match UnixListener::bind(socket) {
            Ok(listener) => listener,
            Err(err) if err.kind() == io::ErrorKind::AddrInUse => match send(socket, request) {
                Ok(()) => return Ok(Claim::Forwarded),
                // Left over from a Slate that crashed or was killed.
                Err(_) => {
                    std::fs::remove_file(socket)?;
                    UnixListener::bind(socket)?
                }
            },
            Err(err) => return Err(err),
        };

        let (tx, rx) = mpsc::unbounded();
        std::thread::Builder::new()
            .name("slate-single-instance".into())
            .spawn(move || {
                for stream in listener.incoming().flatten() {
                    if let Ok(request) = receive(stream)
                        && tx.unbounded_send(request).is_err()
                    {
                        break;
                    }
                }
            })?;
        Ok(Claim::Primary(rx))
    }

    /// Fields travel as raw bytes separated by NUL, the one byte a Linux path
    /// can't hold: the token first (empty when there isn't one), then each path.
    fn send(socket: &Path, request: &Request) -> io::Result<()> {
        let mut stream = UnixStream::connect(socket)?;
        let message = encode(request);
        stream.write_all(&message)?;
        stream.shutdown(std::net::Shutdown::Write)
    }

    fn receive(mut stream: UnixStream) -> io::Result<Request> {
        let mut message = Vec::new();
        stream.read_to_end(&mut message)?;
        Ok(decode(&message))
    }
}

#[cfg(windows)]
mod imp {
    use super::{decode, encode, Claim, Request};
    use futures::channel::mpsc;
    use std::ffi::OsStr;
    use std::io;
    use std::os::windows::ffi::OsStrExt as _;
    use std::path::Path;
    use std::ptr;
    use windows_sys::Win32::Foundation::{CloseHandle, ERROR_PIPE_CONNECTED, GetLastError, HANDLE, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::Storage::FileSystem::{CreateFileW, FILE_GENERIC_READ, FILE_GENERIC_WRITE, OPEN_EXISTING, ReadFile, WriteFile, FILE_FLAGS_AND_ATTRIBUTES};
    use windows_sys::Win32::System::Pipes::{ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PIPE_ACCESS_DUPLEX, PIPE_READMODE_BYTE, PIPE_TYPE_BYTE, PIPE_UNLIMITED_INSTANCES, PIPE_WAIT};

    pub fn claim(socket: &Path, request: &Request) -> io::Result<Claim> {
        match create_pipe(socket) {
            Ok(handle) => {
                let (tx, rx) = mpsc::unbounded();
                std::thread::Builder::new()
                    .name("slate-single-instance".into())
                    .spawn(move || {
                        let mut handle = handle;
                        loop {
                            let connected = unsafe { ConnectNamedPipe(handle, ptr::null_mut()) };
                            let ok = connected != 0 || unsafe { GetLastError() } == ERROR_PIPE_CONNECTED;
                            if ok {
                                if let Ok(message) = read_message(handle) {
                                    let request = decode(&message);
                                    if tx.unbounded_send(request).is_err() {
                                        unsafe { DisconnectNamedPipe(handle) };
                                        unsafe { CloseHandle(handle) };
                                        break;
                                    }
                                }
                                unsafe { DisconnectNamedPipe(handle) };
                            } else {
                                unsafe { CloseHandle(handle) };
                                match create_pipe(socket) {
                                    Ok(next) => handle = next,
                                    Err(_) => break,
                                }
                            }
                        }
                    })?;
                Ok(Claim::Primary(rx))
            }
            Err(_) => {
                send(socket, request)?;
                Ok(Claim::Forwarded)
            }
        }
    }

    fn wide(path: &Path) -> Vec<u16> {
        OsStr::new(path).encode_wide().chain(Some(0)).collect()
    }

    fn create_pipe(socket: &Path) -> io::Result<HANDLE> {
        let name = wide(socket);
        let open_mode = FILE_FLAGS_AND_ATTRIBUTES(PIPE_ACCESS_DUPLEX);
        let pipe_mode = PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT;
        let handle = unsafe {
            CreateNamedPipeW(
                name.as_ptr(),
                open_mode,
                pipe_mode,
                PIPE_UNLIMITED_INSTANCES,
                64 * 1024,
                64 * 1024,
                0,
                ptr::null_mut(),
            )
        };
        if handle == INVALID_HANDLE_VALUE {
            Err(io::Error::last_os_error())
        } else {
            Ok(handle)
        }
    }

    fn send(socket: &Path, request: &Request) -> io::Result<()> {
        let name = wide(socket);
        let handle = unsafe {
            CreateFileW(
                name.as_ptr(),
                (FILE_GENERIC_READ | FILE_GENERIC_WRITE).0,
                0,
                ptr::null_mut(),
                OPEN_EXISTING,
                FILE_FLAGS_AND_ATTRIBUTES(0),
                ptr::null_mut(),
            )
        };
        if handle == INVALID_HANDLE_VALUE {
            return Err(io::Error::last_os_error());
        }
        let message = encode(request);
        let mut written = 0u32;
        let ok = unsafe { WriteFile(handle, message.as_ptr(), message.len() as u32, &mut written, ptr::null_mut()) };
        unsafe { CloseHandle(handle) };
        if ok == 0 { Err(io::Error::last_os_error()) } else { Ok(()) }
    }

    fn read_message(handle: HANDLE) -> io::Result<Vec<u8>> {
        let mut buf = vec![0u8; 64 * 1024];
        let mut read = 0u32;
        let ok = unsafe { ReadFile(handle, buf.as_mut_ptr().cast(), buf.len() as u32, &mut read, ptr::null_mut()) };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        buf.truncate(read as usize);
        Ok(buf)
    }
}

#[cfg(not(any(unix, windows)))]
mod imp {
    use super::{Claim, Request};
    use std::io;
    use std::path::Path;

    pub fn claim(_socket: &Path, _request: &Request) -> io::Result<Claim> {
        let (_tx, rx) = futures::channel::mpsc::unbounded();
        Ok(Claim::Primary(rx))
    }
}

#[cfg(all(test, unix))]
mod tests {
    use futures::StreamExt as _;

    use super::*;

    fn socket(name: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!("slate-si-{}-{name}.sock", std::process::id()));
        let _ = std::fs::remove_file(&path);
        path
    }

    #[test]
    fn a_second_launch_forwards_its_paths() {
        let socket = socket("forward");
        let Claim::Primary(mut rx) = claim(&socket, &Request::default()).unwrap() else {
            panic!("the first launch should listen");
        };
        let with_files = Request {
            paths: vec![PathBuf::from("/tmp/a b.txt"), PathBuf::from("/tmp/ü.md")],
            token: Some("token-123".into()),
        };
        assert!(matches!(claim(&socket, &with_files).unwrap(), Claim::Forwarded));
        assert!(matches!(claim(&socket, &Request::default()).unwrap(), Claim::Forwarded));

        let received = futures::executor::block_on(async { (rx.next().await, rx.next().await) });
        assert_eq!(received, (Some(with_files), Some(Request::default())));
    }

    #[test]
    fn a_stale_socket_is_replaced() {
        let socket = socket("stale");
        drop(std::os::unix::net::UnixListener::bind(&socket).unwrap());
        assert!(socket.exists(), "the dead listener leaves its file behind");
        assert!(matches!(claim(&socket, &Request::default()).unwrap(), Claim::Primary(_)));
    }
}
