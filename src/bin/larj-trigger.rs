use std::env;
use std::path::{Path, PathBuf};
use std::process::{Child, Command as ProcessCommand};
use std::sync::{Arc, Mutex};
use std::thread;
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
        let _ = handle_command(hotkey_state.clone(), Command::Toggle);
    })?;

    larj_rust::platform::trigger::ipc_listen(move |command| handle_command(state.clone(), command))
}

fn handle_command(state: Arc<Mutex<DaemonState>>, command: Command) -> Response {
    let synchronous = matches!(command, Command::Quit);
    let action = match state.lock() {
        Ok(mut state) => state.plan(command),
        Err(err) => return Response::Err(err.to_string()),
    };
    let action = match action {
        Ok(action) => action,
        Err(err) => return Response::Err(err.to_string()),
    };

    match action {
        DaemonAction::Noop => Response::Ok,
        DaemonAction::Status(response) => response,
        DaemonAction::Reap(panel) => {
            panel.reap_after_exit_notification();
            Response::Ok
        }
        DaemonAction::Show(request) if synchronous || !request.panel_command.default_panel => {
            let result = execute_show(*request);
            match state.lock() {
                Ok(mut state) => state.finish_show(result),
                Err(err) => Response::Err(err.to_string()),
            }
        }
        DaemonAction::Show(request) => {
            thread::spawn(move || {
                let result = execute_show(*request);
                if let Ok(mut state) = state.lock() {
                    let _ = state.finish_show(result);
                }
            });
            Response::Ok
        }
        DaemonAction::Hide(panel) if synchronous => {
            let result = panel.close();
            match state.lock() {
                Ok(mut state) => state.finish_hide(result),
                Err(err) => Response::Err(err.to_string()),
            }
        }
        DaemonAction::Hide(panel) => {
            thread::spawn(move || {
                let result = panel.close();
                if let Ok(mut state) = state.lock() {
                    let _ = state.finish_hide(result);
                }
            });
            Response::Ok
        }
    }
}

#[derive(Debug)]
struct DaemonState {
    panel: Option<PanelHandle>,
    panel_command: PanelCommand,
    settings: larj_rust::config::Settings,
    operation: Option<DaemonOperation>,
}

impl DaemonState {
    fn new(panel_command: PanelCommand, settings: larj_rust::config::Settings) -> Self {
        Self {
            panel: None,
            panel_command,
            settings,
            operation: None,
        }
    }

    #[cfg(test)]
    fn handle_result(&mut self, command: Command) -> Result<Response> {
        let action = self.plan(command)?;
        self.execute_action(action)
    }

    fn plan(&mut self, command: Command) -> Result<DaemonAction> {
        match command {
            Command::Show => self.plan_show(),
            Command::Hide | Command::Quit => self.plan_hide(),
            Command::Toggle => {
                if self.panel_visible()? {
                    self.plan_hide()
                } else {
                    self.plan_show()
                }
            }
            Command::Status => {
                let panel_visible =
                    self.panel_visible()? || self.operation == Some(DaemonOperation::Showing);
                Ok(DaemonAction::Status(Response::Status {
                    panel_visible,
                    pid: self.panel.as_ref().and_then(PanelHandle::pid),
                }))
            }
            Command::PanelExiting { pid } => {
                if self
                    .panel
                    .as_ref()
                    .is_some_and(|panel| panel.pid() == Some(pid))
                {
                    let panel = self.panel.take().expect("panel exists after pid match");
                    Ok(DaemonAction::Reap(panel))
                } else {
                    Ok(DaemonAction::Noop)
                }
            }
        }
    }

    #[cfg(test)]
    fn execute_action(&mut self, action: DaemonAction) -> Result<Response> {
        match action {
            DaemonAction::Noop => Ok(Response::Ok),
            DaemonAction::Status(response) => Ok(response),
            DaemonAction::Reap(panel) => {
                panel.reap_after_exit_notification();
                Ok(Response::Ok)
            }
            DaemonAction::Show(request) => {
                let result = execute_show(*request);
                Ok(self.finish_show(result))
            }
            DaemonAction::Hide(panel) => {
                let result = panel.close();
                Ok(self.finish_hide(result))
            }
        }
    }

    fn plan_show(&mut self) -> Result<DaemonAction> {
        if self.operation.is_some() || self.panel_visible()? {
            return Ok(DaemonAction::Noop);
        }
        self.refresh_settings();
        self.operation = Some(DaemonOperation::Showing);
        Ok(DaemonAction::Show(Box::new(ShowRequest {
            panel_command: self.panel_command.clone(),
            settings: self.settings.clone(),
        })))
    }

    fn plan_hide(&mut self) -> Result<DaemonAction> {
        if self.operation.is_some() {
            return Ok(DaemonAction::Noop);
        }
        let Some(panel) = self.panel.take() else {
            return Ok(DaemonAction::Noop);
        };
        self.operation = Some(DaemonOperation::Hiding);
        Ok(DaemonAction::Hide(panel))
    }

    fn panel_visible(&mut self) -> Result<bool> {
        let Some(panel) = self.panel.as_mut() else {
            return Ok(false);
        };
        match panel {
            PanelHandle::Direct(child) => {
                if child.try_wait()?.is_none() {
                    Ok(true)
                } else {
                    self.panel = None;
                    Ok(false)
                }
            }
            #[cfg(target_os = "linux")]
            PanelHandle::Hyprland(panel) => {
                if panel.refresh_visible()? {
                    Ok(true)
                } else {
                    self.panel = None;
                    Ok(false)
                }
            }
        }
    }

    fn refresh_settings(&mut self) {
        if let Ok(settings) =
            larj_rust::config::load_settings(&larj_rust::config::default_settings_path())
        {
            self.settings = settings;
        }
    }

    fn finish_show(&mut self, result: Result<PanelShow>) -> Response {
        self.operation = None;
        match result {
            Ok(PanelShow::Started(panel)) => {
                self.panel = Some(panel);
                Response::Ok
            }
            Ok(PanelShow::StartedUntracked | PanelShow::NotUsed) => Response::Ok,
            Err(err) => Response::Err(err.to_string()),
        }
    }

    fn finish_hide(&mut self, result: Result<()>) -> Response {
        self.operation = None;
        result
            .map(|()| Response::Ok)
            .unwrap_or_else(|err| Response::Err(err.to_string()))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DaemonOperation {
    Showing,
    Hiding,
}

#[derive(Debug)]
enum DaemonAction {
    Noop,
    Status(Response),
    Show(Box<ShowRequest>),
    Hide(PanelHandle),
    Reap(PanelHandle),
}

#[derive(Debug, Clone)]
struct ShowRequest {
    panel_command: PanelCommand,
    settings: larj_rust::config::Settings,
}

fn execute_show(request: ShowRequest) -> Result<PanelShow> {
    match try_show_hyprland_panel(&request)? {
        PanelShow::Started(panel) => return Ok(PanelShow::Started(panel)),
        PanelShow::StartedUntracked => return Ok(PanelShow::StartedUntracked),
        PanelShow::NotUsed => {}
    }

    let Some((program, args)) = request.panel_command.argv.split_first() else {
        bail!("empty panel command");
    };
    let mut command = panel_process_command(program, args, request.panel_command.default_panel);
    let child = command
        .spawn()
        .with_context(|| format!("spawn panel command {program}"))?;
    Ok(PanelShow::Started(PanelHandle::Direct(child)))
}

fn try_show_hyprland_panel(request: &ShowRequest) -> Result<PanelShow> {
    #[cfg(target_os = "linux")]
    {
        show_hyprland_panel(&request.panel_command, &request.settings)
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = request;
        Ok(PanelShow::NotUsed)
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

    fn reap_after_exit_notification(self) {
        thread::spawn(move || match self {
            PanelHandle::Direct(mut child) => {
                let _ = child.wait();
            }
            #[cfg(target_os = "linux")]
            PanelHandle::Hyprland(_) => {}
        });
    }
}

fn panel_process_command(program: &str, args: &[String], default_panel: bool) -> ProcessCommand {
    let mut command = ProcessCommand::new(program);
    command.args(args);
    if default_panel {
        command.env("LARJ_CLOSE_ON_FOCUS_LOSS", "1");
    }
    command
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
        let Some(client) = hyprland_panel_client()? else {
            return Ok(false);
        };
        let visible = hyprland_client_is_visible_on_current_monitors(&client)?;
        if visible {
            self.address = client.address;
            self.pid = client.pid;
        }
        Ok(visible)
    }

    fn close(self) -> Result<()> {
        let target = self.address.or_else(|| {
            hyprland_panel_client()
                .ok()
                .flatten()
                .and_then(|client| client.address)
        });
        if let Some(address) = target {
            let _ = larj_rust::platform::compositor::run_hyprland_dispatch(
                &larj_rust::platform::compositor::HyprlandDispatch::new(
                    format!(
                        "hl.dsp.window.close({{ window = {} }})",
                        larj_rust::platform::compositor::lua_quote(&format!("address:{address}"))
                    ),
                    "closewindow",
                    format!("address:{address}"),
                ),
            );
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
    visible: Option<bool>,
    at: Option<[i32; 2]>,
    size: Option<[i32; 2]>,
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
    if !larj_rust::platform::compositor::run_hyprland_dispatch(&exec_arg) {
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
) -> Result<Option<larj_rust::platform::compositor::HyprlandDispatch>> {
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
    use larj_rust::platform::compositor::{parse_cursor_pos, parse_monitors};

    let Some(cursor_raw) = hyprctl_output(["cursorpos", "-j"])? else {
        return Ok(None);
    };
    let Some(monitors_raw) = hyprctl_output(["monitors", "-j"])? else {
        return Ok(None);
    };
    let cursor = parse_cursor_pos(&cursor_raw)?;
    let monitors = parse_monitors(&monitors_raw)?;
    let dimensions = launcher_window_dimensions(&settings.launcher);
    let Some(position) = hyprland_premap_position(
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
) -> larj_rust::platform::compositor::HyprlandDispatch {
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

    // Hyprland 0.57 起 hyprctl dispatch 的参数交给 Lua 求值，预映射规则
    // 走 hl.dsp.exec_cmd 的 rules 表；旧版仍是 [rules] 前缀的传统 exec。
    let rules = format!(
        "{{ float = true, size = {{{}, {}}}, move = {{{}, {}}} }}",
        dimensions.width, dimensions.height, position.x, position.y
    );
    larj_rust::platform::compositor::HyprlandDispatch::new(
        format!(
            "hl.dsp.exec_cmd({}, {rules})",
            larj_rust::platform::compositor::lua_quote(&command)
        ),
        "exec",
        format!(
            "[float; size {} {}; move {} {}] {}",
            dimensions.width, dimensions.height, position.x, position.y, command
        ),
    )
}

#[cfg(target_os = "linux")]
fn hyprland_premap_position(
    cursor: larj_rust::platform::compositor::CursorPos,
    monitors: &[larj_rust::platform::compositor::MonitorGeometry],
    window_width: i32,
    window_height: i32,
) -> Option<larj_rust::platform::compositor::WindowPosition> {
    use larj_rust::platform::compositor::target_position;

    let monitor = monitors
        .iter()
        .find(|monitor| {
            cursor.x >= monitor.x
                && cursor.x < monitor.x + monitor.width
                && cursor.y >= monitor.y
                && cursor.y < monitor.y + monitor.height
        })
        .or_else(|| monitors.first())?;
    let global = target_position(cursor, monitors, window_width, window_height)?;

    Some(larj_rust::platform::compositor::WindowPosition {
        x: global.x - monitor.x,
        y: global.y - monitor.y,
    })
}

#[cfg(target_os = "linux")]
fn should_force_x11_backend_for_hyprland() -> bool {
    env::var_os("WINIT_UNIX_BACKEND").is_none_or(|value| value.is_empty())
        && env::var_os("DISPLAY").is_some_and(|value| !value.is_empty())
}

#[cfg(target_os = "linux")]
fn hyprctl_output<const N: usize>(args: [&str; N]) -> Result<Option<String>> {
    if let [cmd, "-j"] = args.as_slice() {
        if let Some(raw) = larj_rust::platform::compositor::hyprland_json_query(cmd) {
            return Ok(Some(raw));
        }
    }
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
    let clients = parse_hyprland_panel_clients(&raw)?;
    let monitors = hyprland_monitor_geometries().ok().flatten();
    Ok(select_hyprland_panel_client(clients, monitors.as_deref()))
}

#[cfg(target_os = "linux")]
fn parse_hyprland_panel_clients(raw: &str) -> Result<Vec<HyprlandClient>> {
    serde_json::from_str(raw).context("parse Hyprland clients")
}

#[cfg(target_os = "linux")]
fn select_hyprland_panel_client(
    clients: Vec<HyprlandClient>,
    monitors: Option<&[larj_rust::platform::compositor::MonitorGeometry]>,
) -> Option<HyprlandClient> {
    clients
        .into_iter()
        .filter(is_hyprland_panel_client)
        .find(|client| hyprland_client_is_visible_on_monitors(client, monitors))
}

#[cfg(target_os = "linux")]
fn is_hyprland_panel_client(client: &HyprlandClient) -> bool {
    client.class.as_deref() == Some("larj-rust")
        || client.initial_class.as_deref() == Some("larj-rust")
        || client.title.as_deref() == Some("Larj Rust")
}

#[cfg(target_os = "linux")]
fn hyprland_client_is_visible_on_current_monitors(client: &HyprlandClient) -> Result<bool> {
    let monitors = hyprland_monitor_geometries()?;
    Ok(hyprland_client_is_visible_on_monitors(
        client,
        monitors.as_deref(),
    ))
}

#[cfg(target_os = "linux")]
fn hyprland_monitor_geometries(
) -> Result<Option<Vec<larj_rust::platform::compositor::MonitorGeometry>>> {
    let Some(monitors_raw) = hyprctl_output(["monitors", "-j"])? else {
        return Ok(None);
    };
    larj_rust::platform::compositor::parse_monitors(&monitors_raw).map(Some)
}

#[cfg(target_os = "linux")]
fn hyprland_client_is_visible_on_monitors(
    client: &HyprlandClient,
    monitors: Option<&[larj_rust::platform::compositor::MonitorGeometry]>,
) -> bool {
    if client.visible == Some(false) {
        return false;
    }

    let Some(monitors) = monitors else {
        return client.visible.unwrap_or(true);
    };
    let (Some([x, y]), Some([width, height])) = (client.at, client.size) else {
        return client.visible.unwrap_or(true);
    };
    if width <= 0 || height <= 0 {
        return false;
    }

    window_intersects_any_monitor(x, y, width, height, monitors)
}

#[cfg(target_os = "linux")]
fn window_intersects_any_monitor(
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    monitors: &[larj_rust::platform::compositor::MonitorGeometry],
) -> bool {
    let right = x.saturating_add(width);
    let bottom = y.saturating_add(height);
    monitors.iter().any(|monitor| {
        let monitor_right = monitor.x.saturating_add(monitor.width);
        let monitor_bottom = monitor.y.saturating_add(monitor.height);
        x < monitor_right && right > monitor.x && y < monitor_bottom && bottom > monitor.y
    })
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
        thread::sleep(Duration::from_millis(30));
    }
}

#[cfg(target_os = "linux")]
fn wait_for_hyprland_panel_gone(timeout: Duration) -> Result<()> {
    let started = Instant::now();
    while hyprland_panel_client()?.is_some() && started.elapsed() < timeout {
        thread::sleep(Duration::from_millis(30));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(target_os = "linux")]
    use larj_rust::layout::WindowDimensions;
    #[cfg(target_os = "linux")]
    use larj_rust::platform::compositor::{CursorPos, MonitorGeometry, WindowPosition};
    #[cfg(target_os = "linux")]
    use std::path::Path;
    use std::time::{Duration, Instant};

    #[test]
    fn direct_default_panel_command_closes_on_focus_loss() {
        let command = panel_process_command("/tmp/larj-rust", &["--flag".to_string()], true);

        assert_eq!(
            command.get_envs().find_map(|(key, value)| {
                (key == "LARJ_CLOSE_ON_FOCUS_LOSS").then(|| value.unwrap().to_str().unwrap())
            }),
            Some("1")
        );
    }

    #[test]
    fn custom_panel_command_does_not_force_focus_loss_behavior() {
        let command = panel_process_command("/tmp/custom-panel", &[], false);

        assert!(!command
            .get_envs()
            .any(|(key, _)| key == "LARJ_CLOSE_ON_FOCUS_LOSS"));
    }

    #[test]
    fn duplicate_show_is_noop_while_show_operation_is_pending() {
        let mut state = DaemonState::new(
            PanelCommand {
                argv: vec!["sleep".to_string(), "60".to_string()],
                default_panel: false,
            },
            larj_rust::config::Settings::default(),
        );

        let first = state.plan_show().unwrap();
        let second = state.plan_show().unwrap();

        assert!(matches!(first, DaemonAction::Show(_)));
        assert!(matches!(second, DaemonAction::Noop));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn hyprland_exec_arg_prepositions_panel_before_mapping() {
        let dispatch = hyprland_exec_arg(
            &["/tmp/Larj App/larj-rust".to_string(), "--flag".to_string()],
            WindowPosition { x: 416, y: 463 },
            WindowDimensions {
                width: 326,
                height: 402,
            },
            true,
            Some(Path::new("/home/lis/Larj/Larj-rust")),
        );

        assert!(dispatch.lua.starts_with(
            "hl.dsp.exec_cmd('cd /home/lis/Larj/Larj-rust && env"
        ));
        assert!(dispatch.lua.ends_with(
            "--flag', { float = true, size = {326, 402}, move = {416, 463} })"
        ));
        assert_eq!(dispatch.action, "exec");
        assert!(dispatch.arg.starts_with("[float; size 326 402; move 416 463] "));
        let command = dispatch
            .arg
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

    #[cfg(target_os = "linux")]
    #[test]
    fn hyprland_premap_position_uses_monitor_relative_coordinates() {
        let monitors = vec![
            MonitorGeometry {
                x: 0,
                y: 0,
                width: 1920,
                height: 1080,
            },
            MonitorGeometry {
                x: 1920,
                y: 0,
                width: 1920,
                height: 1080,
            },
        ];

        let position =
            hyprland_premap_position(CursorPos { x: 3091, y: 619 }, &monitors, 326, 402).unwrap();

        assert_eq!(position, WindowPosition { x: 1153, y: 418 });
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn hyprland_panel_from_missing_client_does_not_create_empty_handle() {
        assert!(hyprland_panel_from_client(None).is_none());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn hyprland_panel_client_selection_ignores_offscreen_clients() {
        let clients = vec![
            HyprlandClient {
                address: Some("0xoffscreen".to_string()),
                class: Some("larj-rust".to_string()),
                initial_class: Some("larj-rust".to_string()),
                title: Some("Larj Rust".to_string()),
                pid: Some(100),
                visible: Some(true),
                at: Some([4350, 375]),
                size: Some([326, 402]),
            },
            HyprlandClient {
                address: Some("0xonscreen".to_string()),
                class: Some("larj-rust".to_string()),
                initial_class: Some("larj-rust".to_string()),
                title: Some("Larj Rust".to_string()),
                pid: Some(101),
                visible: Some(true),
                at: Some([571, 604]),
                size: Some([326, 402]),
            },
        ];
        let monitors = vec![
            larj_rust::platform::compositor::MonitorGeometry {
                x: 0,
                y: 0,
                width: 1920,
                height: 1080,
            },
            larj_rust::platform::compositor::MonitorGeometry {
                x: 1920,
                y: 0,
                width: 1920,
                height: 1080,
            },
        ];

        let client = select_hyprland_panel_client(clients, Some(&monitors)).unwrap();

        assert_eq!(client.address.as_deref(), Some("0xonscreen"));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn hyprland_panel_client_selection_rejects_only_offscreen_client() {
        let clients = vec![HyprlandClient {
            address: Some("0xoffscreen".to_string()),
            class: Some("larj-rust".to_string()),
            initial_class: Some("larj-rust".to_string()),
            title: Some("Larj Rust".to_string()),
            pid: Some(100),
            visible: Some(true),
            at: Some([4350, 375]),
            size: Some([326, 402]),
        }];
        let monitors = vec![
            larj_rust::platform::compositor::MonitorGeometry {
                x: 0,
                y: 0,
                width: 1920,
                height: 1080,
            },
            larj_rust::platform::compositor::MonitorGeometry {
                x: 1920,
                y: 0,
                width: 1920,
                height: 1080,
            },
        ];

        assert!(select_hyprland_panel_client(clients, Some(&monitors)).is_none());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn window_intersection_accepts_partial_overlap() {
        let monitors = vec![larj_rust::platform::compositor::MonitorGeometry {
            x: 0,
            y: 0,
            width: 1920,
            height: 1080,
        }];

        assert!(window_intersects_any_monitor(
            1910, 500, 326, 402, &monitors
        ));
        assert!(!window_intersects_any_monitor(
            1920, 500, 326, 402, &monitors
        ));
    }

    #[cfg(unix)]
    #[test]
    fn panel_exiting_reaps_direct_child() {
        let child = ProcessCommand::new("sh")
            .args(["-c", "exit 0"])
            .spawn()
            .unwrap();
        let pid = child.id();
        let mut state = DaemonState::new(
            PanelCommand {
                argv: vec!["/tmp/larj-rust".to_string()],
                default_panel: true,
            },
            larj_rust::config::Settings::default(),
        );
        state.panel = Some(PanelHandle::Direct(child));

        state.handle_result(Command::PanelExiting { pid }).unwrap();

        assert_child_reaped(pid);
    }

    #[cfg(unix)]
    fn assert_child_reaped(pid: u32) {
        let started = Instant::now();
        loop {
            if !child_is_zombie(pid) {
                return;
            }
            assert!(
                started.elapsed() < Duration::from_secs(1),
                "child process {pid} remained zombie"
            );
            thread::sleep(Duration::from_millis(10));
        }
    }

    #[cfg(unix)]
    fn child_is_zombie(pid: u32) -> bool {
        let output = ProcessCommand::new("ps")
            .args(["-o", "stat=", "-p", &pid.to_string()])
            .output()
            .unwrap();
        if !output.status.success() {
            return false;
        }
        String::from_utf8_lossy(&output.stdout).contains('Z')
    }
}
