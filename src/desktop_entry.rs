use anyhow::{bail, Result};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DesktopEntry {
    pub name: String,
    pub exec: String,
    pub icon: Option<String>,
}

pub fn clean_exec(exec: &str) -> String {
    exec.split_whitespace()
        .filter(|part| !matches!(*part, "%f" | "%F" | "%u" | "%U" | "%i" | "%c" | "%k"))
        .collect::<Vec<_>>()
        .join(" ")
        .trim()
        .to_string()
}

pub fn parse_desktop_entry(raw: &str) -> Result<Option<DesktopEntry>> {
    let mut in_desktop_entry = false;
    let mut entry_type = String::new();
    let mut name = String::new();
    let mut exec = String::new();
    let mut icon = None;
    let mut no_display = false;
    let mut hidden = false;

    for line in raw.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }

        if line.starts_with('[') && line.ends_with(']') {
            in_desktop_entry = line == "[Desktop Entry]";
            continue;
        }

        if !in_desktop_entry {
            continue;
        }

        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        match key {
            "Type" => entry_type = value.to_string(),
            "Name" => name = value.to_string(),
            "Exec" => exec = clean_exec(value),
            "Icon" => icon = Some(value.to_string()),
            "NoDisplay" => no_display = value.eq_ignore_ascii_case("true"),
            "Hidden" => hidden = value.eq_ignore_ascii_case("true"),
            _ => {}
        }
    }

    if hidden || no_display || entry_type != "Application" {
        return Ok(None);
    }
    if name.trim().is_empty() || exec.trim().is_empty() {
        bail!("desktop entry missing Name or Exec");
    }

    Ok(Some(DesktopEntry { name, exec, icon }))
}
