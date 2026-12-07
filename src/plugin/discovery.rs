use std::collections::HashSet;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};

use crate::config::PluginSettings;
use crate::platform::plugin_runtime::{
    make_script_executable, python_command_name, shell_script_runtime,
};
use crate::plugin::manifest::{
    validate_plugin_id, LoadedPlugin, PluginCapabilities, PluginManifest, PluginPermissions,
    PluginRuntimeConfig, PluginRuntimeMode, PluginTrigger, PLUGIN_API_VERSION,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginLoadError {
    pub path: PathBuf,
    pub message: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PluginDiscoveryResult {
    pub plugins: Vec<LoadedPlugin>,
    pub errors: Vec<PluginLoadError>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum PluginTemplate {
    #[default]
    SearchPython,
    PagePython,
    ActionShell,
    SearchShell,
}

impl PluginTemplate {
    pub const ALL: [Self; 4] = [
        Self::SearchPython,
        Self::PagePython,
        Self::ActionShell,
        Self::SearchShell,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::SearchPython => "搜索扩展 (Python)",
            Self::PagePython => "交互页面 (Python)",
            Self::ActionShell => "快捷动作 (Shell)",
            Self::SearchShell => "搜索扩展 (Shell)",
        }
    }

    pub fn cli_name(self) -> &'static str {
        match self {
            Self::SearchPython => "search-python",
            Self::PagePython => "page-python",
            Self::ActionShell => "action-shell",
            Self::SearchShell => "search-shell",
        }
    }

    pub fn parse_cli(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "search-python" | "search_python" | "python" => Some(Self::SearchPython),
            "page-python" | "page_python" | "page" => Some(Self::PagePython),
            "action-shell" | "action_shell" | "action" => Some(Self::ActionShell),
            "search-shell" | "search_shell" | "shell" => Some(Self::SearchShell),
            _ => None,
        }
    }

    pub fn default_capabilities(self) -> (bool, bool, bool) {
        // (search, page, action)
        match self {
            Self::SearchPython | Self::SearchShell => (true, false, false),
            Self::PagePython => (true, true, false),
            Self::ActionShell => (false, false, true),
        }
    }

    pub fn script_file_name(self) -> &'static str {
        match self {
            Self::SearchPython | Self::PagePython => "main.py",
            Self::ActionShell | Self::SearchShell => shell_script_runtime().2,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewPluginSpec {
    pub id: String,
    pub name: String,
    pub description: String,
    pub keywords: Vec<String>,
    pub template: PluginTemplate,
    pub enable_search: bool,
    pub enable_page: bool,
    pub enable_action: bool,
    pub keep_open_on_blur: bool,
    pub custom_script: Option<String>,
}

pub fn resolve_plugin_dirs(raw_dirs: &[String]) -> Vec<PathBuf> {
    let home = env::var_os("HOME")
        .or_else(|| env::var_os("USERPROFILE"))
        .map(PathBuf::from);
    raw_dirs
        .iter()
        .map(|entry| entry.trim())
        .filter(|entry| !entry.is_empty())
        .map(|entry| expand_tilde(entry, home.as_deref()))
        .collect()
}

pub fn primary_plugins_dir(settings: &PluginSettings) -> PathBuf {
    resolve_plugin_dirs(&settings.dirs)
        .into_iter()
        .next()
        .unwrap_or_else(|| PathBuf::from("plugins"))
}

pub fn discover_plugins(settings: &PluginSettings) -> PluginDiscoveryResult {
    let dirs = resolve_plugin_dirs(&settings.dirs);
    discover_plugins_in_dirs(&dirs, &settings.disabled, &settings.pinned)
}

pub fn discover_plugins_in_dirs(
    dirs: &[PathBuf],
    disabled: &[String],
    pinned: &[String],
) -> PluginDiscoveryResult {
    let disabled_set: HashSet<&str> = disabled.iter().map(String::as_str).collect();
    let pinned_set: HashSet<&str> = pinned.iter().map(String::as_str).collect();
    let mut seen_ids = HashSet::new();
    let mut plugins = Vec::new();
    let mut errors = Vec::new();

    for base in dirs {
        if !base.is_dir() {
            continue;
        }
        let entries = match fs::read_dir(base) {
            Ok(entries) => entries,
            Err(err) => {
                errors.push(PluginLoadError {
                    path: base.clone(),
                    message: format!("读取目录失败：{err}"),
                });
                continue;
            }
        };

        let mut child_dirs: Vec<PathBuf> = entries
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| path.is_dir())
            .collect();
        child_dirs.sort();

        for plugin_dir in child_dirs {
            let manifest_path = plugin_dir.join("plugin.toml");
            if !manifest_path.is_file() {
                continue;
            }
            match PluginManifest::load_from_file(&manifest_path) {
                Ok(manifest) => {
                    if !seen_ids.insert(manifest.id.clone()) {
                        errors.push(PluginLoadError {
                            path: manifest_path,
                            message: format!("重复的插件 ID：{}", manifest.id),
                        });
                        continue;
                    }
                    let enabled = !disabled_set.contains(manifest.id.as_str());
                    let is_pinned = pinned_set.contains(manifest.id.as_str());
                    plugins.push(LoadedPlugin::from_manifest(
                        manifest, plugin_dir, enabled, is_pinned,
                    ));
                }
                Err(err) => {
                    errors.push(PluginLoadError {
                        path: manifest_path,
                        message: format!("{err:#}"),
                    });
                }
            }
        }
    }

    plugins.sort_by(|left, right| {
        left.manifest
            .name
            .to_lowercase()
            .cmp(&right.manifest.name.to_lowercase())
            .then_with(|| left.manifest.id.cmp(&right.manifest.id))
    });

    PluginDiscoveryResult { plugins, errors }
}

pub fn suggest_plugin_id(name: &str) -> String {
    let mut out = String::new();
    let mut last_sep = false;
    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            last_sep = false;
        } else if !out.is_empty() && !last_sep {
            out.push('_');
            last_sep = true;
        }
    }
    let trimmed = out.trim_matches('_').to_string();
    if trimmed.is_empty() {
        "custom_plugin".to_string()
    } else {
        trimmed.chars().take(32).collect()
    }
}

pub fn default_script_for_template(template: PluginTemplate, name: &str, keyword: &str) -> String {
    let safe_name = name.trim();
    let display_name = if safe_name.is_empty() {
        "自定义插件"
    } else {
        safe_name
    };
    let kw = if keyword.trim().is_empty() {
        "demo"
    } else {
        keyword.trim()
    };

    match template {
        PluginTemplate::SearchPython => format!(
            r#"#!/usr/bin/env python3
import json
import sys


def handle_query(req: dict) -> dict:
    query = (req.get("query") or "").strip()
    if not query:
        return {{
            "items": [
                {{
                    "id": "hint",
                    "title": "输入内容以使用 {display_name}",
                    "subtitle": "示例：{kw} hello world",
                    "badge": "提示",
                    "primary_action": {{"type": "none"}},
                }}
            ],
            "status": "等待输入",
        }}

    upper = query.upper()
    return {{
        "items": [
            {{
                "id": "upper",
                "title": upper,
                "subtitle": "回车复制大写文本",
                "badge": "大写",
                "primary_action": {{"type": "copy", "text": upper, "close_panel": True}},
                "secondary_actions": [
                    {{"id": "paste", "label": "复制并粘贴", "type": "paste", "text": upper}}
                ],
            }},
            {{
                "id": "length",
                "title": f"字符数：{{len(query)}}",
                "subtitle": f"原文：{{query}}",
                "badge": "统计",
                "primary_action": {{"type": "copy", "text": str(len(query)), "close_panel": True}},
            }},
        ],
        "status": f"{display_name} · 2 个结果",
    }}


def main() -> None:
    req = json.loads(sys.stdin.read() or "{{}}")
    kind = req.get("type", "query")
    if kind == "query":
        resp = handle_query(req)
    else:
        resp = {{"status": "已执行 {display_name}"}}
    print(json.dumps(resp, ensure_ascii=False))


if __name__ == "__main__":
    main()
"#
        ),
        PluginTemplate::PagePython => format!(
            r#"#!/usr/bin/env python3
import json
import sys


def build_page(text: str = "", mode: str = "upper", result: str = "", status: str = "就绪") -> dict:
    return {{
        "title": "{display_name}",
        "subtitle": "自定义交互式插件页面",
        "status": status,
        "blocks": [
            {{
                "type": "row",
                "children": [
                    {{
                        "type": "select",
                        "id": "mode",
                        "label": "处理方式",
                        "value": mode,
                        "options": [
                            ["upper", "全部大写"],
                            ["lower", "全部小写"],
                            ["reverse", "反转文本"],
                        ],
                    }}
                ],
            }},
            {{
                "type": "textarea",
                "id": "input",
                "label": "输入内容",
                "placeholder": "在此输入要处理的文本...",
                "value": text,
                "rows": 4,
            }},
            {{
                "type": "row",
                "children": [
                    {{"type": "button", "id": "run", "label": "立即执行", "style": "primary"}},
                    {{"type": "button", "id": "clear", "label": "清空", "style": "secondary"}},
                ],
            }},
            {{
                "type": "output",
                "id": "result",
                "label": "输出结果",
                "text": result or "点击“立即执行”查看结果",
                "copyable": True,
                "monospace": False,
            }},
        ],
    }}


def transform(text: str, mode: str) -> str:
    if mode == "lower":
        return text.lower()
    if mode == "reverse":
        return text[::-1]
    return text.upper()


def main() -> None:
    req = json.loads(sys.stdin.read() or "{{}}")
    kind = req.get("type", "render_page")
    if kind == "query":
        q = (req.get("query") or "").strip()
        resp = {{
            "items": [
                {{
                    "id": "open-page",
                    "title": f"在 {display_name} 中打开",
                    "subtitle": q or "打开交互页面",
                    "badge": "页面",
                    "primary_action": {{"type": "open_page", "payload": {{"text": q}}}},
                }}
            ]
        }}
    elif kind == "render_page":
        payload = req.get("payload") or {{}}
        init_text = payload.get("text", "") if isinstance(payload, dict) else ""
        resp = build_page(text=init_text, result=transform(init_text, "upper") if init_text else "")
    elif kind == "page_event":
        event_id = req.get("event_id")
        form = req.get("form_values") or {{}}
        text = str(form.get("input", ""))
        mode = str(form.get("mode", "upper"))
        if event_id == "clear":
            resp = build_page(text="", mode=mode, result="", status="已清空")
        else:
            out = transform(text, mode)
            resp = build_page(text=text, mode=mode, result=out, status="处理完成")
    else:
        resp = {{"status": "就绪"}}
    print(json.dumps(resp, ensure_ascii=False))


if __name__ == "__main__":
    main()
"#
        ),
        PluginTemplate::ActionShell => {
            if shell_script_runtime().2.ends_with(".ps1") {
                format!(
                    r#"$raw = [Console]::In.ReadToEnd()
$now = Get-Date -Format "yyyy-MM-dd HH:mm:ss"
$resp = @{{
  status = "{display_name} 已执行"
  action = @{{
    type = "copy"
    text = $now
    close_panel = $true
  }}
}} | ConvertTo-Json -Depth 4 -Compress
Write-Output $resp
"#
                )
            } else {
                format!(
                    r#"#!/bin/sh
# 读取请求（防止管道提前断开）
cat >/dev/null

# 在此处编写你自己的命令逻辑
RESULT="$(date '+%Y-%m-%d %H:%M:%S')"

printf '{{"status":"{display_name} 已执行","action":{{"type":"copy","text":"%s","close_panel":true}}}}\n' "$RESULT"
"#
                )
            }
        }
        PluginTemplate::SearchShell => {
            if shell_script_runtime().2.ends_with(".ps1") {
                format!(
                    r#"$req = ([Console]::In.ReadToEnd()) | ConvertFrom-Json
$q = if ($req.query) {{ $req.query }} else {{ "" }}
$now = Get-Date -Format "yyyy-MM-dd HH:mm:ss"
$resp = @{{
  items = @(
    @{{
      id = "now"
      title = "$now"
      subtitle = "{display_name} · 查询：$q"
      badge = "SH"
      primary_action = @{{ type = "copy"; text = "$now"; close_panel = $true }}
    }}
  )
  status = "完成"
}} | ConvertTo-Json -Depth 5 -Compress
Write-Output $resp
"#
                )
            } else {
                format!(
                    r#"#!/bin/sh
cat >/dev/null
NOW="$(date '+%Y-%m-%d %H:%M:%S')"
printf '{{"items":[{{"id":"now","title":"%s","subtitle":"{display_name} · 回车复制当前时间","badge":"SH","primary_action":{{"type":"copy","text":"%s","close_panel":true}}}}],"status":"完成"}}\n' "$NOW" "$NOW"
"#
                )
            }
        }
    }
}

pub fn create_script_plugin(target_root: &Path, spec: &NewPluginSpec) -> Result<LoadedPlugin> {
    validate_plugin_id(&spec.id)?;
    let name = spec.name.trim();
    if name.is_empty() {
        bail!("插件名称不能为空");
    }

    let plugin_dir = target_root.join(&spec.id);
    if plugin_dir.exists() {
        bail!("插件目录已存在：{}", plugin_dir.display());
    }

    let (command, args, script_name) = match spec.template {
        PluginTemplate::SearchPython | PluginTemplate::PagePython => (
            python_command_name().to_string(),
            vec!["main.py".to_string()],
            "main.py",
        ),
        PluginTemplate::ActionShell | PluginTemplate::SearchShell => {
            let (cmd, cmd_args, file_name) = shell_script_runtime();
            (
                cmd.to_string(),
                cmd_args.into_iter().map(ToOwned::to_owned).collect(),
                file_name,
            )
        }
    };

    let (linux_command, windows_command) = match spec.template {
        PluginTemplate::SearchPython | PluginTemplate::PagePython => {
            (Some("python3".to_string()), Some("python".to_string()))
        }
        PluginTemplate::ActionShell | PluginTemplate::SearchShell => (None, None),
    };

    let mut manifest = PluginManifest {
        api_version: PLUGIN_API_VERSION,
        id: spec.id.clone(),
        name: name.to_string(),
        version: "0.1.0".to_string(),
        author: "User".to_string(),
        description: if spec.description.trim().is_empty() {
            format!("{} 插件", name)
        } else {
            spec.description.trim().to_string()
        },
        icon: None,
        runtime: PluginRuntimeConfig {
            command,
            args,
            linux_command,
            linux_args: None,
            windows_command,
            windows_args: None,
            mode: PluginRuntimeMode::Oneshot,
            timeout_ms: Some(5000),
        },
        capabilities: PluginCapabilities {
            search: spec.enable_search,
            page: spec.enable_page,
            tile: true,
            action: spec.enable_action,
            keep_open_on_blur: spec.keep_open_on_blur,
        },
        trigger: PluginTrigger {
            keywords: spec.keywords.clone(),
            global_search: false,
            debounce_ms: Some(200),
            placeholder: Some(format!("输入内容使用 {name}...")),
        },
        permissions: PluginPermissions {
            clipboard_read: false,
            clipboard_write: true,
            open_path: false,
            launch_exec: false,
        },
        settings: Vec::new(),
    };
    manifest.normalize_and_validate()?;

    let script_content = spec
        .custom_script
        .as_deref()
        .filter(|text| !text.trim().is_empty())
        .map(ToOwned::to_owned)
        .unwrap_or_else(|| {
            let kw = manifest
                .trigger
                .keywords
                .first()
                .map(String::as_str)
                .unwrap_or(&manifest.id);
            default_script_for_template(spec.template, &manifest.name, kw)
        });

    fs::create_dir_all(&plugin_dir)
        .with_context(|| format!("创建插件目录 {}", plugin_dir.display()))?;
    let manifest_toml = toml::to_string_pretty(&manifest).context("序列化插件清单")?;
    fs::write(plugin_dir.join("plugin.toml"), manifest_toml).context("写入 plugin.toml")?;

    let script_path = plugin_dir.join(script_name);
    fs::write(&script_path, script_content).context("写入插件脚本")?;
    let _ = make_script_executable(&script_path);

    Ok(LoadedPlugin::from_manifest(
        manifest, plugin_dir, true, false,
    ))
}

pub fn import_plugin_dir(source_dir: &Path, target_root: &Path) -> Result<LoadedPlugin> {
    if !source_dir.is_dir() {
        bail!("源路径不是目录：{}", source_dir.display());
    }
    let manifest_path = source_dir.join("plugin.toml");
    if !manifest_path.is_file() {
        bail!("目录中缺少 plugin.toml：{}", source_dir.display());
    }
    let manifest = PluginManifest::load_from_file(&manifest_path)?;
    let dest_dir = target_root.join(&manifest.id);
    if dest_dir.exists() {
        bail!("插件 '{}' 已存在（{}）", manifest.id, dest_dir.display());
    }

    fs::create_dir_all(target_root)
        .with_context(|| format!("创建插件根目录 {}", target_root.display()))?;
    copy_dir_recursive(source_dir, &dest_dir)?;

    Ok(LoadedPlugin::from_manifest(manifest, dest_dir, true, false))
}

pub fn delete_plugin_dir(plugin: &LoadedPlugin, managed_dirs: &[PathBuf]) -> Result<()> {
    let canonical_plugin = fs::canonicalize(&plugin.root_dir)
        .with_context(|| format!("定位插件目录 {}", plugin.root_dir.display()))?;
    let allowed = managed_dirs.iter().any(|dir| {
        fs::canonicalize(dir)
            .map(|canonical_root| canonical_plugin.starts_with(&canonical_root))
            .unwrap_or(false)
    });
    if !allowed {
        bail!("只能删除位于已配置插件目录中的插件");
    }
    fs::remove_dir_all(&canonical_plugin)
        .with_context(|| format!("删除插件目录 {}", canonical_plugin.display()))
}

fn copy_dir_recursive(source: &Path, dest: &Path) -> Result<()> {
    fs::create_dir_all(dest).with_context(|| format!("创建目录 {}", dest.display()))?;
    for entry in fs::read_dir(source).with_context(|| format!("读取目录 {}", source.display()))?
    {
        let entry = entry?;
        let file_type = entry.file_type()?;
        if file_type.is_symlink() {
            continue;
        }
        let src_path = entry.path();
        let dst_path = dest.join(entry.file_name());
        if file_type.is_dir() {
            copy_dir_recursive(&src_path, &dst_path)?;
        } else if file_type.is_file() {
            fs::copy(&src_path, &dst_path)
                .with_context(|| format!("复制文件 {}", src_path.display()))?;
            if let Some(ext) = dst_path.extension().and_then(|e| e.to_str()) {
                if matches!(ext, "sh" | "py") {
                    let _ = make_script_executable(&dst_path);
                }
            }
        }
    }
    Ok(())
}

fn expand_tilde(raw: &str, home: Option<&Path>) -> PathBuf {
    let Some(home) = home else {
        return PathBuf::from(raw);
    };
    if raw == "~" {
        return home.to_path_buf();
    }
    if let Some(rest) = raw.strip_prefix("~/").or_else(|| raw.strip_prefix("~\\")) {
        return home.join(rest);
    }
    PathBuf::from(raw)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn scaffolds_discovers_and_deletes_custom_script_plugin() {
        let dir = tempdir().unwrap();
        let spec = NewPluginSpec {
            id: "my_demo".to_string(),
            name: "我的脚本".to_string(),
            description: "测试脚手架".to_string(),
            keywords: vec!["md".to_string()],
            template: PluginTemplate::SearchShell,
            enable_search: true,
            enable_page: false,
            enable_action: false,
            keep_open_on_blur: false,
            custom_script: None,
        };

        let created = create_script_plugin(dir.path(), &spec).unwrap();
        assert_eq!(created.id(), "my_demo");
        assert!(created.root_dir.join("plugin.toml").is_file());

        let discovered = discover_plugins_in_dirs(&[dir.path().to_path_buf()], &[], &[]);
        assert!(discovered.errors.is_empty());
        assert_eq!(discovered.plugins.len(), 1);
        assert_eq!(discovered.plugins[0].id(), "my_demo");

        delete_plugin_dir(&discovered.plugins[0], &[dir.path().to_path_buf()]).unwrap();
        assert!(!created.root_dir.exists());
    }

    #[test]
    fn imports_external_plugin_directory_and_reports_invalid_manifests() {
        let src_parent = tempdir().unwrap();
        let src_plugin = src_parent.path().join("ext_tool");
        fs::create_dir_all(&src_plugin).unwrap();
        fs::write(
            src_plugin.join("plugin.toml"),
            r#"
api_version = 1
id = "ext_tool"
name = "外部工具"

[runtime]
command = "sh"
args = ["run.sh"]
"#,
        )
        .unwrap();
        fs::write(src_plugin.join("run.sh"), "#!/bin/sh\necho '{}'\n").unwrap();

        let target_root = tempdir().unwrap();
        let imported = import_plugin_dir(&src_plugin, target_root.path()).unwrap();
        assert_eq!(imported.id(), "ext_tool");
        assert!(target_root.path().join("ext_tool/run.sh").is_file());

        // Broken manifest produces load error without dropping valid plugins.
        let broken_dir = target_root.path().join("broken");
        fs::create_dir_all(&broken_dir).unwrap();
        fs::write(broken_dir.join("plugin.toml"), "not valid toml = [").unwrap();

        let discovered = discover_plugins_in_dirs(&[target_root.path().to_path_buf()], &[], &[]);
        assert_eq!(discovered.plugins.len(), 1);
        assert_eq!(discovered.errors.len(), 1);
    }

    #[test]
    fn suggests_clean_ascii_plugin_ids() {
        assert_eq!(suggest_plugin_id("Quick Calc!"), "quick_calc");
        assert_eq!(suggest_plugin_id("中文工具"), "custom_plugin");
    }
}
