use std::path::{Path, PathBuf};
use std::process::Command;

const STATIC_CJK_FONT_PATHS: [&str; 8] = [
    "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc",
    "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.otf",
    "/usr/share/fonts/adobe-source-han-sans/SourceHanSansSC-Regular.otf",
    "/usr/share/fonts/source-han-sans/SourceHanSansSC-Regular.otf",
    "/usr/share/fonts/wenquanyi/wqy-zenhei/wqy-zenhei.ttc",
    "/usr/share/fonts/wenquanyi/wqy-microhei/wqy-microhei.ttc",
    "/usr/share/fonts/TTF/wqy-zenhei.ttc",
    "/usr/share/fonts/TTF/wqy-microhei.ttc",
];

const FONTCONFIG_CJK_FAMILIES: [&str; 5] = [
    "Noto Sans CJK SC",
    "Noto Sans CJK",
    "Source Han Sans SC",
    "WenQuanYi Zen Hei",
    "sans-serif:lang=zh-cn",
];

/// Fast startup path: probe well-known system CJK font files directly before
/// spawning any `fc-match` subprocess, and stop on the first existing match.
pub fn find_cjk_font() -> Option<PathBuf> {
    let static_paths = STATIC_CJK_FONT_PATHS
        .iter()
        .map(PathBuf::from)
        .collect::<Vec<_>>();
    find_cjk_font_with(&static_paths, query_fontconfig_family)
}

fn find_cjk_font_with(
    static_candidates: &[PathBuf],
    mut query_family: impl FnMut(&str) -> Vec<PathBuf>,
) -> Option<PathBuf> {
    if let Some(found) = first_existing_font(static_candidates) {
        return Some(found);
    }

    for family in FONTCONFIG_CJK_FAMILIES {
        let candidates = query_family(family);
        if let Some(found) = first_existing_font(&candidates) {
            return Some(found);
        }
    }
    None
}

pub fn cjk_font_candidates() -> Vec<PathBuf> {
    let mut candidates = fontconfig_cjk_candidates();
    candidates.extend(STATIC_CJK_FONT_PATHS.iter().map(PathBuf::from));
    dedupe_paths(candidates)
}

fn fontconfig_cjk_candidates() -> Vec<PathBuf> {
    let mut candidates = Vec::new();
    for family in FONTCONFIG_CJK_FAMILIES {
        candidates.extend(query_fontconfig_family(family));
    }
    candidates
}

fn query_fontconfig_family(family: &str) -> Vec<PathBuf> {
    let Ok(output) = Command::new("fc-match")
        .args(["-f", "%{file}\n", family])
        .output()
    else {
        return Vec::new();
    };
    if output.status.success() {
        parse_fontconfig_output(&String::from_utf8_lossy(&output.stdout))
    } else {
        Vec::new()
    }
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

    #[test]
    fn find_cjk_font_short_circuits_without_querying_fontconfig_when_static_exists() {
        let dir = tempdir().unwrap();
        let existing = dir.path().join("NotoSansCJK-Regular.ttc");
        std::fs::write(&existing, b"font").unwrap();
        let mut fc_calls = 0usize;

        let chosen = find_cjk_font_with(std::slice::from_ref(&existing), |_| {
            fc_calls += 1;
            Vec::new()
        });

        assert_eq!(chosen, Some(existing));
        assert_eq!(fc_calls, 0);
    }

    #[test]
    fn find_cjk_font_stops_at_first_matching_fontconfig_family() {
        let dir = tempdir().unwrap();
        let found = dir.path().join("fallback.otf");
        std::fs::write(&found, b"font").unwrap();
        let mut fc_calls = 0usize;

        let chosen = find_cjk_font_with(&[dir.path().join("missing.ttc")], |_| {
            fc_calls += 1;
            if fc_calls == 2 {
                vec![found.clone()]
            } else {
                Vec::new()
            }
        });

        assert_eq!(chosen, Some(found));
        assert_eq!(fc_calls, 2);
    }
}
