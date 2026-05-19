use std::io::{self, BufRead, Write};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    Show,
    Hide,
    Toggle,
    Status,
    Quit,
    PanelExiting { pid: u32 },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Response {
    Ok,
    Err(String),
    Status {
        panel_visible: bool,
        pid: Option<u32>,
    },
}

pub fn write_command(w: &mut impl Write, cmd: &Command) -> io::Result<()> {
    match cmd {
        Command::Show => writeln!(w, "show"),
        Command::Hide => writeln!(w, "hide"),
        Command::Toggle => writeln!(w, "toggle"),
        Command::Status => writeln!(w, "status"),
        Command::Quit => writeln!(w, "quit"),
        Command::PanelExiting { pid } => writeln!(w, "panel-exiting pid={pid}"),
    }
}

pub fn read_command(r: &mut impl BufRead) -> io::Result<Command> {
    let line = read_protocol_line(r)?;
    match line.as_str() {
        "show" => Ok(Command::Show),
        "hide" => Ok(Command::Hide),
        "toggle" => Ok(Command::Toggle),
        "status" => Ok(Command::Status),
        "quit" => Ok(Command::Quit),
        _ => line
            .strip_prefix("panel-exiting pid=")
            .and_then(|pid| pid.parse().ok())
            .map(|pid| Command::PanelExiting { pid })
            .ok_or_else(|| invalid_data(format!("unknown command: {line}"))),
    }
}

pub fn write_response(w: &mut impl Write, response: &Response) -> io::Result<()> {
    match response {
        Response::Ok => writeln!(w, "ok"),
        Response::Err(msg) => writeln!(w, "err {}", sanitize_line(msg)),
        Response::Status { panel_visible, pid } => {
            let visible = if *panel_visible { "visible" } else { "hidden" };
            let pid = pid
                .map(|pid| pid.to_string())
                .unwrap_or_else(|| "none".to_string());
            writeln!(w, "panel={visible} pid={pid}")
        }
    }
}

pub fn read_response(r: &mut impl BufRead) -> io::Result<Response> {
    let line = read_protocol_line(r)?;
    if line == "ok" {
        return Ok(Response::Ok);
    }
    if let Some(msg) = line.strip_prefix("err ") {
        return Ok(Response::Err(msg.to_string()));
    }

    let mut panel_visible = None;
    let mut pid = None;
    for part in line.split_whitespace() {
        if let Some(value) = part.strip_prefix("panel=") {
            panel_visible = Some(match value {
                "visible" => true,
                "hidden" => false,
                _ => return Err(invalid_data(format!("invalid panel status: {line}"))),
            });
        } else if let Some(value) = part.strip_prefix("pid=") {
            pid = match value {
                "none" => None,
                value => Some(
                    value
                        .parse()
                        .map_err(|_| invalid_data(format!("invalid pid: {line}")))?,
                ),
            };
        }
    }

    panel_visible
        .map(|panel_visible| Response::Status { panel_visible, pid })
        .ok_or_else(|| invalid_data(format!("unknown response: {line}")))
}

fn read_protocol_line(r: &mut impl BufRead) -> io::Result<String> {
    let mut line = String::new();
    if r.read_line(&mut line)? == 0 {
        return Err(io::Error::new(
            io::ErrorKind::UnexpectedEof,
            "missing IPC line",
        ));
    }
    Ok(line.trim_end_matches(['\r', '\n']).to_string())
}

fn sanitize_line(value: &str) -> String {
    value.replace(['\r', '\n'], " ")
}

fn invalid_data(message: String) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::BufReader;

    #[test]
    fn command_round_trip_preserves_panel_exiting_pid() {
        let mut raw = Vec::new();
        write_command(&mut raw, &Command::PanelExiting { pid: 42 }).unwrap();

        let parsed = read_command(&mut BufReader::new(raw.as_slice())).unwrap();

        assert_eq!(parsed, Command::PanelExiting { pid: 42 });
    }

    #[test]
    fn status_response_round_trip_preserves_visibility_and_pid() {
        let response = Response::Status {
            panel_visible: true,
            pid: Some(123),
        };
        let mut raw = Vec::new();
        write_response(&mut raw, &response).unwrap();

        let parsed = read_response(&mut BufReader::new(raw.as_slice())).unwrap();

        assert_eq!(parsed, response);
    }
}
