use larj_rust::config::{SearchKind, SearchProviderPreference, SearchSettings};
use larj_rust::search::{
    build_fd_args, build_find_args, build_plocate_args, find_in_path, parse_search_output, search,
    select_provider, SearchProvider, SearchResult,
};

fn test_settings(root: &std::path::Path) -> SearchSettings {
    SearchSettings {
        max_results: 10,
        provider_preference: SearchProviderPreference::Auto,
        fd_roots: vec![root.display().to_string()],
        kind: SearchKind::All,
        include_hidden: true,
        match_file_name_only: false,
        exclude_dirs: Vec::new(),
        include_extensions: Vec::new(),
        exclude_extensions: Vec::new(),
    }
}

#[test]
fn plocate_args_are_case_insensitive_and_limited() {
    let args = build_plocate_args("readme", 10);
    assert_eq!(args, vec!["-i", "-l", "10", "--", "readme"]);
}

#[test]
fn plocate_args_treat_dash_prefixed_query_as_pattern() {
    let args = build_plocate_args("-zed", 10);
    assert_eq!(args, vec!["-i", "-l", "10", "--", "-zed"]);
}

#[test]
fn fd_args_search_absolute_paths_under_roots() {
    let args = build_fd_args("readme", 10, &["/home/lis".to_string()]);
    assert_eq!(
        args,
        vec![
            "--absolute-path",
            "--color",
            "never",
            "--hidden",
            "--fixed-strings",
            "--ignore-case",
            "--max-results",
            "10",
            "--",
            "readme",
            "/home/lis",
        ]
    );
}

#[test]
fn search_handles_dash_prefixed_query_without_flag_errors() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("-leading-dash.txt");
    std::fs::write(&path, "hit").unwrap();
    let find_bin = find_in_path("find").unwrap();
    let provider = SearchProvider::Find {
        bin: find_bin.display().to_string(),
    };

    let results = search(&provider, "-leading", &test_settings(dir.path())).unwrap();

    assert_eq!(
        results,
        vec![SearchResult {
            path: path.display().to_string()
        }]
    );
}

#[test]
fn plocate_no_match_exit_is_empty_result_not_error() {
    let dir = tempfile::tempdir().unwrap();
    let fake = dir.path().join("fake-plocate");
    std::fs::write(&fake, "#!/bin/sh\nexit 1\n").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    let provider = SearchProvider::Plocate {
        bin: fake.display().to_string(),
    };
    let results = search(&provider, "anything", &test_settings(dir.path())).unwrap();

    assert!(results.is_empty());
}

#[test]
fn parser_drops_blank_lines_and_limits_results() {
    let parsed = parse_search_output("/tmp/a\n\n/tmp/b\n/tmp/c\n", 2);
    assert_eq!(parsed, vec!["/tmp/a", "/tmp/b"]);
}

#[test]
fn find_args_search_roots_by_name_pattern() {
    let args = build_find_args("Cargo", &["/home/lis".to_string()]);
    assert_eq!(args, vec!["/home/lis", "-iname", "*Cargo*", "-print"]);
}

#[test]
fn auto_provider_falls_back_to_find_when_plocate_fails() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("中文-search-target.txt");
    std::fs::write(&path, "hit").unwrap();
    // Exit code 1 with stderr output is a real failure, not "no match".
    let failing_plocate = dir.path().join("failing-plocate");
    std::fs::write(&failing_plocate, "#!/bin/sh\necho boom >&2\nexit 1\n").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&failing_plocate, std::fs::Permissions::from_mode(0o755))
            .unwrap();
    }
    let find_bin = find_in_path("find").unwrap();
    let provider = SearchProvider::Auto {
        plocate: Some(failing_plocate.display().to_string()),
        fd: None,
        find: Some(find_bin.display().to_string()),
    };

    let mut settings = test_settings(dir.path());
    settings.max_results = 10;
    let results = search(&provider, "中文-search", &settings).unwrap();

    assert_eq!(results.len(), 1);
    assert_eq!(results[0].path, path.display().to_string());
}

#[test]
fn search_filters_by_file_or_folder_kind() {
    let dir = tempfile::tempdir().unwrap();
    let file_path = dir.path().join("needle.txt");
    let folder_path = dir.path().join("needle-folder");
    std::fs::write(&file_path, "hit").unwrap();
    std::fs::create_dir(&folder_path).unwrap();
    let find_bin = find_in_path("find").unwrap();
    let provider = SearchProvider::Find {
        bin: find_bin.display().to_string(),
    };

    let mut settings = test_settings(dir.path());
    settings.kind = SearchKind::Files;
    let files = search(&provider, "needle", &settings).unwrap();
    assert_eq!(
        files,
        vec![SearchResult {
            path: file_path.display().to_string()
        }]
    );

    settings.kind = SearchKind::Folders;
    let folders = search(&provider, "needle", &settings).unwrap();
    assert_eq!(
        folders,
        vec![SearchResult {
            path: folder_path.display().to_string()
        }]
    );
}

#[test]
fn search_filters_hidden_excluded_dirs_and_extensions() {
    let dir = tempfile::tempdir().unwrap();
    let visible = dir.path().join("needle.rs");
    let hidden = dir.path().join(".needle.rs");
    let excluded_dir = dir.path().join("target");
    let excluded_file = excluded_dir.join("needle.rs");
    let lock_file = dir.path().join("needle.lock");
    std::fs::write(&visible, "hit").unwrap();
    std::fs::write(&hidden, "hit").unwrap();
    std::fs::create_dir(&excluded_dir).unwrap();
    std::fs::write(&excluded_file, "hit").unwrap();
    std::fs::write(&lock_file, "hit").unwrap();
    let find_bin = find_in_path("find").unwrap();
    let provider = SearchProvider::Find {
        bin: find_bin.display().to_string(),
    };

    let mut settings = test_settings(dir.path());
    settings.include_hidden = false;
    settings.exclude_dirs = vec!["target".to_string()];
    settings.include_extensions = vec!["rs".to_string()];
    settings.exclude_extensions = vec!["lock".to_string()];

    let results = search(&provider, "needle", &settings).unwrap();
    assert_eq!(
        results,
        vec![SearchResult {
            path: visible.display().to_string()
        }]
    );
}

#[test]
fn search_can_match_only_file_name() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("needle-parent");
    let file = folder.join("plain.txt");
    std::fs::create_dir(&folder).unwrap();
    std::fs::write(&file, "hit").unwrap();
    let find_bin = find_in_path("find").unwrap();
    let provider = SearchProvider::Find {
        bin: find_bin.display().to_string(),
    };

    let mut settings = test_settings(dir.path());
    settings.kind = SearchKind::Files;
    settings.match_file_name_only = true;

    let results = search(&provider, "needle", &settings).unwrap();
    assert!(results.is_empty());
}

#[test]
fn selected_provider_respects_settings_preference() {
    assert_eq!(
        select_provider(
            SearchProviderPreference::Plocate,
            Some("plocate-bin".to_string()),
            Some("fd-bin".to_string()),
            Some("find-bin".to_string()),
        ),
        SearchProvider::Plocate {
            bin: "plocate-bin".to_string()
        }
    );
    assert_eq!(
        select_provider(
            SearchProviderPreference::Fd,
            Some("plocate-bin".to_string()),
            Some("fd-bin".to_string()),
            Some("find-bin".to_string()),
        ),
        SearchProvider::Fd {
            bin: "fd-bin".to_string()
        }
    );
}
