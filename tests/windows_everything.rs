use larj_rust::platform::windows::search::{parse_efu, rebuild_index_at, search_index};

#[test]
fn parses_efu_fixture_rows() {
    let rows = parse_efu(
        br#""Filename","Size","Date Modified","Date Created","Attributes"
"C:\Tools\Larj.exe","100","","","32"
"C:\Projects\Larj","0","","","16"
"# as &[u8],
    )
    .unwrap();

    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].path, r"C:\Tools\Larj.exe");
    assert_eq!(rows[0].name, "Larj.exe");
    assert_eq!(rows[0].parent, r"C:\Tools");
    assert_eq!(rows[0].ext.as_deref(), Some("exe"));
    assert!(!rows[0].is_dir);
    assert_eq!(rows[0].size, Some(100));
    assert!(rows[1].is_dir);
}

#[test]
fn rebuilds_sqlite_index_and_searches_with_ranking() {
    let dir = tempfile::tempdir().unwrap();
    let index = dir.path().join("search_index.sqlite");
    let rows = parse_efu(
        br#""Filename","Size","Date Modified","Date Created","Attributes"
"C:\Apps\Larj.exe","100","","","32"
"C:\Apps\Larj Helper.txt","100","","","32"
"C:\cache\Larj.exe","100","","","32"
"C:\Apps\OtherLarj.md","100","","","32"
"# as &[u8],
    )
    .unwrap();

    rebuild_index_at(rows, &index).unwrap();
    let results = search_index(&index, "Larj", 10).unwrap();

    assert_eq!(results.len(), 4);
    assert_eq!(results[0].path, r"C:\Apps\Larj.exe");
    assert_eq!(results[1].path, r"C:\Apps\Larj Helper.txt");
    let cache_position = results
        .iter()
        .position(|result| result.path == r"C:\cache\Larj.exe")
        .unwrap();
    let normal_prefix_position = results
        .iter()
        .position(|result| result.path == r"C:\Apps\Larj Helper.txt")
        .unwrap();
    assert!(cache_position > normal_prefix_position);
}
