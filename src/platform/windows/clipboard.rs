use anyhow::{anyhow, Result};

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
    Binary,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClipboardImagePreview {
    pub width: usize,
    pub height: usize,
    pub rgba: Vec<u8>,
}

pub fn load_history_list(_max_items: usize) -> Result<Vec<ClipboardItem>> {
    Err(anyhow!("Windows clipboard history: not implemented yet"))
}

pub fn load_image_preview(_raw_line: &str) -> Result<Option<ClipboardImagePreview>> {
    Err(anyhow!("Windows clipboard history: not implemented yet"))
}

pub fn load_history(max_items: usize) -> Result<Vec<ClipboardItem>> {
    load_history_list(max_items)
}

pub fn restore_item(_raw_line: &str, _auto_paste: bool) -> Result<()> {
    Err(anyhow!("Windows clipboard history: not implemented yet"))
}

pub fn copy_text(_text: &str) -> Result<()> {
    Err(anyhow!("Windows clipboard: not implemented yet"))
}

pub fn paste_text(_text: &str) -> Result<()> {
    Err(anyhow!("Windows clipboard: not implemented yet"))
}

pub fn read_text() -> Result<Option<String>> {
    Ok(None)
}

pub fn delete_history_item(_raw_line: &str) -> Result<()> {
    Err(anyhow!("Windows clipboard history: not implemented yet"))
}
