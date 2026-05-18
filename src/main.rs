use anyhow::Result;
use std::fs;

fn main() -> Result<()> {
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

    larj_rust::ui::run()
}
