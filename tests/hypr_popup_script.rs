#[test]
fn hyprland_script_delegates_to_larj_trigger_toggle() {
    let script = include_str!("../scripts/larj-hypr-popup.sh");

    assert!(script.contains("larj-trigger"));
    assert!(script.contains("toggle"));
    assert!(script.contains("target/release/larj-trigger"));
    assert!(script.contains("target/debug/larj-trigger"));
}

#[test]
fn hyprland_script_no_longer_contains_hyprctl_window_logic() {
    let script = include_str!("../scripts/larj-hypr-popup.sh");

    assert!(!script.contains("hyprctl"));
    assert!(!script.contains("LARJ_CLOSE_ON_FOCUS_LOSS"));
    assert!(!script.contains("WINIT_UNIX_BACKEND"));
}
