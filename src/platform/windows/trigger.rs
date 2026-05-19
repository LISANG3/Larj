use anyhow::{anyhow, Result};

use crate::config::HotkeySettings;
use crate::ipc::{Command, Response};

pub fn ipc_listen(_handler: impl Fn(Command) -> Response) -> Result<()> {
    Err(anyhow!("Windows trigger: not implemented yet"))
}

pub fn ipc_send(_cmd: Command) -> Result<Response> {
    Err(anyhow!("Windows trigger: not implemented yet"))
}

pub fn spawn_hotkey_listener(
    _settings: HotkeySettings,
    _on_toggle: impl Fn() + Send + Sync + 'static,
) -> Result<()> {
    Err(anyhow!("Windows trigger: not implemented yet"))
}
