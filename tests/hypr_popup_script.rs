#[test]
fn hyprland_script_delegates_to_larj_trigger_toggle() {
    let script = include_str!("../scripts/larj-hypr-popup.sh");

    assert!(script.contains("larj-trigger"));
    assert!(script.contains("toggle"));
    assert!(script.contains("target/release/larj-trigger"));
    assert!(script.contains("target/debug/larj-trigger"));
    assert!(script.contains("-nt"));
}

#[test]
fn hyprland_script_starts_daemon_when_ipc_is_unavailable() {
    let script = include_str!("../scripts/larj-hypr-popup.sh");

    assert!(script.contains("ensure_daemon"));
    assert!(script.contains("wait_for_daemon"));
    assert!(script.contains("\"$TRIGGER\""));
    assert!(script.contains("toggle"));
    assert!(script.contains("&"));
}

#[test]
fn hyprland_script_detaches_started_daemon() {
    let script = include_str!("../scripts/larj-hypr-popup.sh");

    assert!(script.contains("setsid"));
    assert!(script.contains("nohup"));
    assert!(script.contains("disown"));
}

#[test]
fn hyprland_script_runs_from_project_directory() {
    let script = include_str!("../scripts/larj-hypr-popup.sh");

    assert!(script.contains("cd \"$APP_DIR\""));
}

#[test]
fn hyprland_script_no_longer_contains_hyprctl_window_logic() {
    let script = include_str!("../scripts/larj-hypr-popup.sh");

    assert!(!script.contains("hyprctl"));
    assert!(!script.contains("LARJ_CLOSE_ON_FOCUS_LOSS"));
    assert!(!script.contains("WINIT_UNIX_BACKEND"));
}
