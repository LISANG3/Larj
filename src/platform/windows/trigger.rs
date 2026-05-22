#![cfg_attr(not(windows), allow(dead_code))]

use anyhow::{bail, Result};

use crate::config::HotkeySettings;
use crate::ipc::{Command, Response};
use crate::platform::key_spec::{parse_key_spec, KeyCode, KeyModifier};

#[cfg(windows)]
use std::{
    fs::File,
    io::BufReader,
    os::windows::io::{FromRawHandle, RawHandle},
    sync::{Arc, OnceLock},
    thread,
    time::{Duration, Instant},
};

#[cfg(windows)]
use anyhow::{anyhow, Context};
#[cfg(windows)]
use windows::{
    core::PCWSTR,
    Win32::{
        Foundation::{GetLastError, HANDLE, HINSTANCE, HWND, LPARAM, LRESULT, WPARAM},
        Storage::FileSystem::{
            CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_GENERIC_READ, FILE_GENERIC_WRITE,
            FILE_SHARE_MODE, OPEN_EXISTING,
        },
        System::Pipes::{
            ConnectNamedPipe, CreateNamedPipeW, WaitNamedPipeW, PIPE_ACCESS_DUPLEX,
            PIPE_READMODE_BYTE, PIPE_TYPE_BYTE, PIPE_WAIT,
        },
        UI::WindowsAndMessaging::{
            CallNextHookEx, GetAsyncKeyState, GetMessageW, SetWindowsHookExW, UnhookWindowsHookEx,
            HHOOK, KBDLLHOOKSTRUCT, MSG, MSLLHOOKSTRUCT, WH_KEYBOARD_LL, WH_MOUSE_LL, WM_KEYDOWN,
            WM_SYSKEYDOWN, WM_XBUTTONDOWN,
        },
    },
};

#[cfg(windows)]
use windows::Win32::Foundation::ERROR_PIPE_CONNECTED;

const PIPE_NAME: &str = r"\\.\pipe\larj-trigger";
const VK_SPACE: u32 = 0x20;
const VK_TAB: u32 = 0x09;
const VK_ENTER: u32 = 0x0D;
const VK_ESCAPE: u32 = 0x1B;
const VK_F1: u32 = 0x70;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct WindowsModifiers {
    ctrl: bool,
    alt: bool,
    shift: bool,
    win: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WindowsTrigger {
    VirtualKey(u32),
    XButton(u8),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct WindowsHotkey {
    modifiers: WindowsModifiers,
    trigger: WindowsTrigger,
}

impl WindowsHotkey {
    fn matches_keyboard(self, vk_code: u32, active_modifiers: WindowsModifiers) -> bool {
        self.modifiers.matches(active_modifiers)
            && self.trigger == WindowsTrigger::VirtualKey(vk_code)
    }

    fn matches_mouse(self, xbutton: u8, active_modifiers: WindowsModifiers) -> bool {
        self.modifiers.matches(active_modifiers) && self.trigger == WindowsTrigger::XButton(xbutton)
    }
}

impl WindowsModifiers {
    fn matches(self, active: WindowsModifiers) -> bool {
        (!self.ctrl || active.ctrl)
            && (!self.alt || active.alt)
            && (!self.shift || active.shift)
            && (!self.win || active.win)
    }
}

pub fn ipc_listen(handler: impl Fn(Command) -> Response) -> Result<()> {
    ipc_listen_impl(handler)
}

#[cfg(windows)]
fn ipc_listen_impl(handler: impl Fn(Command) -> Response) -> Result<()> {
    loop {
        let mut stream = create_server_pipe()?;
        let command = {
            let mut reader = BufReader::new(&mut stream);
            crate::ipc::read_command(&mut reader)
        };
        let command = match command {
            Ok(command) => command,
            Err(err) => {
                crate::ipc::write_response(&mut stream, &Response::Err(err.to_string()))?;
                continue;
            }
        };
        let should_quit = matches!(command, Command::Quit);
        let response = handler(command);
        crate::ipc::write_response(&mut stream, &response)?;
        if should_quit {
            break;
        }
    }
    Ok(())
}

#[cfg(not(windows))]
fn ipc_listen_impl(_handler: impl Fn(Command) -> Response) -> Result<()> {
    bail!("Windows trigger IPC is only available on Windows")
}

pub fn ipc_send(cmd: Command) -> Result<Response> {
    ipc_send_impl(cmd)
}

#[cfg(windows)]
fn ipc_send_impl(cmd: Command) -> Result<Response> {
    let mut stream = open_client_pipe(Duration::from_secs(2))?;
    crate::ipc::write_command(&mut stream, &cmd).context("write IPC command")?;
    crate::ipc::read_response(&mut BufReader::new(stream)).context("read IPC response")
}

#[cfg(not(windows))]
fn ipc_send_impl(_cmd: Command) -> Result<Response> {
    bail!("Windows trigger IPC is only available on Windows")
}

pub fn spawn_hotkey_listener(
    settings: HotkeySettings,
    on_toggle: impl Fn() + Send + Sync + 'static,
) -> Result<()> {
    spawn_hotkey_listener_impl(settings, on_toggle)
}

#[cfg(windows)]
fn spawn_hotkey_listener_impl(
    settings: HotkeySettings,
    on_toggle: impl Fn() + Send + Sync + 'static,
) -> Result<()> {
    if !settings.enabled {
        return Ok(());
    }
    let hotkeys = configured_hotkeys(&settings)?;
    if hotkeys.is_empty() {
        return Ok(());
    }

    thread::spawn(move || {
        if let Err(err) = run_hotkey_loop(hotkeys, Arc::new(on_toggle)) {
            tracing::warn!("Windows hotkey listener unavailable: {err}");
        }
    });
    Ok(())
}

#[cfg(not(windows))]
fn spawn_hotkey_listener_impl(
    _settings: HotkeySettings,
    _on_toggle: impl Fn() + Send + Sync + 'static,
) -> Result<()> {
    bail!("Windows trigger hotkeys are only available on Windows")
}

fn configured_hotkeys(settings: &HotkeySettings) -> Result<Vec<WindowsHotkey>> {
    let mut values = Vec::with_capacity(settings.fallback_keys.len() + 1);
    values.push(settings.trigger_key.as_str());
    values.extend(settings.fallback_keys.iter().map(String::as_str));

    values
        .into_iter()
        .filter(|value| !value.trim().is_empty())
        .map(windows_hotkey)
        .collect()
}

fn windows_hotkey(value: &str) -> Result<WindowsHotkey> {
    let spec = parse_key_spec(value)?;
    let mut modifiers = WindowsModifiers::default();
    for modifier in spec.modifiers {
        match modifier {
            KeyModifier::Ctrl => modifiers.ctrl = true,
            KeyModifier::Alt => modifiers.alt = true,
            KeyModifier::Shift => modifiers.shift = true,
            KeyModifier::Super => modifiers.win = true,
        }
    }

    let trigger = match spec.key {
        KeyCode::Space => WindowsTrigger::VirtualKey(VK_SPACE),
        KeyCode::Function(number) => WindowsTrigger::VirtualKey(VK_F1 + u32::from(number) - 1),
        KeyCode::MouseButton(number @ 1..=2) => WindowsTrigger::XButton(number),
        KeyCode::MouseButton(number) => bail!("unsupported Windows mouse button xbutton{number}"),
        KeyCode::Character(ch) if ch.is_ascii_alphabetic() => {
            WindowsTrigger::VirtualKey(ch.to_ascii_uppercase() as u32)
        }
        KeyCode::Character(ch) if ch.is_ascii_digit() => WindowsTrigger::VirtualKey(ch as u32),
        KeyCode::Character(ch) => bail!("unsupported Windows character hotkey {ch}"),
        KeyCode::Named(name) => WindowsTrigger::VirtualKey(named_virtual_key(&name)?),
    };

    Ok(WindowsHotkey { modifiers, trigger })
}

fn named_virtual_key(name: &str) -> Result<u32> {
    match name {
        "tab" => Ok(VK_TAB),
        "enter" | "return" => Ok(VK_ENTER),
        "esc" | "escape" => Ok(VK_ESCAPE),
        _ => bail!("unsupported Windows named hotkey {name}"),
    }
}

#[cfg(windows)]
fn create_server_pipe() -> Result<File> {
    let name = wide_pipe_name();
    let handle = unsafe {
        CreateNamedPipeW(
            PCWSTR(name.as_ptr()),
            PIPE_ACCESS_DUPLEX,
            PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT,
            1,
            4096,
            4096,
            0,
            None,
        )
    }
    .map_err(|err| anyhow!("already running or cannot create named pipe: {err}"))?;

    let connected = unsafe { ConnectNamedPipe(handle, None).as_bool() };
    if !connected && unsafe { GetLastError() } != ERROR_PIPE_CONNECTED {
        return Err(anyhow!("connect named pipe failed"));
    }

    Ok(unsafe { File::from_raw_handle(handle.0 as RawHandle) })
}

#[cfg(windows)]
fn open_client_pipe(timeout: Duration) -> Result<File> {
    let name = wide_pipe_name();
    let started = Instant::now();
    let mut last_error = None;
    while started.elapsed() < timeout {
        match unsafe {
            CreateFileW(
                PCWSTR(name.as_ptr()),
                FILE_GENERIC_READ | FILE_GENERIC_WRITE,
                FILE_SHARE_MODE(0),
                None,
                OPEN_EXISTING,
                FILE_ATTRIBUTE_NORMAL,
                HANDLE(0),
            )
        } {
            Ok(handle) => return Ok(unsafe { File::from_raw_handle(handle.0 as RawHandle) }),
            Err(err) => {
                last_error = Some(err);
                let _ = unsafe { WaitNamedPipeW(PCWSTR(name.as_ptr()), 50) };
                thread::sleep(Duration::from_millis(30));
            }
        }
    }

    Err(last_error
        .map(|err| anyhow!("connect {PIPE_NAME}: {err}"))
        .unwrap_or_else(|| anyhow!("connect {PIPE_NAME}: timeout")))
}

#[cfg(windows)]
fn wide_pipe_name() -> Vec<u16> {
    PIPE_NAME.encode_utf16().chain(std::iter::once(0)).collect()
}

#[cfg(windows)]
struct HookState {
    hotkeys: Vec<WindowsHotkey>,
    on_toggle: Arc<dyn Fn() + Send + Sync>,
}

#[cfg(windows)]
static HOOK_STATE: OnceLock<HookState> = OnceLock::new();

#[cfg(windows)]
fn run_hotkey_loop(
    hotkeys: Vec<WindowsHotkey>,
    on_toggle: Arc<dyn Fn() + Send + Sync>,
) -> Result<()> {
    HOOK_STATE
        .set(HookState { hotkeys, on_toggle })
        .map_err(|_| anyhow!("Windows hotkey listener already installed"))?;

    let keyboard_hook =
        unsafe { SetWindowsHookExW(WH_KEYBOARD_LL, Some(keyboard_proc), HINSTANCE(0), 0) }
            .context("install Windows keyboard hook")?;
    let mouse_hook = unsafe { SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_proc), HINSTANCE(0), 0) }
        .context("install Windows mouse hook")?;

    let mut msg = MSG::default();
    while unsafe { GetMessageW(&mut msg, HWND(0), 0, 0).as_bool() } {}

    let _ = unsafe { UnhookWindowsHookEx(keyboard_hook) };
    let _ = unsafe { UnhookWindowsHookEx(mouse_hook) };
    Ok(())
}

#[cfg(windows)]
unsafe extern "system" fn keyboard_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code >= 0 && matches!(wparam.0 as u32, WM_KEYDOWN | WM_SYSKEYDOWN) {
        let event = *(lparam.0 as *const KBDLLHOOKSTRUCT);
        if let Some(state) = HOOK_STATE.get() {
            let modifiers = current_modifiers();
            if state
                .hotkeys
                .iter()
                .any(|hotkey| hotkey.matches_keyboard(event.vkCode, modifiers))
            {
                (state.on_toggle)();
            }
        }
    }
    CallNextHookEx(HHOOK(0), code, wparam, lparam)
}

#[cfg(windows)]
unsafe extern "system" fn mouse_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code >= 0 && wparam.0 as u32 == WM_XBUTTONDOWN {
        let event = *(lparam.0 as *const MSLLHOOKSTRUCT);
        let xbutton = ((event.mouseData >> 16) & 0xffff) as u8;
        if let Some(state) = HOOK_STATE.get() {
            let modifiers = current_modifiers();
            if state
                .hotkeys
                .iter()
                .any(|hotkey| hotkey.matches_mouse(xbutton, modifiers))
            {
                (state.on_toggle)();
            }
        }
    }
    CallNextHookEx(HHOOK(0), code, wparam, lparam)
}

#[cfg(windows)]
fn current_modifiers() -> WindowsModifiers {
    WindowsModifiers {
        ctrl: key_down(0x11),
        alt: key_down(0x12),
        shift: key_down(0x10),
        win: key_down(0x5B) || key_down(0x5C),
    }
}

#[cfg(windows)]
fn key_down(vk: i32) -> bool {
    unsafe { GetAsyncKeyState(vk) & i16::MIN != 0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_hotkeys_include_default_mouse_and_keyboard_bindings() {
        let hotkeys = configured_hotkeys(&HotkeySettings::default()).unwrap();

        assert!(hotkeys
            .iter()
            .any(|hotkey| { hotkey.matches_mouse(2, WindowsModifiers::default()) }));
        assert!(hotkeys.iter().any(|hotkey| {
            hotkey.matches_keyboard(
                VK_SPACE,
                WindowsModifiers {
                    ctrl: true,
                    ..Default::default()
                },
            )
        }));
    }

    #[test]
    fn windows_keyboard_hotkey_requires_configured_modifier() {
        let hotkey = windows_hotkey("ctrl+space").unwrap();

        assert!(!hotkey.matches_keyboard(VK_SPACE, WindowsModifiers::default()));
        assert!(hotkey.matches_keyboard(
            VK_SPACE,
            WindowsModifiers {
                ctrl: true,
                ..Default::default()
            },
        ));
    }

    #[test]
    fn windows_hotkey_rejects_unsupported_xbutton() {
        assert!(windows_hotkey("xbutton3").is_err());
    }
}
