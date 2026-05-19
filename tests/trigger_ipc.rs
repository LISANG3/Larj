#[cfg(target_os = "linux")]
mod linux {
    use std::path::Path;
    use std::process::{Child, Command as ProcessCommand, Output};
    use std::thread;
    use std::time::{Duration, Instant};

    #[test]
    fn daemon_toggles_mock_panel_and_reaps_it_on_quit() {
        let runtime = tempfile::tempdir().unwrap();
        let bin = std::env::var("CARGO_BIN_EXE_larj-trigger").unwrap();
        let mut daemon = ProcessCommand::new(&bin)
            .env("XDG_RUNTIME_DIR", runtime.path())
            .env("LARJ_TRIGGER_PANEL_CMD", "sleep 60")
            .spawn()
            .unwrap();

        let hidden = wait_for_status(&bin, runtime.path());
        assert!(hidden.contains("panel=hidden"), "{hidden}");

        assert_success(run_client(&bin, runtime.path(), "toggle"));
        let visible = run_client_stdout(&bin, runtime.path(), "status");
        assert!(visible.contains("panel=visible"), "{visible}");
        let pid = parse_status_pid(&visible).unwrap();
        assert!(process_exists(pid));

        assert_success(run_client(&bin, runtime.path(), "quit"));
        assert_child_exits(&mut daemon);
        assert_process_exits(pid);
    }

    fn wait_for_status(bin: &str, runtime: &Path) -> String {
        let started = Instant::now();
        loop {
            let output = run_client(bin, runtime, "status");
            if output.status.success() {
                return String::from_utf8(output.stdout).unwrap();
            }
            assert!(
                started.elapsed() < Duration::from_secs(3),
                "daemon did not start: {}",
                String::from_utf8_lossy(&output.stderr)
            );
            thread::sleep(Duration::from_millis(30));
        }
    }

    fn run_client_stdout(bin: &str, runtime: &Path, command: &str) -> String {
        let output = run_client(bin, runtime, command);
        assert_success(output)
    }

    fn run_client(bin: &str, runtime: &Path, command: &str) -> Output {
        ProcessCommand::new(bin)
            .arg(command)
            .env("XDG_RUNTIME_DIR", runtime)
            .output()
            .unwrap()
    }

    fn assert_success(output: Output) -> String {
        assert!(
            output.status.success(),
            "stdout: {}\nstderr: {}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).unwrap()
    }

    fn parse_status_pid(status: &str) -> Option<u32> {
        status.split_whitespace().find_map(|part| {
            part.strip_prefix("pid=")
                .filter(|value| *value != "none")
                .and_then(|value| value.parse().ok())
        })
    }

    fn assert_child_exits(child: &mut Child) {
        let started = Instant::now();
        loop {
            if child.try_wait().unwrap().is_some() {
                return;
            }
            assert!(started.elapsed() < Duration::from_secs(3));
            thread::sleep(Duration::from_millis(30));
        }
    }

    fn assert_process_exits(pid: u32) {
        let started = Instant::now();
        loop {
            if !process_exists(pid) {
                return;
            }
            assert!(started.elapsed() < Duration::from_secs(3));
            thread::sleep(Duration::from_millis(30));
        }
    }

    fn process_exists(pid: u32) -> bool {
        Path::new("/proc").join(pid.to_string()).exists()
    }
}
