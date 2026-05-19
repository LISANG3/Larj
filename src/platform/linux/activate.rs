use std::env;
use std::process::Command;

use anyhow::Result;

pub fn activate_existing(window_title_substr: &str) -> Result<bool> {
    let needle = window_title_substr.trim();
    if needle.is_empty() || env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_none() {
        return Ok(false);
    }

    let selector = format!("title:.*{}.*", escape_hyprland_regex(needle));
    let Ok(status) = Command::new("hyprctl")
        .args(["dispatch", "focuswindow", &selector])
        .status()
    else {
        return Ok(false);
    };
    Ok(status.success())
}

fn escape_hyprland_regex(value: &str) -> String {
    let mut escaped = String::with_capacity(value.len());
    for ch in value.chars() {
        if matches!(
            ch,
            '\\' | '.' | '+' | '*' | '?' | '(' | ')' | '|' | '[' | ']' | '{' | '}' | '^' | '$'
        ) {
            escaped.push('\\');
        }
        escaped.push(ch);
    }
    escaped
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hyprland_selector_escapes_regex_metacharacters() {
        assert_eq!(escape_hyprland_regex("A+B (1)"), r"A\+B \(1\)");
    }
}
