use larj_rust::desktop_entry::{clean_exec, parse_desktop_entry};

#[test]
fn parses_visible_application_entry() {
    let raw = "[Desktop Entry]\nType=Application\nName=Files\nExec=nautilus --new-window %U\nIcon=org.gnome.Nautilus\n";
    let entry = parse_desktop_entry(raw).unwrap().unwrap();
    assert_eq!(entry.name, "Files");
    assert_eq!(entry.exec, "nautilus --new-window");
    assert_eq!(entry.icon.as_deref(), Some("org.gnome.Nautilus"));
}

#[test]
fn skips_hidden_or_no_display_entries() {
    let hidden = "[Desktop Entry]\nType=Application\nName=Hidden\nExec=hidden\nNoDisplay=true\n";
    assert!(parse_desktop_entry(hidden).unwrap().is_none());
}

#[test]
fn removes_common_exec_field_codes() {
    assert_eq!(clean_exec("app %f %F %u %U %i %c %k"), "app");
}
