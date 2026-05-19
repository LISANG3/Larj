use anyhow::{bail, Result};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeySpec {
    pub modifiers: Vec<KeyModifier>,
    pub key: KeyCode,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyModifier {
    Ctrl,
    Alt,
    Shift,
    Super,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KeyCode {
    Space,
    Function(u8),
    MouseButton(u8),
    Character(char),
    Named(String),
}

pub fn parse_key_spec(value: &str) -> Result<KeySpec> {
    let mut modifiers = Vec::new();
    let mut key = None;

    for raw_part in value.split('+') {
        let part = raw_part.trim().to_ascii_lowercase();
        if part.is_empty() {
            bail!("empty key component");
        }

        if let Some(modifier) = parse_modifier(&part) {
            modifiers.push(modifier);
            continue;
        }

        if key.is_some() {
            bail!("multiple base keys in {value}");
        }
        key = Some(parse_key(&part)?);
    }

    let Some(key) = key else {
        bail!("missing base key in {value}");
    };

    Ok(KeySpec { modifiers, key })
}

fn parse_modifier(value: &str) -> Option<KeyModifier> {
    match value {
        "ctrl" | "control" => Some(KeyModifier::Ctrl),
        "alt" => Some(KeyModifier::Alt),
        "shift" => Some(KeyModifier::Shift),
        "super" | "win" | "meta" => Some(KeyModifier::Super),
        _ => None,
    }
}

fn parse_key(value: &str) -> Result<KeyCode> {
    if value == "space" {
        return Ok(KeyCode::Space);
    }

    if let Some(number) = value.strip_prefix('f') {
        if let Ok(number) = number.parse::<u8>() {
            if (1..=24).contains(&number) {
                return Ok(KeyCode::Function(number));
            }
        }
    }

    if let Some(number) = value.strip_prefix("xbutton") {
        if let Ok(number) = number.parse::<u8>() {
            if number > 0 {
                return Ok(KeyCode::MouseButton(number));
            }
        }
        bail!("invalid mouse button {value}");
    }

    let mut chars = value.chars();
    if let (Some(ch), None) = (chars.next(), chars.next()) {
        return Ok(KeyCode::Character(ch));
    }

    Ok(KeyCode::Named(value.to_string()))
}
