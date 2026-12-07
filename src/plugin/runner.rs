use std::io::{Read, Write};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{bail, Context, Result};
use serde::de::DeserializeOwned;

use crate::platform::plugin_runtime::{spawn_detached_plugin_command, spawn_plugin_command};
use crate::plugin::manifest::{LoadedPlugin, PluginRuntimeMode};
use crate::plugin::protocol::{
    PluginExecuteResponse, PluginPageResponse, PluginQueryResponse, PluginRequest,
};

pub const MAX_PLUGIN_STDOUT_BYTES: u64 = 2 * 1024 * 1024;
pub const MAX_PLUGIN_STDERR_BYTES: u64 = 64 * 1024;
const POLL_INTERVAL: Duration = Duration::from_millis(15);

pub fn run_plugin_query_cancellable<F>(
    plugin: &LoadedPlugin,
    request: &PluginRequest,
    default_timeout_ms: u64,
    is_cancelled: F,
) -> Result<PluginQueryResponse>
where
    F: Fn() -> bool,
{
    run_plugin_json_cancellable(plugin, request, default_timeout_ms, is_cancelled)
}

pub fn run_plugin_execute(
    plugin: &LoadedPlugin,
    request: &PluginRequest,
    default_timeout_ms: u64,
) -> Result<PluginExecuteResponse> {
    if plugin.manifest.runtime.mode == PluginRuntimeMode::ExternalWindow {
        launch_external_window(plugin)?;
        return Ok(PluginExecuteResponse {
            status: Some(format!("已启动 {}", plugin.name())),
            ..Default::default()
        });
    }
    run_plugin_json_cancellable(plugin, request, default_timeout_ms, || false)
}

pub fn run_plugin_page_cancellable<F>(
    plugin: &LoadedPlugin,
    request: &PluginRequest,
    default_timeout_ms: u64,
    is_cancelled: F,
) -> Result<PluginPageResponse>
where
    F: Fn() -> bool,
{
    run_plugin_json_cancellable(plugin, request, default_timeout_ms, is_cancelled)
}

pub fn launch_external_window(plugin: &LoadedPlugin) -> Result<()> {
    let (program, args) = plugin.effective_command_and_args()?;
    spawn_detached_plugin_command(&program, &args, &plugin.root_dir)
}

pub fn run_plugin_json_cancellable<R, F>(
    plugin: &LoadedPlugin,
    request: &PluginRequest,
    default_timeout_ms: u64,
    is_cancelled: F,
) -> Result<R>
where
    R: DeserializeOwned,
    F: Fn() -> bool,
{
    let (program, args) = plugin.effective_command_and_args()?;
    let timeout = Duration::from_millis(plugin.effective_timeout_ms(default_timeout_ms));
    let payload = serde_json::to_vec(request).context("序列化插件请求失败")?;

    let mut child = spawn_plugin_command(&program, &args, &plugin.root_dir)?;
    if let Some(mut stdin) = child.stdin.take() {
        let write_result = stdin
            .write_all(&payload)
            .and_then(|()| stdin.write_all(b"\n"));
        drop(stdin);
        if let Err(err) = write_result {
            if err.kind() != std::io::ErrorKind::BrokenPipe {
                let _ = child.kill();
                let _ = child.wait();
                return Err(err).context("写入插件 stdin 失败");
            }
        }
    }

    let stdout_handle = child
        .stdout
        .take()
        .map(|stdout| thread::spawn(move || read_bounded(stdout, MAX_PLUGIN_STDOUT_BYTES)));
    let stderr_handle = child
        .stderr
        .take()
        .map(|stderr| thread::spawn(move || read_bounded(stderr, MAX_PLUGIN_STDERR_BYTES)));

    let started = Instant::now();
    let status = loop {
        if is_cancelled() {
            let _ = child.kill();
            let _ = child.wait();
            bail!("插件请求已取消");
        }
        if let Some(status) = child.try_wait().context("等待插件执行状态")? {
            break status;
        }
        if started.elapsed() >= timeout {
            let _ = child.kill();
            let _ = child.wait();
            bail!("插件执行超时（>{}ms）", timeout.as_millis());
        }
        thread::sleep(POLL_INTERVAL);
    };

    let (stdout_bytes, stdout_truncated) = match stdout_handle {
        Some(handle) => handle
            .join()
            .unwrap_or_else(|_| Ok((Vec::new(), false)))
            .context("读取插件 stdout 失败")?,
        None => (Vec::new(), false),
    };
    let (stderr_bytes, _) = match stderr_handle {
        Some(handle) => handle
            .join()
            .unwrap_or_else(|_| Ok((Vec::new(), false)))
            .unwrap_or_default(),
        None => (Vec::new(), false),
    };

    let stderr_text = String::from_utf8_lossy(&stderr_bytes).trim().to_string();
    if !stderr_text.is_empty() {
        tracing::warn!(plugin = %plugin.id(), stderr = %stderr_text, "plugin stderr output");
    }

    if !status.success() {
        let last_line = stderr_text
            .lines()
            .rev()
            .find(|line| !line.trim().is_empty())
            .unwrap_or("进程异常退出");
        bail!("插件退出码 {:?}：{last_line}", status.code());
    }
    if stdout_truncated {
        bail!(
            "插件输出超过 {}MB 上限",
            MAX_PLUGIN_STDOUT_BYTES / (1024 * 1024)
        );
    }

    let raw_stdout = String::from_utf8(stdout_bytes).context("插件输出不是合法 UTF-8")?;
    let trimmed = raw_stdout.trim();
    if trimmed.is_empty() {
        bail!("插件未输出任何 JSON 内容");
    }

    serde_json::from_str(trimmed).with_context(|| {
        let preview = trimmed.chars().take(120).collect::<String>();
        format!("解析插件 JSON 失败（输出片段：{preview}）")
    })
}

fn read_bounded(reader: impl Read, max_bytes: u64) -> std::io::Result<(Vec<u8>, bool)> {
    let mut limited = reader.take(max_bytes + 1);
    let mut buf = Vec::new();
    limited.read_to_end(&mut buf)?;
    let truncated = buf.len() as u64 > max_bytes;
    if truncated {
        buf.truncate(max_bytes as usize);
    }
    Ok((buf, truncated))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::fs;
    use tempfile::tempdir;

    use crate::plugin::manifest::PluginManifest;
    use crate::plugin::protocol::{PluginRequestContext, PluginRequestKind};

    fn test_request(root: &std::path::Path, query: &str) -> PluginRequest {
        let mut req = PluginRequest::new(
            PluginRequestKind::Query,
            HashMap::new(),
            PluginRequestContext {
                os: "linux".to_string(),
                plugin_dir: root.display().to_string(),
                data_dir: root.display().to_string(),
                clipboard_text: None,
            },
        );
        req.query = Some(query.to_string());
        req
    }

    #[test]
    fn executes_script_plugin_and_parses_json_response() {
        let dir = tempdir().unwrap();
        let script = dir.path().join("main.sh");
        fs::write(
            &script,
            "#!/bin/sh\ncat >/dev/null\nprintf '{\"items\":[{\"id\":\"1\",\"title\":\"你好\",\"primary_action\":{\"type\":\"copy\",\"text\":\"你好\"}}],\"status\":\"完成\"}'\n",
        )
        .unwrap();

        let manifest = PluginManifest::parse_and_validate(
            r#"
api_version = 1
id = "echo_test"
name = "回显测试"

[runtime]
command = "sh"
args = ["main.sh"]

[capabilities]
search = true
"#,
        )
        .unwrap();
        let plugin = LoadedPlugin::from_manifest(manifest, dir.path().to_path_buf(), true, false);
        let resp =
            run_plugin_query_cancellable(&plugin, &test_request(dir.path(), "hi"), 3000, || false)
                .unwrap();

        assert_eq!(resp.items.len(), 1);
        assert_eq!(resp.items[0].title, "你好");
        assert_eq!(resp.status.as_deref(), Some("完成"));
    }

    #[test]
    fn kills_plugin_when_timeout_expires() {
        let dir = tempdir().unwrap();
        let script = dir.path().join("slow.sh");
        fs::write(&script, "#!/bin/sh\ncat >/dev/null\nsleep 5\n").unwrap();

        let manifest = PluginManifest::parse_and_validate(
            r#"
api_version = 1
id = "slow_test"
name = "超时测试"

[runtime]
command = "sh"
args = ["slow.sh"]
timeout_ms = 500

[capabilities]
search = true
"#,
        )
        .unwrap();
        let plugin = LoadedPlugin::from_manifest(manifest, dir.path().to_path_buf(), true, false);
        let err =
            run_plugin_query_cancellable(&plugin, &test_request(dir.path(), "hi"), 500, || false)
                .unwrap_err();

        assert!(err.to_string().contains("超时"));
    }
}
