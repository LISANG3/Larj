use std::collections::HashMap;

use serde::{Deserialize, Deserializer, Serialize};

use crate::plugin::manifest::PLUGIN_API_VERSION;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PluginRequestKind {
    Query,
    Execute,
    RenderPage,
    PageEvent,
    Health,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginRequestContext {
    pub os: String,
    pub plugin_dir: String,
    pub data_dir: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clipboard_text: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PluginRequest {
    pub api_version: u32,
    #[serde(rename = "type")]
    pub kind: PluginRequestKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub query: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keyword: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub action_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub event_id: Option<String>,
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    pub form_values: HashMap<String, serde_json::Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub payload: Option<serde_json::Value>,
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    pub settings: HashMap<String, serde_json::Value>,
    pub context: PluginRequestContext,
}

impl PluginRequest {
    pub fn new(
        kind: PluginRequestKind,
        settings: HashMap<String, serde_json::Value>,
        context: PluginRequestContext,
    ) -> Self {
        Self {
            api_version: PLUGIN_API_VERSION,
            kind,
            query: None,
            keyword: None,
            action_id: None,
            event_id: None,
            form_values: HashMap::new(),
            payload: None,
            settings,
            context,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum PluginAction {
    #[default]
    None,
    Copy {
        text: String,
        #[serde(default = "default_true")]
        close_panel: bool,
    },
    Paste {
        text: String,
        #[serde(default = "default_true")]
        close_panel: bool,
    },
    OpenPath {
        path: String,
        #[serde(default = "default_true")]
        close_panel: bool,
    },
    OpenUrl {
        url: String,
        #[serde(default = "default_true")]
        close_panel: bool,
    },
    Launch {
        exec: String,
        #[serde(default)]
        args: Option<String>,
        #[serde(default = "default_true")]
        close_panel: bool,
    },
    Notify {
        message: String,
        #[serde(default)]
        close_panel: bool,
    },
    OpenPage {
        #[serde(default)]
        payload: Option<serde_json::Value>,
    },
    Callback {
        action_id: String,
        #[serde(default)]
        payload: Option<serde_json::Value>,
        #[serde(default)]
        close_panel: bool,
    },
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PluginNamedAction {
    pub id: String,
    pub label: String,
    #[serde(flatten)]
    pub action: PluginAction,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PluginResultItem {
    #[serde(default)]
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub subtitle: Option<String>,
    #[serde(default)]
    pub badge: Option<String>,
    #[serde(default)]
    pub icon: Option<String>,
    #[serde(default)]
    pub primary_action: PluginAction,
    #[serde(default)]
    pub secondary_actions: Vec<PluginNamedAction>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PluginQueryResponse {
    #[serde(default)]
    pub items: Vec<PluginResultItem>,
    #[serde(default)]
    pub status: Option<String>,
    #[serde(default)]
    pub error: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PluginExecuteResponse {
    #[serde(default)]
    pub action: Option<PluginAction>,
    #[serde(default)]
    pub actions: Vec<PluginAction>,
    #[serde(default)]
    pub page: Option<PluginPageResponse>,
    #[serde(default)]
    pub status: Option<String>,
    #[serde(default)]
    pub error: Option<String>,
}

impl PluginExecuteResponse {
    pub fn collected_actions(&self) -> Vec<PluginAction> {
        let mut list = Vec::new();
        if let Some(action) = &self.action {
            if !matches!(action, PluginAction::None) {
                list.push(action.clone());
            }
        }
        for action in &self.actions {
            if !matches!(action, PluginAction::None) {
                list.push(action.clone());
            }
        }
        list
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ButtonStyle {
    Primary,
    #[default]
    Secondary,
    Danger,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SelectOption {
    pub value: String,
    pub label: String,
}

impl<'de> Deserialize<'de> for SelectOption {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum RawOption {
            Plain(String),
            Pair(String, String),
            Object {
                value: String,
                #[serde(default)]
                label: Option<String>,
            },
        }

        match RawOption::deserialize(deserializer)? {
            RawOption::Plain(value) => Ok(Self {
                label: value.clone(),
                value,
            }),
            RawOption::Pair(value, label) => Ok(Self { value, label }),
            RawOption::Object { value, label } => Ok(Self {
                label: label.unwrap_or_else(|| value.clone()),
                value,
            }),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KvItem {
    pub key: String,
    pub value: String,
    #[serde(default = "default_true")]
    pub copyable: bool,
}

fn default_textarea_rows() -> usize {
    4
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum PageBlock {
    Heading {
        text: String,
    },
    Text {
        text: String,
        #[serde(default)]
        muted: bool,
    },
    Divider,
    Row {
        #[serde(default)]
        children: Vec<PageBlock>,
    },
    Input {
        id: String,
        #[serde(default)]
        label: Option<String>,
        #[serde(default)]
        placeholder: Option<String>,
        #[serde(default)]
        value: String,
        #[serde(default)]
        secret: bool,
        #[serde(default)]
        submit_on_enter: bool,
    },
    Textarea {
        id: String,
        #[serde(default)]
        label: Option<String>,
        #[serde(default)]
        placeholder: Option<String>,
        #[serde(default)]
        value: String,
        #[serde(default = "default_textarea_rows")]
        rows: usize,
    },
    Select {
        id: String,
        #[serde(default)]
        label: Option<String>,
        #[serde(default)]
        value: String,
        #[serde(default)]
        options: Vec<SelectOption>,
        #[serde(default)]
        submit_on_change: bool,
    },
    Toggle {
        id: String,
        label: String,
        #[serde(default)]
        value: bool,
        #[serde(default)]
        submit_on_change: bool,
    },
    Button {
        id: String,
        label: String,
        #[serde(default)]
        style: ButtonStyle,
    },
    Output {
        #[serde(default)]
        id: Option<String>,
        #[serde(default)]
        label: Option<String>,
        text: String,
        #[serde(default = "default_true")]
        copyable: bool,
        #[serde(default)]
        monospace: bool,
    },
    KvList {
        #[serde(default)]
        items: Vec<KvItem>,
    },
    Image {
        path: String,
        #[serde(default)]
        caption: Option<String>,
        #[serde(default)]
        max_height: Option<f32>,
    },
    List {
        #[serde(default)]
        items: Vec<PluginResultItem>,
    },
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PluginPageResponse {
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub subtitle: Option<String>,
    #[serde(default)]
    pub status: Option<String>,
    #[serde(default)]
    pub error: Option<String>,
    #[serde(default)]
    pub blocks: Vec<PageBlock>,
    #[serde(default)]
    pub action: Option<PluginAction>,
    #[serde(default)]
    pub close_panel: bool,
}

impl PluginPageResponse {
    pub fn collect_form_values(&self) -> HashMap<String, serde_json::Value> {
        let mut values = HashMap::new();
        collect_block_values(&self.blocks, &mut values);
        values
    }
}

fn collect_block_values(blocks: &[PageBlock], values: &mut HashMap<String, serde_json::Value>) {
    for block in blocks {
        match block {
            PageBlock::Row { children } => collect_block_values(children, values),
            PageBlock::Input { id, value, .. } | PageBlock::Textarea { id, value, .. } => {
                values.insert(id.clone(), serde_json::Value::String(value.clone()));
            }
            PageBlock::Select {
                id, value, options, ..
            } => {
                let effective = if value.is_empty() {
                    options
                        .first()
                        .map(|opt| opt.value.clone())
                        .unwrap_or_default()
                } else {
                    value.clone()
                };
                values.insert(id.clone(), serde_json::Value::String(effective));
            }
            PageBlock::Toggle { id, value, .. } => {
                values.insert(id.clone(), serde_json::Value::Bool(*value));
            }
            PageBlock::Heading { .. }
            | PageBlock::Text { .. }
            | PageBlock::Divider
            | PageBlock::Button { .. }
            | PageBlock::Output { .. }
            | PageBlock::KvList { .. }
            | PageBlock::Image { .. }
            | PageBlock::List { .. } => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_declarative_page_blocks_and_select_option_shorthands() {
        let raw = r#"{
            "title": "文本工具",
            "blocks": [
                {
                    "type": "row",
                    "children": [
                        {
                            "type": "select",
                            "id": "mode",
                            "value": "upper",
                            "options": [
                                ["upper", "转大写"],
                                {"value": "lower", "label": "转小写"},
                                "title"
                            ]
                        },
                        {"type": "toggle", "id": "trim", "label": "去首尾空格", "value": true}
                    ]
                },
                {"type": "textarea", "id": "input", "value": "hello", "rows": 3},
                {"type": "button", "id": "run", "label": "转换", "style": "primary"},
                {"type": "output", "label": "结果", "text": "HELLO", "copyable": true}
            ]
        }"#;

        let page: PluginPageResponse = serde_json::from_str(raw).unwrap();
        assert_eq!(page.title.as_deref(), Some("文本工具"));
        let values = page.collect_form_values();
        assert_eq!(values.get("mode"), Some(&serde_json::json!("upper")));
        assert_eq!(values.get("trim"), Some(&serde_json::json!(true)));
        assert_eq!(values.get("input"), Some(&serde_json::json!("hello")));
    }

    #[test]
    fn parses_query_response_with_primary_and_secondary_actions() {
        let raw = r#"{
            "items": [
                {
                    "id": "1",
                    "title": "42",
                    "subtitle": "6 * 7",
                    "badge": "CALC",
                    "primary_action": {"type": "copy", "text": "42"},
                    "secondary_actions": [
                        {"id": "paste", "label": "粘贴结果", "type": "paste", "text": "42"}
                    ]
                }
            ],
            "status": "计算完成"
        }"#;

        let resp: PluginQueryResponse = serde_json::from_str(raw).unwrap();
        assert_eq!(resp.items.len(), 1);
        assert_eq!(
            resp.items[0].primary_action,
            PluginAction::Copy {
                text: "42".to_string(),
                close_panel: true
            }
        );
        assert_eq!(resp.items[0].secondary_actions.len(), 1);
    }
}
