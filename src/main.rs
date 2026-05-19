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
    let ["import", "--from", from] = args.as_slice() else {
        bail!("usage: larj-rust import --from <path>");
    };

    let imported = larj_rust::config_import::import_from(Path::new(from))?;
    larj_rust::config::save_settings(&larj_rust::config::default_settings_path(), &imported)?;
    Ok(())
}

fn args_as_str(args: &[OsString]) -> Vec<&str> {
    args.iter().filter_map(|arg| arg.to_str()).collect()
}
