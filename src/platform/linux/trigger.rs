use std::env;
use std::fs::{self, File, OpenOptions};
use std::io::BufReader;
use std::os::fd::AsRawFd;
use std::os::raw::c_int;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;

use anyhow::{bail, Context, Result};

use crate::ipc::{read_command, read_response, write_command, write_response, Command, Response};

const LOCK_EX: c_int = 2;
const LOCK_NB: c_int = 4;

extern "C" {
    fn flock(fd: c_int, operation: c_int) -> c_int;
    fn geteuid() -> u32;
}

pub fn ipc_listen(handler: impl Fn(Command) -> Response) -> Result<()> {
    let socket = socket_path();
    let lock = socket.with_extension("sock.lock");
    let lock_file = lock_socket(&lock)?;

    if socket.exists() {
        fs::remove_file(&socket)
            .with_context(|| format!("remove stale socket {}", socket.display()))?;
    }
    let listener =
        UnixListener::bind(&socket).with_context(|| format!("bind {}", socket.display()))?;
    let _guard = SocketGuard {
        socket,
        lock,
        _lock_file: lock_file,
    };

    for stream in listener.incoming() {
        let mut stream = stream.context("accept IPC connection")?;
        let command = match read_command(&mut BufReader::new(&mut stream)) {
            Ok(command) => command,
            Err(err) => {
                write_response(&mut stream, &Response::Err(err.to_string()))?;
                continue;
            }
        };
        let should_quit = matches!(command, Command::Quit);
        let response = handler(command);
        write_response(&mut stream, &response)?;
        if should_quit {
            break;
        }
    }

    Ok(())
}

pub fn ipc_send(cmd: Command) -> Result<Response> {
    let socket = socket_path();
    let mut stream =
        UnixStream::connect(&socket).with_context(|| format!("connect {}", socket.display()))?;
    write_command(&mut stream, &cmd).context("write IPC command")?;
    read_response(&mut BufReader::new(stream)).context("read IPC response")
}

fn socket_path() -> PathBuf {
    if let Some(runtime) = env::var_os("XDG_RUNTIME_DIR").filter(|value| !value.is_empty()) {
        return PathBuf::from(runtime).join("larj-trigger.sock");
    }

    PathBuf::from(format!("/tmp/larj-trigger-{}.sock", effective_uid()))
}

fn lock_socket(path: &PathBuf) -> Result<File> {
    let file = OpenOptions::new()
        .create(true)
        .read(true)
        .write(true)
        .open(path)
        .with_context(|| format!("open lock {}", path.display()))?;
    let rc = unsafe { flock(file.as_raw_fd(), LOCK_EX | LOCK_NB) };
    if rc != 0 {
        bail!("already running");
    }
    Ok(file)
}

fn effective_uid() -> u32 {
    unsafe { geteuid() }
}

struct SocketGuard {
    socket: PathBuf,
    lock: PathBuf,
    _lock_file: File,
}

impl Drop for SocketGuard {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.socket);
        let _ = fs::remove_file(&self.lock);
    }
}
