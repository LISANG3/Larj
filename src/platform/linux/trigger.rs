use std::env;
use std::fs::{self, File, OpenOptions};
use std::io::BufReader;
use std::os::fd::AsRawFd;
use std::os::raw::c_int;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::sync::Arc;
use std::thread;

use anyhow::{bail, Context, Result};
use x11rb::connection::Connection;
use x11rb::protocol::xproto::{ButtonIndex, ConnectionExt, EventMask, GrabMode, ModMask};
use x11rb::protocol::Event;

use crate::config::HotkeySettings;
use crate::ipc::{read_command, read_response, write_command, write_response, Command, Response};
use crate::platform::key_spec::{parse_key_spec, KeyCode, KeyModifier, KeySpec};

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

pub fn spawn_hotkey_listener(
    settings: HotkeySettings,
    on_toggle: impl Fn() + Send + Sync + 'static,
) -> Result<()> {
    if !settings.enabled || wayland_session() || !x11_session() {
        return Ok(());
    }

    let specs = configured_hotkeys(&settings)?;
    if specs.is_empty() {
        return Ok(());
    }

    let on_toggle = Arc::new(on_toggle);
    thread::spawn(move || {
        if let Err(err) = run_x11_hotkey_loop(specs, on_toggle) {
            tracing::warn!("X11 hotkey listener unavailable: {err}");
        }
    });
    Ok(())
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
        .truncate(false)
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

fn wayland_session() -> bool {
    env::var_os("WAYLAND_DISPLAY").is_some_and(|value| !value.is_empty())
}

fn x11_session() -> bool {
    env::var_os("DISPLAY").is_some_and(|value| !value.is_empty())
}

fn configured_hotkeys(settings: &HotkeySettings) -> Result<Vec<KeySpec>> {
    let mut values = Vec::with_capacity(settings.fallback_keys.len() + 1);
    values.push(settings.trigger_key.as_str());
    values.extend(settings.fallback_keys.iter().map(String::as_str));

    values
        .into_iter()
        .filter(|value| !value.trim().is_empty())
        .map(parse_key_spec)
        .collect()
}

fn run_x11_hotkey_loop(specs: Vec<KeySpec>, on_toggle: Arc<dyn Fn() + Send + Sync>) -> Result<()> {
    let (connection, screen_num) = x11rb::connect(None).context("connect to X11")?;
    let screen = connection
        .setup()
        .roots
        .get(screen_num)
        .context("read X11 screen")?;
    let root = screen.root;
    let mut grabbed = false;

    for spec in &specs {
        let modifiers = modifier_mask(&spec.modifiers);
        match &spec.key {
            KeyCode::MouseButton(button) => {
                connection
                    .grab_button(
                        false,
                        root,
                        EventMask::BUTTON_PRESS,
                        GrabMode::ASYNC,
                        GrabMode::ASYNC,
                        x11rb::NONE,
                        x11rb::NONE,
                        ButtonIndex::from(x11_button(*button)),
                        modifiers,
                    )?
                    .check()?;
                grabbed = true;
            }
            key => {
                let Some(keycode) = keycode_for_key(&connection, key)? else {
                    continue;
                };
                connection
                    .grab_key(
                        false,
                        root,
                        modifiers,
                        keycode,
                        GrabMode::ASYNC,
                        GrabMode::ASYNC,
                    )?
                    .check()?;
                grabbed = true;
            }
        }
    }

    if !grabbed {
        return Ok(());
    }
    connection.flush()?;

    loop {
        match connection.wait_for_event()? {
            Event::KeyPress(_) | Event::ButtonPress(_) => on_toggle(),
            _ => {}
        }
    }
}

fn modifier_mask(modifiers: &[KeyModifier]) -> ModMask {
    modifiers
        .iter()
        .fold(ModMask::from(0u16), |mask, modifier| {
            mask | match modifier {
                KeyModifier::Ctrl => ModMask::CONTROL,
                KeyModifier::Alt => ModMask::M1,
                KeyModifier::Shift => ModMask::SHIFT,
                KeyModifier::Super => ModMask::M4,
            }
        })
}

fn x11_button(button: u8) -> u8 {
    match button {
        1 => 8,
        2 => 9,
        button => button,
    }
}

fn keycode_for_key(connection: &impl Connection, key: &KeyCode) -> Result<Option<u8>> {
    let Some(keysym) = keysym_for_key(key) else {
        return Ok(None);
    };
    let setup = connection.setup();
    let min = setup.min_keycode;
    let count = setup.max_keycode - min + 1;
    let mapping = connection
        .get_keyboard_mapping(min, count)?
        .reply()
        .context("read X11 keyboard mapping")?;
    let keysyms_per_keycode = mapping.keysyms_per_keycode as usize;

    Ok(mapping
        .keysyms
        .chunks(keysyms_per_keycode)
        .position(|keysyms| keysyms.contains(&keysym))
        .map(|index| min + index as u8))
}

fn keysym_for_key(key: &KeyCode) -> Option<u32> {
    match key {
        KeyCode::Space => Some(0x20),
        KeyCode::Function(number) => Some(0xFFBD + u32::from(*number)),
        KeyCode::Character(ch) if ch.is_ascii() => Some(ch.to_ascii_lowercase() as u32),
        KeyCode::Named(name) => match name.as_str() {
            "enter" | "return" => Some(0xFF0D),
            "tab" => Some(0xFF09),
            "escape" | "esc" => Some(0xFF1B),
            "backspace" => Some(0xFF08),
            _ => None,
        },
        KeyCode::MouseButton(_) | KeyCode::Character(_) => None,
    }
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
