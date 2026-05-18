use std::path::{Path, PathBuf};
use std::process::Command;

pub fn cjk_font_candidates() -> Vec<PathBuf> {
    let mut candidates = fontconfig_cjk_candidates();
    candidates.extend([
        PathBuf::from("/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc"),
        PathBuf::from("/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.otf"),
        PathBuf::from("/usr/share/fonts/wenquanyi/wqy-zenhei/wqy-zenhei.ttc"),
        PathBuf::from("/usr/share/fonts/wenquanyi/wqy-microhei/wqy-microhei.ttc"),
        PathBuf::from("/usr/share/fonts/adobe-source-han-sans/SourceHanSansSC-Regular.otf"),
        PathBuf::from("/usr/share/fonts/source-han-sans/SourceHanSansSC-Regular.otf"),
        PathBuf::from("/usr/share/fonts/TTF/wqy-zenhei.ttc"),
        PathBuf::from("/usr/share/fonts/TTF/wqy-microhei.ttc"),
    ]);
    dedupe_paths(candidates)
}

fn fontconfig_cjk_candidates() -> Vec<PathBuf> {
    let mut candidates = Vec::new();
    for family in [
        "Noto Sans CJK SC",
        "Noto Sans CJK",
        "Source Han Sans SC",
        "WenQuanYi Zen Hei",
        "sans-serif:lang=zh-cn",
    ] {
        let Ok(output) = Command::new("fc-match")
            .args(["-f", "%{file}\n", family])
            .output()
        else {
            continue;
        };
        if output.status.success() {
            candidates.extend(parse_fontconfig_output(&String::from_utf8_lossy(
                &output.stdout,
            )));
        }
    }
    candidates
}

pub fn first_existing_font(candidates: &[PathBuf]) -> Option<PathBuf> {
    candidates.iter().find(|path| path.is_file()).cloned()
}

pub fn font_face_index(path: &Path) -> u32 {
    match path.file_name().and_then(|name| name.to_str()) {
        Some("NotoSansCJK-Regular.ttc") => 2,
        _ => 0,
    }
}

fn parse_fontconfig_output(raw: &str) -> Vec<PathBuf> {
    raw.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(PathBuf::from)
        .collect()
}

fn dedupe_paths(paths: Vec<PathBuf>) -> Vec<PathBuf> {
    let mut deduped = Vec::new();
    for path in paths {
        if !deduped.contains(&path) {
            deduped.push(path);
        }
    }
    deduped
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn chooses_first_existing_font_candidate() {
        let dir = tempdir().unwrap();
        let missing = dir.path().join("missing.ttf");
        let existing = dir.path().join("existing.ttf");
        std::fs::write(&existing, b"font").unwrap();

        let chosen = first_existing_font(&[missing, existing.clone()]);

        assert_eq!(chosen, Some(existing));
    }

    #[test]
    fn parses_fontconfig_output_and_ignores_blanks() {
        let parsed =
            parse_fontconfig_output("\n/usr/share/fonts/a.ttc\n  /usr/share/fonts/b.otf  \n");

        assert_eq!(
            parsed,
            vec![
                PathBuf::from("/usr/share/fonts/a.ttc"),
                PathBuf::from("/usr/share/fonts/b.otf")
            ]
        );
    }

    #[test]
    fn uses_simplified_chinese_face_for_noto_cjk_collection() {
        assert_eq!(
            font_face_index(Path::new(
                "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc"
            )),
            2
        );
        assert_eq!(font_face_index(Path::new("/tmp/other.ttf")), 0);
    }
}
