use std::collections::HashMap;
use std::process::Command;

use larj_rust::config::PluginSettings;
use larj_rust::plugin::{
    create_script_plugin, run_plugin_execute, run_plugin_page_cancellable,
    run_plugin_query_cancellable, NewPluginSpec, PageBlock, PluginAction, PluginRegistry,
    PluginRequestKind, PluginTemplate,
};
use tempfile::tempdir;

#[test]
fn scaffolded_page_python_plugin_handles_query_render_and_page_events() {
    let dir = tempdir().unwrap();
    create_script_plugin(
        dir.path(),
        &NewPluginSpec {
            id: "text_helper".to_string(),
            name: "文本助手".to_string(),
            description: "交互页面集成测试".to_string(),
            keywords: vec!["th".to_string()],
            template: PluginTemplate::PagePython,
            enable_search: true,
            enable_page: true,
            enable_action: false,
            keep_open_on_blur: true,
            custom_script: None,
        },
    )
    .unwrap();

    let settings = PluginSettings {
        enabled: true,
        dirs: vec![dir.path().display().to_string()],
        disabled: Vec::new(),
        pinned: vec!["text_helper".to_string()],
        default_timeout_ms: 5000,
    };
    let registry = PluginRegistry::load(&settings);
    let plugin = registry.find_by_id("text_helper").unwrap();

    // 1. Search keyword query
    let mut query_req = registry
        .build_request(plugin, PluginRequestKind::Query)
        .unwrap();
    query_req.query = Some("hello".to_string());
    query_req.keyword = Some("th".to_string());
    let query_resp =
        run_plugin_query_cancellable(plugin, &query_req, settings.default_timeout_ms, || false)
            .unwrap();
    assert_eq!(query_resp.items.len(), 1);
    assert!(matches!(
        query_resp.items[0].primary_action,
        PluginAction::OpenPage { .. }
    ));

    // 2. Render interactive page
    let mut render_req = registry
        .build_request(plugin, PluginRequestKind::RenderPage)
        .unwrap();
    render_req.payload = Some(serde_json::json!({ "text": "abc" }));
    let page =
        run_plugin_page_cancellable(plugin, &render_req, settings.default_timeout_ms, || false)
            .unwrap();
    assert_eq!(page.title.as_deref(), Some("文本助手"));
    assert!(!page.blocks.is_empty());

    // 3. Dispatch page_event (reverse)
    let mut event_req = registry
        .build_request(plugin, PluginRequestKind::PageEvent)
        .unwrap();
    event_req.event_id = Some("run".to_string());
    event_req.form_values = HashMap::from([
        ("input".to_string(), serde_json::json!("larj")),
        ("mode".to_string(), serde_json::json!("reverse")),
    ]);
    let updated =
        run_plugin_page_cancellable(plugin, &event_req, settings.default_timeout_ms, || false)
            .unwrap();
    let has_reversed_output = updated
        .blocks
        .iter()
        .any(|block| matches!(block, PageBlock::Output { text, .. } if text == "jral"));
    assert!(has_reversed_output);
}

#[test]
fn scaffolded_action_shell_plugin_executes_and_returns_copy_action() {
    let dir = tempdir().unwrap();
    create_script_plugin(
        dir.path(),
        &NewPluginSpec {
            id: "now_action".to_string(),
            name: "当前时间".to_string(),
            description: "复制当前时间".to_string(),
            keywords: vec!["now".to_string()],
            template: PluginTemplate::ActionShell,
            enable_search: false,
            enable_page: false,
            enable_action: true,
            keep_open_on_blur: false,
            custom_script: None,
        },
    )
    .unwrap();

    let settings = PluginSettings {
        enabled: true,
        dirs: vec![dir.path().display().to_string()],
        disabled: Vec::new(),
        pinned: Vec::new(),
        default_timeout_ms: 5000,
    };
    let registry = PluginRegistry::load(&settings);
    let plugin = registry.find_by_id("now_action").unwrap();

    let req = registry
        .build_request(plugin, PluginRequestKind::Execute)
        .unwrap();
    let resp = run_plugin_execute(plugin, &req, settings.default_timeout_ms).unwrap();
    let actions = resp.collected_actions();
    assert_eq!(actions.len(), 1);
    assert!(matches!(actions[0], PluginAction::Copy { .. }));
}

#[test]
fn cli_plugin_init_list_and_test_work_end_to_end() {
    let workspace = tempdir().unwrap();
    let bin = env!("CARGO_BIN_EXE_larj-rust");

    let init = Command::new(bin)
        .current_dir(workspace.path())
        .args([
            "plugin",
            "init",
            "cli_demo",
            "--template",
            "search-python",
            "--name",
            "CLI 示例",
            "--keyword",
            "cd",
        ])
        .output()
        .unwrap();
    assert!(
        init.status.success(),
        "plugin init failed: {}",
        String::from_utf8_lossy(&init.stderr)
    );

    let list = Command::new(bin)
        .current_dir(workspace.path())
        .args(["plugin", "list"])
        .output()
        .unwrap();
    assert!(list.status.success());
    let list_stdout = String::from_utf8_lossy(&list.stdout);
    assert!(list_stdout.contains("cli_demo"));
    assert!(list_stdout.contains("CLI 示例"));

    let test = Command::new(bin)
        .current_dir(workspace.path())
        .args(["plugin", "test", "cli_demo", "hello"])
        .output()
        .unwrap();
    assert!(
        test.status.success(),
        "plugin test failed: {}",
        String::from_utf8_lossy(&test.stderr)
    );
    let test_stdout = String::from_utf8_lossy(&test.stdout);
    assert!(test_stdout.contains("HELLO"));
}
