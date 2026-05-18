#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PanelMode {
    Idle,
    Search,
}

impl PanelMode {
    pub fn from_query(query: &str) -> Self {
        if query.trim().is_empty() {
            Self::Idle
        } else {
            Self::Search
        }
    }

    pub fn after_submit(query: &str) -> Self {
        Self::from_query(query)
    }
}

pub fn file_result_id(index: usize, path: &str) -> String {
    format!("file-result-{index}-{path}")
}

pub fn app_button_id(index: usize, exec: &str) -> String {
    format!("app-{index}-{exec}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_query_uses_idle_mode() {
        assert_eq!(PanelMode::from_query(""), PanelMode::Idle);
        assert_eq!(PanelMode::from_query("   "), PanelMode::Idle);
    }

    #[test]
    fn submitted_query_uses_search_mode() {
        assert_eq!(PanelMode::after_submit("main.rs"), PanelMode::Search);
    }

    #[test]
    fn ids_stay_unique_when_labels_repeat() {
        assert_ne!(file_result_id(0, "/tmp/a"), file_result_id(1, "/tmp/a"));
        assert_ne!(app_button_id(0, "same"), app_button_id(1, "same"));
    }
}
