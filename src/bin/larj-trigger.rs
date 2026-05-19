use std::env;
use std::path::PathBuf;
use std::process::{Child, Command as ProcessCommand};
use std::sync::{Arc, Mutex};

use anyhow::{bail, Context, Result};
use larj_rust::ipc::{Command, Response};

fn main() -> Result<()> {
    let args = env::args().skip(1).collect::<Vec<_>>();
    match args.as_slice() {
        [] => run_daemon(),
        [command] => run_client(parse_client_command(command)?),
        _ => bail!("usage: larj-trigger [toggle|show|hide|status|quit]"),
    }
}

fn parse_client_command(value: &str) -> Result<Command> {
    match value {
        "toggle" => Ok(Command::Toggle),
        "show" => Ok(Command::Show),
        "hide" => Ok(Command::Hide),
        "status" => Ok(Command::Status),
        "quit" => Ok(Command::Quit),
        _ => bail!("usage: larj-trigger [toggle|show|hide|status|quit]"),
    }
}

fn run_client(command: Command) -> Result<()> {
    let response = larj_rust::platform::trigger::ipc_send(command)?;
    match response {
        Response::Ok => {
            println!("ok");
            Ok(())
        }
        Response::Err(msg) => bail!("{msg}"),
        Response::Status { panel_visible, pid } => {
            let panel = if panel_visible { "visible" } else { "hidden" };
            let pid = pid
                .map(|pid| pid.to_string())
                .unwrap_or_else(|| "none".to_string());
            println!("panel={panel} pid={pid}");
            Ok(())
        }
    }
}

fn run_daemon() -> Result<()> {
    let settings = larj_rust::config::load_settings(&larj_rust::config::default_settings_path())
        .unwrap_or_default();
    let state = Arc::new(Mutex::new(DaemonState::new(panel_command()?)));
    let hotkey_state = state.clone();
    larj_rust::platform::trigger::spawn_hotkey_listener(settings.hotkey, move || {
        if let Ok(mut state) = hotkey_state.lock() {
            let _ = state.handle_result(Command::Toggle);
        }
    })?;

    larj_rust::platform::trigger::ipc_listen(move |command| {
        state
            .lock()
            .map(|mut state| state.handle(command))
            .unwrap_or_else(|err| Response::Err(err.to_string()))
    })
}

#[derive(Debug)]
struct DaemonState {
    panel: Option<Child>,
    panel_command: Vec<String>,
}

impl DaemonState {
    fn new(panel_command: Vec<String>) -> Self {
        Self {
            panel: None,
            panel_command,
        }
    }

    fn handle(&mut self, command: Command) -> Response {
        self.handle_result(command)
            .unwrap_or_else(|err| Response::Err(err.to_string()))
    }

    fn handle_result(&mut self, command: Command) -> Result<Response> {
        match command {
            Command::Show => {
                self.show_panel()?;
                Ok(Response::Ok)
            }
            Command::Hide => {
                self.hide_panel()?;
                Ok(Response::Ok)
            }
            Command::Toggle => {
                if self.panel_visible()? {
                    self.hide_panel()?;
                } else {
                    self.show_panel()?;
                }
                Ok(Response::Ok)
            }
            Command::Status => {
                let panel_visible = self.panel_visible()?;
                Ok(Response::Status {
                    panel_visible,
                    pid: self.panel.as_ref().map(Child::id),
                })
            }
            Command::Quit => {
                self.hide_panel()?;
                Ok(Response::Ok)
            }
            Command::PanelExiting { pid } => {
                if self.panel.as_ref().is_some_and(|panel| panel.id() == pid) {
                    self.panel = None;
                }
                Ok(Response::Ok)
            }
        }
    }

    fn panel_visible(&mut self) -> Result<bool> {
        if self
            .panel
            .as_mut()
            .map(|panel| panel.try_wait())
            .transpose()?
            .flatten()
            .is_some()
        {
            self.panel = None;
        }
        Ok(self.panel.is_some())
    }

    fn show_panel(&mut self) -> Result<()> {
        if self.panel_visible()? {
            return Ok(());
        }

        let Some((program, args)) = self.panel_command.split_first() else {
            bail!("empty panel command");
        };
        let child = ProcessCommand::new(program)
            .args(args)
            .spawn()
            .with_context(|| format!("spawn panel command {program}"))?;
        self.panel = Some(child);
        Ok(())
    }

    fn hide_panel(&mut self) -> Result<()> {
        let Some(mut panel) = self.panel.take() else {
            return Ok(());
        };
        let _ = panel.kill();
        let _ = panel.wait();
        Ok(())
    }
}

fn panel_command() -> Result<Vec<String>> {
    if let Ok(value) = env::var("LARJ_TRIGGER_PANEL_CMD") {
        return shell_words::split(&value).context("parse LARJ_TRIGGER_PANEL_CMD");
    }

    Ok(vec![default_panel_path()?.display().to_string()])
}

fn default_panel_path() -> Result<PathBuf> {
    let mut path = env::current_exe().context("resolve larj-trigger path")?;
    path.set_file_name(if cfg!(windows) {
        "larj-rust.exe"
    } else {
        "larj-rust"
    });
    Ok(path)
}
