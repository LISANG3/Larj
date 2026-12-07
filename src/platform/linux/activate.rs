use std::env;

use anyhow::Result;

use crate::platform::compositor::{lua_quote, run_hyprland_dispatch, HyprlandDispatch};

pub fn activate_existing(window_title_substr: &str) -> Result<bool> {
    let needle = window_title_substr.trim();
    if needle.is_empty() || env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_none() {
        return Ok(false);
    }

    let selector = format!("title:.*{}.*", escape_hyprland_regex(needle));
    Ok(run_hyprland_dispatch(&HyprlandDispatch::new(
        format!("hl.dsp.focus({{ window = {} }})", lua_quote(&selector)),
        "focuswindow",
        selector,
    )))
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
