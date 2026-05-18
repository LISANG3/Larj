#[test]
fn existing_hyprland_window_is_closed_on_second_trigger() {
    let script = include_str!("../scripts/larj-hypr-popup.sh");

    assert!(script.contains("Larj already visible; closing"));
    assert!(script.contains("hyprctl dispatch closewindow \"address:$addr\""));
}

#[test]
fn launch_uses_hyprland_inline_rules_before_window_maps() {
    let script = include_str!("../scripts/larj-hypr-popup.sh");

    assert!(script.contains("hyprctl dispatch exec"));
    assert!(script.contains("[float; size $width $height; move $pos_x $pos_y]"));
    assert!(script.contains("cd \\\"$APP_DIR\\\" && env WINIT_UNIX_BACKEND="));
    assert!(script.contains("launching Larj with pre-map rules"));
    assert!(script.contains("LARJ_SKIP_STARTUP_PLACEMENT=1"));
}

#[test]
fn hyprland_script_uses_launcher_layout_instead_of_window_size_settings() {
    let script = include_str!("../scripts/larj-hypr-popup.sh");

    assert!(script.contains("read_launcher_layout"));
    assert!(script.contains("launcher_window_size"));
    assert!(!script.contains("read_window_size"));
    assert!(!script.contains("/^width[[:space:]]*="));
    assert!(!script.contains("/^height[[:space:]]*="));
}

#[test]
fn hyprland_launch_temporarily_disables_focus_follows_mouse() {
    let script = include_str!("../scripts/larj-hypr-popup.sh");

    assert!(script.contains("read_follow_mouse"));
    assert!(script.contains("hyprctl keyword input:follow_mouse 0"));
    assert!(script.contains("LARJ_CLOSE_ON_FOCUS_LOSS=1"));
    assert!(script.contains("restore_follow_mouse_when_gone"));
}
