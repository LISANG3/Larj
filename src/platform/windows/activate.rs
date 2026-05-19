#[cfg(not(windows))]
use anyhow::anyhow;
use anyhow::Result;
#[cfg(windows)]
use windows::Win32::{
    Foundation::{BOOL, HWND, LPARAM},
    UI::WindowsAndMessaging::{
        EnumWindows, GetWindowTextLengthW, GetWindowTextW, IsWindowVisible, SetForegroundWindow,
    },
};

pub fn activate_existing(window_title_substr: &str) -> Result<bool> {
    activate_existing_impl(window_title_substr)
}

#[cfg(windows)]
fn activate_existing_impl(window_title_substr: &str) -> Result<bool> {
    let needle = window_title_substr.trim().to_lowercase();
    if needle.is_empty() {
        return Ok(false);
    }

    let mut search = WindowSearch {
        needle,
        found: HWND(0),
    };
    unsafe {
        EnumWindows(
            Some(enum_window_proc),
            LPARAM((&mut search as *mut WindowSearch) as isize),
        );
        if search.found.0 != 0 {
            SetForegroundWindow(search.found);
            return Ok(true);
        }
    }
    Ok(false)
}

#[cfg(not(windows))]
fn activate_existing_impl(_window_title_substr: &str) -> Result<bool> {
    Err(anyhow!("Windows activation is only available on Windows"))
}

#[cfg(windows)]
struct WindowSearch {
    needle: String,
    found: HWND,
}

#[cfg(windows)]
unsafe extern "system" fn enum_window_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
    if !IsWindowVisible(hwnd).as_bool() {
        return BOOL(1);
    }

    let search = &mut *(lparam.0 as *mut WindowSearch);
    let title_len = GetWindowTextLengthW(hwnd);
    if title_len <= 0 {
        return BOOL(1);
    }

    let mut buffer = vec![0u16; title_len as usize + 1];
    let copied = GetWindowTextW(hwnd, &mut buffer);
    if copied <= 0 {
        return BOOL(1);
    }

    let title = String::from_utf16_lossy(&buffer[..copied as usize]).to_lowercase();
    if title.contains(&search.needle) {
        search.found = hwnd;
        return BOOL(0);
    }

    BOOL(1)
}
