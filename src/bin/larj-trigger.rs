use std::env;
use std::path::{Path, PathBuf};
use std::process::{Child, Command as ProcessCommand};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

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
    let state = Arc::new(Mutex::new(DaemonState::new(
        panel_command()?,
        settings.clone(),
    )));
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
    panel: Option<PanelHandle>,
    panel_command: PanelCommand,
    settings: larj_rust::config::Settings,
}

impl DaemonState {
    fn new(panel_command: PanelCommand, settings: larj_rust::config::Settings) -> Self {
        Self {
            panel: None,
            panel_command,
            settings,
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
                    pid: self.panel.as_ref().and_then(PanelHandle::pid),
                })
            }
            Command::Quit => {
                self.hide_panel()?;
                Ok(Response::Ok)
            }
            Command::PanelExiting { pid } => {
                if self
                    .panel
                    .as_ref()
                    .is_some_and(|panel| panel.pid() == Some(pid))
                {
                    self.panel = None;
                }
                Ok(Response::Ok)
            }
        }
    }

    fn panel_visible(&mut self) -> Result<bool> {
        let Some(panel) = self.panel.as_mut() else {
            return Ok(false);
        };
        if panel.is_visible()? {
            Ok(true)
        } else {
            self.panel = None;
            Ok(false)
        }
    }

    fn show_panel(&mut self) -> Result<()> {
        if self.panel_visible()? {
            return Ok(());
        }
        self.refresh_settings();

        match self.try_show_hyprland_panel()? {
            PanelShow::Started(panel) => {
                self.panel = Some(panel);
                return Ok(());
            }
            PanelShow::StartedUntracked => return Ok(()),
            PanelShow::NotUsed => {}
        }

        let Some((program, args)) = self.panel_command.argv.split_first() else {
            bail!("empty panel command");
        };
        let child = ProcessCommand::new(program)
            .args(args)
            .spawn()
            .with_context(|| format!("spawn panel command {program}"))?;
        self.panel = Some(PanelHandle::Direct(child));
        Ok(())
    }

    fn hide_panel(&mut self) -> Result<()> {
        let Some(panel) = self.panel.take() else {
            return Ok(());
        };
        panel.close()?;
        Ok(())
    }

    fn refresh_settings(&mut self) {
        if let Ok(settings) =
            larj_rust::config::load_settings(&larj_rust::config::default_settings_path())
        {
            self.settings = settings;
        }
    }

    fn try_show_hyprland_panel(&self) -> Result<PanelShow> {
        #[cfg(target_os = "linux")]
        {
            show_hyprland_panel(&self.panel_command, &self.settings)
        }
        #[cfg(not(target_os = "linux"))]
        {
            Ok(PanelShow::NotUsed)
        }
    }
}

#[derive(Debug, Clone)]
struct PanelCommand {
    argv: Vec<String>,
    default_panel: bool,
}

#[derive(Debug)]
enum PanelHandle {
    Direct(Child),
    #[cfg(target_os = "linux")]
    Hyprland(HyprlandPanel),
}

#[derive(Debug)]
enum PanelShow {
    NotUsed,
    Started(PanelHandle),
    StartedUntracked,
}

impl PanelHandle {
    fn pid(&self) -> Option<u32> {
        match self {
            PanelHandle::Direct(child) => Some(child.id()),
            #[cfg(target_os = "linux")]
            PanelHandle::Hyprland(panel) => panel.pid,
        }
    }

    fn is_visible(&mut self) -> Result<bool> {
        match self {
            PanelHandle::Direct(child) => Ok(child.try_wait()?.is_none()),
            #[cfg(target_os = "linux")]
            PanelHandle::Hyprland(panel) => panel.refresh_visible(),
        }
    }

    fn close(self) -> Result<()> {
        match self {
            PanelHandle::Direct(mut child) => {
                let _ = child.kill();
                let _ = child.wait();
                Ok(())
            }
            #[cfg(target_os = "linux")]
            PanelHandle::Hyprland(panel) => panel.close(),
        }
    }
}

fn panel_command() -> Result<PanelCommand> {
    if let Ok(value) = env::var("LARJ_TRIGGER_PANEL_CMD") {
        return Ok(PanelCommand {
            argv: shell_words::split(&value).context("parse LARJ_TRIGGER_PANEL_CMD")?,
            default_panel: false,
        });
    }

    Ok(PanelCommand {
        argv: vec![default_panel_path()?.display().to_string()],
        default_panel: true,
    })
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

#[cfg(target_os = "linux")]
#[derive(Debug, Clone)]
struct HyprlandPanel {
    address: Option<String>,
    pid: Option<u32>,
}

#[cfg(target_os = "linux")]
impl HyprlandPanel {
    fn refresh_visible(&mut self) -> Result<bool> {
        if let Some(client) = hyprland_panel_client()? {
            self.address = client.address;
            self.pid = client.pid;
            Ok(true)
        } else {
            Ok(false)
        }
    }

    fn close(self) -> Result<()> {
        let target = self.address.or_else(|| {
            hyprland_panel_client()
                .ok()
                .flatten()
                .and_then(|client| client.address)
        });
        if let Some(address) = target {
            let _ = ProcessCommand::new("hyprctl")
                .args(["dispatch", "closewindow", &format!("address:{address}")])
                .output();
        }
        wait_for_hyprland_panel_gone(Duration::from_secs(3))?;
        Ok(())
    }
}

#[cfg(target_os = "linux")]
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize)]
struct HyprlandClient {
    address: Option<String>,
    class: Option<String>,
    #[serde(rename = "initialClass")]
    initial_class: Option<String>,
    title: Option<String>,
    pid: Option<u32>,
}

#[cfg(target_os = "linux")]
fn show_hyprland_panel(
    panel_command: &PanelCommand,
    settings: &larj_rust::config::Settings,
) -> Result<PanelShow> {
    if !panel_command.default_panel || !should_use_hyprland_premap(settings) {
        return Ok(PanelShow::NotUsed);
    }

    let Some(exec_arg) = hyprland_panel_exec_arg(&panel_command.argv, settings)? else {
        return Ok(PanelShow::NotUsed);
    };
    let output = ProcessCommand::new("hyprctl")
        .args(["dispatch", "exec", &exec_arg])
        .output()
        .context("start panel through Hyprland exec")?;
    if !output.status.success() {
        return Ok(PanelShow::NotUsed);
    }

    Ok(wait_for_hyprland_panel(Duration::from_secs(3))?
        .map(|panel| PanelShow::Started(PanelHandle::Hyprland(panel)))
        .unwrap_or(PanelShow::StartedUntracked))
}

#[cfg(target_os = "linux")]
fn should_use_hyprland_premap(settings: &larj_rust::config::Settings) -> bool {
    use larj_rust::config::{CompositorIntegration, WindowPlacement};

    matches!(
        settings.window.compositor_integration,
        CompositorIntegration::Auto | CompositorIntegration::Hyprland
    ) && matches!(
        settings.window.placement,
        WindowPlacement::Auto | WindowPlacement::Mouse
    )
}

#[cfg(target_os = "linux")]
fn hyprland_panel_exec_arg(
    panel_command: &[String],
    settings: &larj_rust::config::Settings,
) -> Result<Option<String>> {
    let Some((position, dimensions)) = hyprland_panel_geometry(settings)? else {
        return Ok(None);
    };
    Ok(Some(hyprland_exec_arg(
        panel_command,
        position,
        dimensions,
        should_force_x11_backend_for_hyprland(),
        env::current_dir().ok().as_deref(),
    )))
}

#[cfg(target_os = "linux")]
fn hyprland_panel_geometry(
    settings: &larj_rust::config::Settings,
) -> Result<
    Option<(
        larj_rust::platform::compositor::WindowPosition,
        larj_rust::layout::WindowDimensions,
    )>,
> {
    use larj_rust::layout::launcher_window_dimensions;
    use larj_rust::platform::compositor::{parse_cursor_pos, parse_monitors, target_position};

    let Some(cursor_raw) = hyprctl_output(["cursorpos", "-j"])? else {
        return Ok(None);
    };
    let Some(monitors_raw) = hyprctl_output(["monitors", "-j"])? else {
        return Ok(None);
    };
    let cursor = parse_cursor_pos(&cursor_raw)?;
    let monitors = parse_monitors(&monitors_raw)?;
    let dimensions = launcher_window_dimensions(&settings.launcher);
    let Some(position) = target_position(
        cursor,
        &monitors,
        dimensions.width as i32,
        dimensions.height as i32,
    ) else {
        return Ok(None);
    };

    Ok(Some((position, dimensions)))
}

#[cfg(target_os = "linux")]
fn hyprland_exec_arg(
    panel_command: &[String],
    position: larj_rust::platform::compositor::WindowPosition,
    dimensions: larj_rust::layout::WindowDimensions,
    force_x11_backend: bool,
    current_dir: Option<&Path>,
) -> String {
    let mut command = Vec::with_capacity(panel_command.len() + 4);
    command.push("env".to_string());
    if force_x11_backend {
        command.push("WINIT_UNIX_BACKEND=x11".to_string());
    }
    command.push("LARJ_SKIP_STARTUP_PLACEMENT=1".to_string());
    command.push("LARJ_CLOSE_ON_FOCUS_LOSS=1".to_string());
    command.extend(panel_command.iter().cloned());

    let command = shell_words::join(command);
    let command = current_dir
        .map(|dir| {
            format!(
                "cd {} && {command}",
                shell_words::quote(&dir.display().to_string())
            )
        })
        .unwrap_or(command);

    format!(
        "[float; size {} {}; move {} {}] {}",
        dimensions.width, dimensions.height, position.x, position.y, command
    )
}

#[cfg(target_os = "linux")]
fn should_force_x11_backend_for_hyprland() -> bool {
    env::var_os("WINIT_UNIX_BACKEND").is_none_or(|value| value.is_empty())
        && env::var_os("DISPLAY").is_some_and(|value| !value.is_empty())
}

#[cfg(target_os = "linux")]
fn hyprctl_output<const N: usize>(args: [&str; N]) -> Result<Option<String>> {
    let output = match ProcessCommand::new("hyprctl").args(args).output() {
        Ok(output) => output,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(err).context("run hyprctl"),
    };
    if !output.status.success() {
        return Ok(None);
    }
    String::from_utf8(output.stdout)
        .map(Some)
        .context("hyprctl output is not UTF-8")
}

#[cfg(target_os = "linux")]
fn hyprland_panel_client() -> Result<Option<HyprlandClient>> {
    let Some(raw) = hyprctl_output(["clients", "-j"])? else {
        return Ok(None);
    };
    parse_hyprland_panel_client(&raw)
}

#[cfg(target_os = "linux")]
fn parse_hyprland_panel_client(raw: &str) -> Result<Option<HyprlandClient>> {
    let clients: Vec<HyprlandClient> =
        serde_json::from_str(raw).context("parse Hyprland clients")?;
    Ok(clients.into_iter().find(is_hyprland_panel_client))
}

#[cfg(target_os = "linux")]
fn is_hyprland_panel_client(client: &HyprlandClient) -> bool {
    client.class.as_deref() == Some("larj-rust")
        || client.initial_class.as_deref() == Some("larj-rust")
        || client.title.as_deref() == Some("Larj Rust")
}

#[cfg(target_os = "linux")]
fn hyprland_panel_from_client(client: Option<HyprlandClient>) -> Option<HyprlandPanel> {
    client.map(|client| HyprlandPanel {
        address: client.address,
        pid: client.pid,
    })
}

#[cfg(target_os = "linux")]
fn wait_for_hyprland_panel(timeout: Duration) -> Result<Option<HyprlandPanel>> {
    let started = Instant::now();
    loop {
        if let Some(client) = hyprland_panel_client()? {
            return Ok(hyprland_panel_from_client(Some(client)));
        }
        if started.elapsed() >= timeout {
            return Ok(None);
        }
        std::thread::sleep(Duration::from_millis(30));
    }
}

#[cfg(target_os = "linux")]
fn wait_for_hyprland_panel_gone(timeout: Duration) -> Result<()> {
    let started = Instant::now();
    while hyprland_panel_client()?.is_some() && started.elapsed() < timeout {
        std::thread::sleep(Duration::from_millis(30));
    }
    Ok(())
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use larj_rust::layout::WindowDimensions;
    use larj_rust::platform::compositor::WindowPosition;

    #[test]
    fn hyprland_exec_arg_prepositions_panel_before_mapping() {
        let arg = hyprland_exec_arg(
            &["/tmp/Larj App/larj-rust".to_string(), "--flag".to_string()],
            WindowPosition { x: 416, y: 463 },
            WindowDimensions {
                width: 326,
                height: 402,
            },
            true,
            Some(Path::new("/home/lis/Larj/Larj-rust")),
        );

        assert!(arg.starts_with("[float; size 326 402; move 416 463] "));
        let command = arg
            .strip_prefix("[float; size 326 402; move 416 463] ")
            .unwrap();
        assert_eq!(
            shell_words::split(command).unwrap(),
            vec![
                "cd",
                "/home/lis/Larj/Larj-rust",
                "&&",
                "env",
                "WINIT_UNIX_BACKEND=x11",
                "LARJ_SKIP_STARTUP_PLACEMENT=1",
                "LARJ_CLOSE_ON_FOCUS_LOSS=1",
                "/tmp/Larj App/larj-rust",
                "--flag",
            ]
        );
    }

    #[test]
    fn hyprland_panel_from_missing_client_does_not_create_empty_handle() {
        assert!(hyprland_panel_from_client(None).is_none());
    }
}
