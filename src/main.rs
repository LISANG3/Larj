use std::{env, ffi::OsString, fs, path::Path};

use anyhow::{bail, Result};

fn main() -> Result<()> {
    let args = env::args_os().skip(1).collect::<Vec<_>>();
    if !args.is_empty() {
        return run_command(&args);
    }

    fs::create_dir_all("logs")?;
    let log_file = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open("logs/larj-rust.log")?;

    tracing_subscriber::fmt()
        .with_env_filter("larj_rust=info,warn")
        .with_target(false)
        .with_writer(move || {
            log_file
                .try_clone()
                .expect("clone larj-rust log file handle")
        })
        .init();

    let result = larj_rust::ui::run();
    let _ = larj_rust::platform::trigger::ipc_send(larj_rust::ipc::Command::PanelExiting {
        pid: std::process::id(),
    });
    result
}

fn run_command(args: &[OsString]) -> Result<()> {
    let args = args_as_str(args);
    match args.as_slice() {
        ["import", "--from", from] => {
            let imported = larj_rust::config_import::import_from(Path::new(from))?;
            larj_rust::config::save_settings(
                &larj_rust::config::default_settings_path(),
                &imported,
            )?;
            Ok(())
        }
        ["plugin", rest @ ..] => run_plugin_cli(rest),
        _ => bail!(
            "usage:\n  larj-rust import --from <path>\n  larj-rust plugin list\n  larj-rust plugin init <id> [--template search-python|page-python|action-shell|search-shell] [--name <name>] [--keyword <kw>]\n  larj-rust plugin test <id> [query]"
        ),
    }
}

fn run_plugin_cli(args: &[&str]) -> Result<()> {
    use larj_rust::config::{default_settings_path, load_settings};
    use larj_rust::plugin::{
        create_script_plugin, primary_plugins_dir, run_plugin_execute, run_plugin_page_cancellable,
        run_plugin_query_cancellable, NewPluginSpec, PluginRegistry, PluginRequestKind,
        PluginTemplate,
    };

    let settings = load_settings(&default_settings_path()).unwrap_or_default();
    match args {
        ["list"] => {
            let registry = PluginRegistry::load(&settings.plugins);
            if registry.plugins.is_empty() {
                println!("未发现插件（目录：{}）", settings.plugins.dirs.join(", "));
            } else {
                for plugin in &registry.plugins {
                    let status = if plugin.enabled { "启用" } else { "禁用" };
                    let pinned = if plugin.pinned { " [已固定]" } else { "" };
                    let caps = plugin.manifest.capability_labels().join("/");
                    let kws = if plugin.manifest.trigger.keywords.is_empty() {
                        "-".to_string()
                    } else {
                        plugin.manifest.trigger.keywords.join(", ")
                    };
                    println!(
                        "{}\t{}\tv{}\t{}{}\t能力:{}\t关键词:{}\t路径:{}",
                        plugin.id(),
                        plugin.name(),
                        plugin.manifest.version,
                        status,
                        pinned,
                        caps,
                        kws,
                        plugin.root_dir.display()
                    );
                }
            }
            for err in &registry.load_errors {
                eprintln!("加载错误 {}: {}", err.path.display(), err.message);
            }
            Ok(())
        }
        ["init", id, rest @ ..] => {
            let mut template = PluginTemplate::SearchPython;
            let mut name = (*id).to_string();
            let mut keywords = vec![(*id).to_string()];
            let mut idx = 0;
            while idx < rest.len() {
                match rest[idx] {
                    "--template" if idx + 1 < rest.len() => {
                        let Some(parsed) = PluginTemplate::parse_cli(rest[idx + 1]) else {
                            bail!(
                                "未知模板 '{}'，可选：search-python | page-python | action-shell | search-shell",
                                rest[idx + 1]
                            );
                        };
                        template = parsed;
                        idx += 2;
                    }
                    "--name" if idx + 1 < rest.len() => {
                        name = rest[idx + 1].to_string();
                        idx += 2;
                    }
                    "--keyword" if idx + 1 < rest.len() => {
                        keywords = rest[idx + 1]
                            .split(',')
                            .map(str::trim)
                            .filter(|v| !v.is_empty())
                            .map(ToOwned::to_owned)
                            .collect();
                        idx += 2;
                    }
                    other => bail!("未知参数：{other}"),
                }
            }
            let (enable_search, enable_page, enable_action) = template.default_capabilities();
            let target_root = primary_plugins_dir(&settings.plugins);
            let created = create_script_plugin(
                &target_root,
                &NewPluginSpec {
                    id: (*id).to_string(),
                    name,
                    description: String::new(),
                    keywords,
                    template,
                    enable_search,
                    enable_page,
                    enable_action,
                    keep_open_on_blur: enable_page,
                    custom_script: None,
                },
            )?;
            println!(
                "已创建插件 {} ({}) -> {}",
                created.name(),
                created.id(),
                created.root_dir.display()
            );
            Ok(())
        }
        ["test", id, rest @ ..] => {
            let registry = PluginRegistry::load(&settings.plugins);
            let Some(plugin) = registry.find_by_id(id) else {
                bail!("未找到插件 '{id}'");
            };
            let query_text = rest.join(" ");
            let timeout = settings.plugins.default_timeout_ms;
            if plugin.manifest.capabilities.search
                && (!query_text.is_empty() || !plugin.manifest.capabilities.page)
            {
                let mut req = registry.build_request(plugin, PluginRequestKind::Query)?;
                req.query = Some(query_text);
                req.keyword = plugin.primary_keyword().map(ToOwned::to_owned);
                let resp = run_plugin_query_cancellable(plugin, &req, timeout, || false)?;
                println!("{}", serde_json::to_string_pretty(&resp)?);
            } else if plugin.manifest.capabilities.page {
                let req = registry.build_request(plugin, PluginRequestKind::RenderPage)?;
                let resp = run_plugin_page_cancellable(plugin, &req, timeout, || false)?;
                println!("{}", serde_json::to_string_pretty(&resp)?);
            } else {
                let req = registry.build_request(plugin, PluginRequestKind::Execute)?;
                let resp = run_plugin_execute(plugin, &req, timeout)?;
                println!("{}", serde_json::to_string_pretty(&resp)?);
            }
            Ok(())
        }
        _ => bail!(
            "usage:\n  larj-rust plugin list\n  larj-rust plugin init <id> [--template ...] [--name ...] [--keyword ...]\n  larj-rust plugin test <id> [query]"
        ),
    }
}

fn args_as_str(args: &[OsString]) -> Vec<&str> {
    args.iter().filter_map(|arg| arg.to_str()).collect()
}
