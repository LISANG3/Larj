use std::io::Write;
use std::process::{Command, Stdio};

use anyhow::{bail, Context, Result};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClipboardItem {
    pub raw_line: String,
    pub preview: String,
    pub kind: ClipboardItemKind,
    pub image_preview: Option<ClipboardImagePreview>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClipboardItemKind {
    Text,
    Image {
        mime_type: &'static str,
        format: &'static str,
        dimensions: Option<(u32, u32)>,
        size: Option<String>,
    },
    Binary,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClipboardImagePreview {
    pub width: usize,
    pub height: usize,
    pub rgba: Vec<u8>,
}

pub fn parse_cliphist_list(raw: &str, limit: usize) -> Vec<ClipboardItem> {
    raw.lines()
        .filter(|line| !line.trim().is_empty())
        .take(limit)
        .map(|line| {
            let raw_preview = line
                .split_once('\t')
                .map(|(_, preview)| preview)
                .unwrap_or(line)
                .trim()
                .to_string();
            let kind = parse_item_kind(&raw_preview);
            ClipboardItem {
                raw_line: line.to_string(),
                preview: display_preview(&raw_preview, &kind),
                kind,
                image_preview: None,
            }
        })
        .collect()
}

pub fn load_history_list(max_items: usize) -> Result<Vec<ClipboardItem>> {
    let output = Command::new("cliphist")
        .arg("list")
        .output()
        .context("运行 cliphist list")?;
    if !output.status.success() {
        bail!("cliphist list 失败");
    }

    let raw = String::from_utf8_lossy(&output.stdout);
    Ok(parse_cliphist_list(&raw, max_items))
}

pub fn load_image_preview(raw_line: &str) -> Result<Option<ClipboardImagePreview>> {
    let bytes = decode_item(raw_line)?;
    Ok(Some(image_preview_from_bytes(&bytes)?))
}

pub fn load_history(max_items: usize) -> Result<Vec<ClipboardItem>> {
    let mut items = load_history_list(max_items)?;
    for item in &mut items {
        if matches!(item.kind, ClipboardItemKind::Image { .. }) {
            item.image_preview = load_image_preview(&item.raw_line).ok().flatten();
        }
    }
    Ok(items)
}

pub fn restore_item(raw_line: &str, auto_paste: bool) -> Result<()> {
    let decoded = decode_item(raw_line)?;
    copy_to_clipboard(&decoded, clipboard_mime_type(raw_line, &decoded))?;
    if auto_paste {
        spawn_wtype_paste(350)?;
    }
    Ok(())
}

pub fn copy_text(text: &str) -> Result<()> {
    copy_to_clipboard(text.as_bytes(), Some("text/plain;charset=utf-8"))
}

pub fn paste_text(text: &str) -> Result<()> {
    copy_text(text)?;
    spawn_wtype_paste(350)
}

pub fn read_text() -> Result<Option<String>> {
    let output = match Command::new("wl-paste").arg("--no-newline").output() {
        Ok(output) => output,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(err).context("运行 wl-paste"),
    };
    if !output.status.success() {
        return Ok(None);
    }
    let text = String::from_utf8_lossy(&output.stdout).to_string();
    if text.is_empty() {
        Ok(None)
    } else {
        Ok(Some(text))
    }
}

pub fn delete_history_item(raw_line: &str) -> Result<()> {
    let mut child = Command::new("cliphist")
        .arg("delete")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .context("运行 cliphist delete")?;
    {
        let stdin = child.stdin.as_mut().context("打开 cliphist delete stdin")?;
        stdin
            .write_all(raw_line.as_bytes())
            .context("写入 cliphist 删除项")?;
        stdin.write_all(b"\n").context("写入 cliphist 换行")?;
    }

    let output = child.wait_with_output().context("等待 cliphist delete")?;
    if !output.status.success() {
        bail!("cliphist delete 失败");
    }
    Ok(())
}

fn parse_item_kind(preview: &str) -> ClipboardItemKind {
    let trimmed = preview.trim();
    let lower = trimmed.to_ascii_lowercase();
    if !lower.starts_with("[[ binary data") {
        return ClipboardItemKind::Text;
    }

    let tokens = lower
        .trim_matches(|c| c == '[' || c == ']')
        .split_whitespace()
        .collect::<Vec<_>>();
    let image = tokens.iter().find_map(|token| image_format_mime(token));
    let Some((format, mime_type)) = image else {
        return ClipboardItemKind::Binary;
    };

    ClipboardItemKind::Image {
        mime_type,
        format,
        dimensions: tokens.iter().find_map(|token| parse_dimensions(token)),
        size: parse_size_label(&tokens),
    }
}

fn display_preview(raw_preview: &str, kind: &ClipboardItemKind) -> String {
    match kind {
        ClipboardItemKind::Text => raw_preview.to_string(),
        ClipboardItemKind::Binary => "二进制数据".to_string(),
        ClipboardItemKind::Image {
            format,
            dimensions,
            size,
            ..
        } => {
            let mut parts = vec!["图片".to_string(), format.to_ascii_uppercase()];
            if let Some((width, height)) = dimensions {
                parts.push(format!("{width}x{height}"));
            }
            if let Some(size) = size {
                parts.push(size.clone());
            }
            parts.join(" · ")
        }
    }
}

fn parse_dimensions(value: &str) -> Option<(u32, u32)> {
    let (width, height) = value.split_once('x')?;
    Some((width.parse().ok()?, height.parse().ok()?))
}

fn parse_size_label(tokens: &[&str]) -> Option<String> {
    tokens.windows(2).find_map(|parts| {
        let amount = parts[0];
        let unit = parts[1];
        let normalized_unit = match unit {
            "b" => "B",
            "kb" => "KB",
            "kib" => "KiB",
            "mb" => "MB",
            "mib" => "MiB",
            "gb" => "GB",
            "gib" => "GiB",
            _ => return None,
        };
        amount
            .chars()
            .all(|value| value.is_ascii_digit() || value == '.')
            .then(|| format!("{amount} {normalized_unit}"))
    })
}

fn image_format_mime(format: &str) -> Option<(&'static str, &'static str)> {
    match format {
        "png" => Some(("png", "image/png")),
        "jpg" | "jpeg" => Some(("jpeg", "image/jpeg")),
        "gif" => Some(("gif", "image/gif")),
        "webp" => Some(("webp", "image/webp")),
        "bmp" => Some(("bmp", "image/bmp")),
        _ => None,
    }
}

fn decode_item(raw_line: &str) -> Result<Vec<u8>> {
    let mut child = Command::new("cliphist")
        .arg("decode")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .context("运行 cliphist decode")?;
    {
        let stdin = child.stdin.as_mut().context("打开 cliphist decode stdin")?;
        stdin
            .write_all(raw_line.as_bytes())
            .context("写入 cliphist 选择项")?;
        stdin.write_all(b"\n").context("写入 cliphist 换行")?;
    }

    let output = child.wait_with_output().context("等待 cliphist decode")?;
    if !output.status.success() {
        bail!("cliphist decode 失败");
    }
    Ok(output.stdout)
}

pub fn clipboard_mime_type(raw_line: &str, bytes: &[u8]) -> Option<&'static str> {
    let preview = raw_line
        .split_once('\t')
        .map(|(_, preview)| preview)
        .unwrap_or(raw_line);
    match parse_item_kind(preview) {
        ClipboardItemKind::Image { mime_type, .. } => Some(mime_type),
        ClipboardItemKind::Text | ClipboardItemKind::Binary => image_mime_type_from_bytes(bytes),
    }
}

fn image_mime_type_from_bytes(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else if bytes.starts_with(b"\xff\xd8\xff") {
        Some("image/jpeg")
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        Some("image/gif")
    } else if bytes.len() >= 12 && bytes.starts_with(b"RIFF") && &bytes[8..12] == b"WEBP" {
        Some("image/webp")
    } else if bytes.starts_with(b"BM") {
        Some("image/bmp")
    } else {
        None
    }
}

fn image_preview_from_bytes(bytes: &[u8]) -> Result<ClipboardImagePreview> {
    let image = image::load_from_memory(bytes).context("解码剪贴板图片预览")?;
    let thumbnail = image.thumbnail(180, 108).to_rgba8();
    let (width, height) = thumbnail.dimensions();
    Ok(ClipboardImagePreview {
        width: width as usize,
        height: height as usize,
        rgba: thumbnail.into_raw(),
    })
}

fn copy_to_clipboard(bytes: &[u8], mime_type: Option<&str>) -> Result<()> {
    let mut command = Command::new("wl-copy");
    if let Some(mime_type) = mime_type {
        command.arg("--type").arg(mime_type);
    }
    let mut child = command
        .stdin(Stdio::piped())
        .spawn()
        .context("运行 wl-copy")?;
    {
        let stdin = child.stdin.as_mut().context("打开 wl-copy stdin")?;
        stdin.write_all(bytes).context("写入 wl-copy")?;
    }
    let status = child.wait().context("等待 wl-copy")?;
    if !status.success() {
        bail!("wl-copy 失败");
    }
    Ok(())
}

fn spawn_wtype_paste(delay_ms: u64) -> Result<()> {
    Command::new("sh")
        .args(wtype_paste_command_args(delay_ms))
        .spawn()
        .context("运行 wtype 自动粘贴")?;
    Ok(())
}

pub fn wtype_paste_command_args(delay_ms: u64) -> Vec<String> {
    vec![
        "-c".to_string(),
        format!(
            "sleep {:.3}; exec wtype -M ctrl -k v -m ctrl",
            delay_ms as f64 / 1000.0
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_clipboard_history_lines_and_keeps_raw_selection() {
        let items = parse_cliphist_list("123\tfirst item\n456\tsecond item\n", 1);

        assert_eq!(items.len(), 1);
        assert_eq!(items[0].raw_line, "123\tfirst item");
        assert_eq!(items[0].preview, "first item");
        assert_eq!(items[0].kind, ClipboardItemKind::Text);
    }

    #[test]
    fn parses_image_history_line_as_previewable_image() {
        let items = parse_cliphist_list("26\t[[ binary data 67 KiB png 851x543 ]]\n", 10);

        assert_eq!(items.len(), 1);
        assert_eq!(items[0].preview, "图片 · PNG · 851x543 · 67 KiB");
        assert_eq!(
            items[0].kind,
            ClipboardItemKind::Image {
                mime_type: "image/png",
                format: "png",
                dimensions: Some((851, 543)),
                size: Some("67 KiB".to_string())
            }
        );
    }

    #[test]
    fn infers_image_mime_type_from_history_or_bytes() {
        assert_eq!(
            clipboard_mime_type("26\t[[ binary data 67 KiB png 851x543 ]]", b"not an image"),
            Some("image/png")
        );
        assert_eq!(
            clipboard_mime_type("1\tunknown", b"\x89PNG\r\n\x1a\nrest"),
            Some("image/png")
        );
    }

    #[test]
    fn wtype_paste_command_waits_before_pressing_ctrl_v() {
        assert_eq!(
            wtype_paste_command_args(350),
            vec!["-c", "sleep 0.350; exec wtype -M ctrl -k v -m ctrl"]
        );
    }
}
