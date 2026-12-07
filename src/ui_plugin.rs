use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use eframe::egui::{self, Color32, FontId, Rounding, Sense, Stroke};

use crate::config::{ClipboardSettings, PluginSettings};
use crate::plugin::{
    default_script_for_template, suggest_plugin_id, validate_plugin_id, ButtonStyle, LoadedPlugin,
    NewPluginSpec, PageBlock, PluginAction, PluginLoadError, PluginPageResponse, PluginPermissions,
    PluginResultItem, PluginSettingField, PluginSettingKind, PluginTemplate,
};
use crate::theme::{with_alpha, ThemePalette};
use crate::ui_widgets::{
    elide_text_to_width, highlighted_layout_job, icon_action_button, lerp_color, paint_back_icon,
    paint_clipboard_icon, paint_copy_icon, paint_pin_icon, paint_plugin_icon, paint_refresh_icon,
    paint_settings_icon, segmented_control, stepper_control, styled_button, toggle_switch,
};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum SettingsTab {
    #[default]
    Appearance,
    Window,
    Search,
    Plugins,
    System,
}

#[derive(Debug, Default)]
pub struct PluginManagerUiState {
    pub filter: String,
    pub show_import: bool,
    pub import_path: String,
    pub confirm_delete_id: Option<String>,
    pub show_clipboard_config: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PluginManagerAction {
    None,
    ToggleGlobalEnabled(bool),
    Reload,
    OpenWizard,
    ImportDir(String),
    TogglePluginEnabled(String, bool),
    TogglePluginPinned(String, bool),
    OpenPlugin(String),
    OpenPluginSettings(String),
    OpenPluginFolder(PathBuf),
    DeletePlugin(String),
    OpenPluginsRootDir,
    ToggleClipboardEnabled(bool),
    ToggleClipboardPinned(bool),
    OpenClipboard,
    UpdateClipboardMaxItems(usize),
    ToggleClipboardAutoPaste(bool),
}

#[derive(Debug, Clone)]
pub struct PluginWizardState {
    pub name: String,
    pub id: String,
    pub id_manually_edited: bool,
    pub description: String,
    pub keywords_text: String,
    pub template: PluginTemplate,
    pub enable_search: bool,
    pub enable_page: bool,
    pub enable_action: bool,
    pub keep_open_on_blur: bool,
    pub pin_after_create: bool,
    pub script_code: String,
    pub script_manually_edited: bool,
}

impl Default for PluginWizardState {
    fn default() -> Self {
        Self::new()
    }
}

impl PluginWizardState {
    pub fn new() -> Self {
        let template = PluginTemplate::SearchPython;
        let (enable_search, enable_page, enable_action) = template.default_capabilities();
        let script_code = default_script_for_template(template, "我的插件", "my");
        Self {
            name: String::new(),
            id: String::new(),
            id_manually_edited: false,
            description: String::new(),
            keywords_text: "my".to_string(),
            template,
            enable_search,
            enable_page,
            enable_action,
            keep_open_on_blur: enable_page,
            pin_after_create: true,
            script_code,
            script_manually_edited: false,
        }
    }

    pub fn switch_template(&mut self, template: PluginTemplate) {
        self.template = template;
        let (search, page, action) = template.default_capabilities();
        self.enable_search = search;
        self.enable_page = page;
        self.enable_action = action;
        self.keep_open_on_blur = page;
        if !self.script_manually_edited {
            self.regenerate_default_script();
        }
    }

    pub fn sync_derived_fields(&mut self) {
        if !self.id_manually_edited && !self.name.trim().is_empty() {
            self.id = suggest_plugin_id(&self.name);
        }
        if !self.script_manually_edited {
            self.regenerate_default_script();
        }
    }

    pub fn regenerate_default_script(&mut self) {
        let kw = self
            .parsed_keywords()
            .into_iter()
            .next()
            .unwrap_or_else(|| "demo".to_string());
        self.script_code = default_script_for_template(self.template, &self.name, &kw);
    }

    pub fn parsed_keywords(&self) -> Vec<String> {
        self.keywords_text
            .split([',', '，', ' '])
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .map(|v| v.to_lowercase())
            .collect()
    }

    pub fn to_spec(&self) -> NewPluginSpec {
        NewPluginSpec {
            id: self.id.trim().to_string(),
            name: self.name.trim().to_string(),
            description: self.description.trim().to_string(),
            keywords: self.parsed_keywords(),
            template: self.template,
            enable_search: self.enable_search,
            enable_page: self.enable_page,
            enable_action: self.enable_action,
            keep_open_on_blur: self.keep_open_on_blur,
            custom_script: Some(self.script_code.clone()),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PluginWizardAction {
    None,
    Cancel,
    Create,
}

#[derive(Debug, Clone)]
pub struct PluginSettingsEditorState {
    pub plugin_id: String,
    pub plugin_name: String,
    pub fields: Vec<PluginSettingField>,
    pub permissions: PluginPermissions,
    pub values: HashMap<String, serde_json::Value>,
    pub int_buffers: HashMap<String, String>,
    pub revealed_secrets: HashSet<String>,
}

impl PluginSettingsEditorState {
    pub fn from_plugin(plugin: &LoadedPlugin, values: HashMap<String, serde_json::Value>) -> Self {
        let mut int_buffers = HashMap::new();
        for field in &plugin.manifest.settings {
            if field.kind == PluginSettingKind::Int {
                let text = values
                    .get(&field.key)
                    .and_then(serde_json::Value::as_i64)
                    .map(|v| v.to_string())
                    .unwrap_or_else(|| "0".to_string());
                int_buffers.insert(field.key.clone(), text);
            }
        }
        Self {
            plugin_id: plugin.id().to_string(),
            plugin_name: plugin.name().to_string(),
            fields: plugin.manifest.settings.clone(),
            permissions: plugin.manifest.permissions.clone(),
            values,
            int_buffers,
            revealed_secrets: HashSet::new(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PluginSettingsAction {
    None,
    Back,
    Save,
}

pub struct PluginPageState {
    pub plugin_id: String,
    pub plugin_name: String,
    pub has_settings: bool,
    pub loading: bool,
    pub error: Option<String>,
    pub keep_open_on_blur: bool,
    pub page: Option<PluginPageResponse>,
    pub form_values: HashMap<String, serde_json::Value>,
    pub image_textures: HashMap<String, Option<egui::TextureHandle>>,
}

impl PluginPageState {
    pub fn new(plugin: &LoadedPlugin) -> Self {
        Self {
            plugin_id: plugin.id().to_string(),
            plugin_name: plugin.name().to_string(),
            has_settings: !plugin.manifest.settings.is_empty(),
            loading: true,
            error: None,
            keep_open_on_blur: plugin.manifest.capabilities.keep_open_on_blur,
            page: None,
            form_values: HashMap::new(),
            image_textures: HashMap::new(),
        }
    }

    pub fn apply_page(&mut self, page: PluginPageResponse) {
        self.loading = false;
        self.error = page.error.clone();
        self.form_values = page.collect_form_values();
        self.page = Some(page);
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum PluginPageAction {
    None,
    Back,
    Refresh,
    ToggleKeepOpen,
    OpenSettings(String),
    EmitEvent { event_id: String },
    CopyText(String),
    TriggerAction(PluginAction),
}

pub fn render_plugins_tab(
    ui: &mut egui::Ui,
    plugins: &[LoadedPlugin],
    load_errors: &[PluginLoadError],
    plugin_settings: &PluginSettings,
    clipboard_settings: &ClipboardSettings,
    state: &mut PluginManagerUiState,
    palette: &ThemePalette,
) -> PluginManagerAction {
    let mut action = PluginManagerAction::None;

    // 顶部控制卡片：总开关 + 快速入口
    card_frame(ui, palette, |ui| {
        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new("启用插件系统")
                    .strong()
                    .size(13.0)
                    .color(palette.text_primary),
            );
            let mut enabled = plugin_settings.enabled;
            if toggle_switch(ui, &mut enabled, palette).changed() {
                action = PluginManagerAction::ToggleGlobalEnabled(enabled);
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                if styled_button(
                    ui,
                    "plugin-new-btn",
                    [82.0, 28.0],
                    "+ 新建脚本",
                    true,
                    palette,
                )
                .clicked()
                {
                    action = PluginManagerAction::OpenWizard;
                }
                if styled_button(
                    ui,
                    "plugin-import-toggle",
                    [58.0, 28.0],
                    if state.show_import {
                        "收起"
                    } else {
                        "导入"
                    },
                    false,
                    palette,
                )
                .clicked()
                {
                    state.show_import = !state.show_import;
                }
                if styled_button(ui, "plugin-dir-btn", [58.0, 28.0], "目录", false, palette)
                    .on_hover_text("打开插件根目录")
                    .clicked()
                {
                    action = PluginManagerAction::OpenPluginsRootDir;
                }
                if icon_action_button(
                    ui,
                    "plugin-reload-btn",
                    egui::vec2(28.0, 28.0),
                    "重新扫描插件目录",
                    false,
                    palette,
                    |painter, rect, color| {
                        paint_refresh_icon(painter, rect.center(), rect.width() * 0.6, color)
                    },
                )
                .clicked()
                {
                    action = PluginManagerAction::Reload;
                }
            });
        });

        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.add_sized(
                [ui.available_width(), 30.0],
                plugin_singleline_input(&mut state.filter, "搜索已安装插件名称、ID 或触发关键词…"),
            );
        });

        if state.show_import {
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                let btn_w = 78.0;
                let input_w = (ui.available_width() - btn_w - 8.0).max(120.0);
                let resp = ui.add_sized(
                    [input_w, 30.0],
                    plugin_singleline_input(
                        &mut state.import_path,
                        "输入含 plugin.toml 的本地插件目录路径…",
                    ),
                );
                let enter = resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                if (styled_button(
                    ui,
                    "plugin-do-import",
                    [btn_w, 30.0],
                    "确认导入",
                    true,
                    palette,
                )
                .clicked()
                    || enter)
                    && !state.import_path.trim().is_empty()
                {
                    action = PluginManagerAction::ImportDir(state.import_path.trim().to_string());
                }
            });
        }
    });

    if !load_errors.is_empty() {
        ui.add_space(8.0);
        egui::Frame::none()
            .fill(with_alpha(
                palette.danger,
                if palette.dark { 28 } else { 18 },
            ))
            .rounding(Rounding::same(10.0))
            .stroke(Stroke::new(1.0, with_alpha(palette.danger, 95)))
            .inner_margin(egui::Margin::symmetric(10.0, 8.0))
            .show(ui, |ui| {
                ui.label(
                    egui::RichText::new(format!("发现 {} 个异常插件清单：", load_errors.len()))
                        .strong()
                        .size(12.0)
                        .color(palette.danger),
                );
                for err in load_errors.iter().take(4) {
                    ui.label(
                        egui::RichText::new(format!("• {} — {}", err.path.display(), err.message))
                            .size(11.0)
                            .color(palette.text_secondary),
                    );
                }
            });
    }

    ui.add_space(8.0);
    let filter_lower = state.filter.trim().to_lowercase();
    let show_builtin_clipboard = filter_lower.is_empty()
        || "剪贴板".contains(&filter_lower)
        || "clipboard".contains(&filter_lower)
        || "cb".contains(&filter_lower)
        || "cliphist".contains(&filter_lower);

    if show_builtin_clipboard {
        ui.push_id("builtin-plugin-clipboard", |ui| {
            card_frame(ui, palette, |ui| {
                ui.horizontal(|ui| {
                    let (icon_rect, _) =
                        ui.allocate_exact_size(egui::vec2(34.0, 34.0), Sense::hover());
                    ui.painter()
                        .rect_filled(icon_rect, Rounding::same(9.0), palette.accent_soft);
                    paint_clipboard_icon(
                        ui.painter(),
                        icon_rect.shrink(6.0),
                        palette.accent_text,
                        palette.accent,
                    );

                    ui.add_space(4.0);
                    ui.vertical(|ui| {
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            ui.label(
                                egui::RichText::new("剪贴板")
                                    .strong()
                                    .size(13.0)
                                    .color(if clipboard_settings.enabled {
                                        palette.text_primary
                                    } else {
                                        palette.text_muted
                                    }),
                            );
                            pill_badge(ui, "内置原生", palette.accent_soft, palette.accent_text);
                            pill_badge(ui, "cb ␣", palette.keycap_bg, palette.text_secondary);
                            pill_badge(ui, "1-9 速贴", palette.keycap_bg, palette.text_secondary);
                        });
                        ui.label(
                            egui::RichText::new(
                                "读取系统剪贴板历史（支持文本、链接与截图预览），点击或按 1-9 自动粘贴",
                            )
                            .size(11.5)
                            .color(palette.text_secondary),
                        );
                    });

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let mut enabled = clipboard_settings.enabled;
                        if toggle_switch(ui, &mut enabled, palette).changed() {
                            action = PluginManagerAction::ToggleClipboardEnabled(enabled);
                        }
                    });
                });

                if state.show_clipboard_config {
                    ui.add_space(8.0);
                    egui::Frame::none()
                        .fill(palette.input_bg)
                        .rounding(Rounding::same(9.0))
                        .inner_margin(egui::Margin::symmetric(10.0, 8.0))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.label(
                                    egui::RichText::new("选中后自动发送 Ctrl+V 粘贴")
                                        .size(11.5)
                                        .color(palette.text_secondary),
                                );
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        let mut auto_paste = clipboard_settings.auto_paste;
                                        if toggle_switch(ui, &mut auto_paste, palette).changed() {
                                            action = PluginManagerAction::ToggleClipboardAutoPaste(
                                                auto_paste,
                                            );
                                        }
                                    },
                                );
                            });
                            ui.add_space(6.0);
                            ui.horizontal(|ui| {
                                ui.label(
                                    egui::RichText::new("最大保留条数")
                                        .size(11.5)
                                        .color(palette.text_secondary),
                                );
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        let mut max_items = clipboard_settings.max_items;
                                        if stepper_control(
                                            ui,
                                            "builtin-clip-max",
                                            &mut max_items,
                                            5,
                                            100,
                                            5,
                                            palette,
                                        ) {
                                            action =
                                                PluginManagerAction::UpdateClipboardMaxItems(
                                                    max_items,
                                                );
                                        }
                                    },
                                );
                            });
                        });
                }

                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    if clipboard_settings.enabled
                        && styled_button(
                            ui,
                            "open-builtin-clipboard",
                            [54.0, 26.0],
                            "打开",
                            true,
                            palette,
                        )
                        .clicked()
                    {
                        action = PluginManagerAction::OpenClipboard;
                    }
                    if styled_button(
                        ui,
                        "pin-builtin-clipboard",
                        [72.0, 26.0],
                        if clipboard_settings.pinned {
                            "已固定"
                        } else {
                            "固定主页"
                        },
                        false,
                        palette,
                    )
                    .clicked()
                    {
                        action =
                            PluginManagerAction::ToggleClipboardPinned(!clipboard_settings.pinned);
                    }
                    if styled_button(
                        ui,
                        "cfg-builtin-clipboard",
                        [54.0, 26.0],
                        if state.show_clipboard_config {
                            "收起"
                        } else {
                            "配置"
                        },
                        false,
                        palette,
                    )
                    .clicked()
                    {
                        state.show_clipboard_config = !state.show_clipboard_config;
                    }
                });
            });
        });
        ui.add_space(8.0);
    }

    let visible: Vec<&LoadedPlugin> = plugins
        .iter()
        .filter(|plugin| {
            filter_lower.is_empty()
                || plugin.name().to_lowercase().contains(&filter_lower)
                || plugin.id().to_lowercase().contains(&filter_lower)
                || plugin
                    .manifest
                    .description
                    .to_lowercase()
                    .contains(&filter_lower)
                || plugin
                    .manifest
                    .trigger
                    .keywords
                    .iter()
                    .any(|kw| kw.contains(&filter_lower))
        })
        .collect();

    if visible.is_empty() && !show_builtin_clipboard {
        card_frame(ui, palette, |ui| {
            ui.vertical_centered(|ui| {
                ui.add_space(16.0);
                let msg = if plugins.is_empty() {
                    "暂无自定义插件，点击右上角「+ 新建脚本」立即创建一个"
                } else {
                    "没有匹配的插件"
                };
                ui.label(
                    egui::RichText::new(msg)
                        .size(12.5)
                        .color(palette.text_muted),
                );
                ui.add_space(16.0);
            });
        });
        return action;
    }

    for plugin in visible {
        ui.push_id(format!("plugin-card-{}", plugin.id()), |ui| {
            card_frame(ui, palette, |ui| {
                ui.horizontal(|ui| {
                    // 图标徽章
                    let (icon_rect, _) =
                        ui.allocate_exact_size(egui::vec2(34.0, 34.0), Sense::hover());
                    let (badge_bg, badge_fg) = palette.soft_badge_colors(plugin.name());
                    ui.painter()
                        .rect_filled(icon_rect, Rounding::same(9.0), badge_bg);
                    ui.painter().text(
                        icon_rect.center(),
                        egui::Align2::CENTER_CENTER,
                        first_char_badge(plugin.name()),
                        FontId::proportional(15.0),
                        badge_fg,
                    );

                    ui.add_space(4.0);
                    ui.vertical(|ui| {
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            ui.label(
                                egui::RichText::new(plugin.name())
                                    .strong()
                                    .size(13.0)
                                    .color(if plugin.enabled {
                                        palette.text_primary
                                    } else {
                                        palette.text_muted
                                    }),
                            );
                            ui.label(
                                egui::RichText::new(format!("v{}", plugin.manifest.version))
                                    .size(10.5)
                                    .color(palette.text_muted),
                            );
                            for kw in &plugin.manifest.trigger.keywords {
                                pill_badge(
                                    ui,
                                    &format!("关键词: {kw}"),
                                    palette.accent_soft,
                                    palette.accent_text,
                                );
                            }
                            for cap in plugin.manifest.capability_labels() {
                                pill_badge(ui, cap, palette.keycap_bg, palette.text_secondary);
                            }
                        });
                        if !plugin.manifest.description.is_empty() {
                            ui.label(
                                egui::RichText::new(&plugin.manifest.description)
                                    .size(11.5)
                                    .color(palette.text_secondary),
                            );
                        }
                    });

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let mut enabled = plugin.enabled;
                        if toggle_switch(ui, &mut enabled, palette).changed() {
                            action = PluginManagerAction::TogglePluginEnabled(
                                plugin.id().to_string(),
                                enabled,
                            );
                        }
                    });
                });

                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    if plugin.enabled
                        && (plugin.manifest.capabilities.page
                            || plugin.manifest.capabilities.action
                            || plugin.manifest.capabilities.search)
                        && styled_button(
                            ui,
                            &format!("open-{}", plugin.id()),
                            [54.0, 26.0],
                            if plugin.manifest.capabilities.page {
                                "打开"
                            } else if plugin.manifest.capabilities.action {
                                "执行"
                            } else {
                                "使用"
                            },
                            true,
                            palette,
                        )
                        .clicked()
                    {
                        action = PluginManagerAction::OpenPlugin(plugin.id().to_string());
                    }

                    if plugin.manifest.capabilities.tile
                        && styled_button(
                            ui,
                            &format!("pin-{}", plugin.id()),
                            [72.0, 26.0],
                            if plugin.pinned {
                                "已固定"
                            } else {
                                "固定主页"
                            },
                            false,
                            palette,
                        )
                        .clicked()
                    {
                        action = PluginManagerAction::TogglePluginPinned(
                            plugin.id().to_string(),
                            !plugin.pinned,
                        );
                    }

                    if !plugin.manifest.settings.is_empty()
                        && styled_button(
                            ui,
                            &format!("cfg-{}", plugin.id()),
                            [54.0, 26.0],
                            "配置",
                            false,
                            palette,
                        )
                        .clicked()
                    {
                        action = PluginManagerAction::OpenPluginSettings(plugin.id().to_string());
                    }

                    if styled_button(
                        ui,
                        &format!("dir-{}", plugin.id()),
                        [54.0, 26.0],
                        "目录",
                        false,
                        palette,
                    )
                    .clicked()
                    {
                        action = PluginManagerAction::OpenPluginFolder(plugin.root_dir.clone());
                    }

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let confirming = state.confirm_delete_id.as_deref() == Some(plugin.id());
                        let label = if confirming { "确认删除" } else { "删除" };
                        let btn = styled_button(
                            ui,
                            &format!("del-{}", plugin.id()),
                            [if confirming { 72.0 } else { 52.0 }, 26.0],
                            label,
                            false,
                            palette,
                        );
                        if btn.clicked() {
                            if confirming {
                                state.confirm_delete_id = None;
                                action = PluginManagerAction::DeletePlugin(plugin.id().to_string());
                            } else {
                                state.confirm_delete_id = Some(plugin.id().to_string());
                            }
                        }
                    });
                });
            });
        });
        ui.add_space(8.0);
    }

    action
}

pub fn render_plugin_wizard_page(
    ui: &mut egui::Ui,
    wizard: &mut PluginWizardState,
    palette: &ThemePalette,
) -> PluginWizardAction {
    let mut action = PluginWizardAction::None;

    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        if icon_action_button(
            ui,
            "wizard-back-button",
            egui::vec2(36.0, 36.0),
            "返回插件管理 (Esc)",
            false,
            palette,
            |painter, rect, color| {
                paint_back_icon(painter, rect.center(), rect.width() * 0.85, color)
            },
        )
        .clicked()
        {
            action = PluginWizardAction::Cancel;
        }
        let title_width = (ui.available_width() - 92.0).max(120.0);
        ui.allocate_ui_with_layout(
            egui::vec2(title_width, 36.0),
            egui::Layout::centered_and_justified(egui::Direction::LeftToRight),
            |ui| {
                ui.label(
                    egui::RichText::new("新建脚本插件")
                        .strong()
                        .size(16.0)
                        .color(palette.text_primary),
                );
            },
        );
        if styled_button(
            ui,
            "wizard-create-btn",
            [82.0, 36.0],
            "创建插件",
            true,
            palette,
        )
        .clicked()
        {
            action = PluginWizardAction::Create;
        }
    });

    ui.add_space(10.0);
    let scroll_h = ui.available_height().max(180.0);
    egui::ScrollArea::vertical()
        .max_height(scroll_h)
        .auto_shrink([false, false])
        .show(ui, |ui| {
            card_frame(ui, palette, |ui| {
                ui.label(
                    egui::RichText::new("选择脚本模板")
                        .strong()
                        .size(12.5)
                        .color(palette.text_primary),
                );
                ui.add_space(6.0);
                let mut selected_template = wizard.template;
                if segmented_control(
                    ui,
                    "wizard-template-seg",
                    &mut selected_template,
                    &[
                        (PluginTemplate::SearchPython, "Python 搜索"),
                        (PluginTemplate::PagePython, "Python 交互页"),
                        (PluginTemplate::ActionShell, "Shell 动作"),
                        (PluginTemplate::SearchShell, "Shell 搜索"),
                    ],
                    ui.available_width(),
                    palette,
                ) {
                    wizard.switch_template(selected_template);
                }

                ui.add_space(10.0);
                wizard_row(ui, "插件名称", palette, |ui| {
                    if ui
                        .add_sized(
                            [ui.available_width(), 30.0],
                            plugin_singleline_input(&mut wizard.name, "例如：时间戳转换"),
                        )
                        .changed()
                    {
                        wizard.sync_derived_fields();
                    }
                });

                wizard_row(ui, "插件 ID", palette, |ui| {
                    if ui
                        .add_sized(
                            [ui.available_width(), 30.0],
                            plugin_singleline_input(
                                &mut wizard.id,
                                "仅小写字母/数字/下划线，如 timestamp_tool",
                            ),
                        )
                        .changed()
                    {
                        wizard.id_manually_edited = true;
                    }
                });
                if !wizard.id.is_empty() {
                    if let Err(err) = validate_plugin_id(wizard.id.trim()) {
                        ui.label(
                            egui::RichText::new(format!("ID 无效：{err}"))
                                .size(11.0)
                                .color(palette.danger),
                        );
                    }
                }

                wizard_row(ui, "触发关键词", palette, |ui| {
                    if ui
                        .add_sized(
                            [ui.available_width(), 30.0],
                            plugin_singleline_input(
                                &mut wizard.keywords_text,
                                "逗号分隔，如 ts, time",
                            ),
                        )
                        .changed()
                        && !wizard.script_manually_edited
                    {
                        wizard.regenerate_default_script();
                    }
                });

                wizard_row(ui, "插件简介", palette, |ui| {
                    ui.add_sized(
                        [ui.available_width(), 30.0],
                        plugin_singleline_input(
                            &mut wizard.description,
                            "简短描述插件用途（可选）",
                        ),
                    );
                });
            });

            ui.add_space(10.0);
            card_frame(ui, palette, |ui| {
                ui.label(
                    egui::RichText::new("能力与行为")
                        .strong()
                        .size(12.5)
                        .color(palette.text_primary),
                );
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 14.0;
                    ui.horizontal(|ui| {
                        ui.label(
                            egui::RichText::new("搜索触发")
                                .size(12.0)
                                .color(palette.text_secondary),
                        );
                        toggle_switch(ui, &mut wizard.enable_search, palette);
                    });
                    ui.horizontal(|ui| {
                        ui.label(
                            egui::RichText::new("交互页面")
                                .size(12.0)
                                .color(palette.text_secondary),
                        );
                        toggle_switch(ui, &mut wizard.enable_page, palette);
                    });
                    ui.horizontal(|ui| {
                        ui.label(
                            egui::RichText::new("一键动作")
                                .size(12.0)
                                .color(palette.text_secondary),
                        );
                        toggle_switch(ui, &mut wizard.enable_action, palette);
                    });
                });
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 14.0;
                    ui.horizontal(|ui| {
                        ui.label(
                            egui::RichText::new("创建后固定到主页")
                                .size(12.0)
                                .color(palette.text_secondary),
                        );
                        toggle_switch(ui, &mut wizard.pin_after_create, palette);
                    });
                    ui.horizontal(|ui| {
                        ui.label(
                            egui::RichText::new("交互页失焦保持打开")
                                .size(12.0)
                                .color(palette.text_secondary),
                        );
                        toggle_switch(ui, &mut wizard.keep_open_on_blur, palette);
                    });
                });
            });

            ui.add_space(10.0);
            card_frame(ui, palette, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new(format!(
                            "脚本代码（{}）",
                            wizard.template.script_file_name()
                        ))
                        .strong()
                        .size(12.5)
                        .color(palette.text_primary),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if styled_button(
                            ui,
                            "wizard-reset-script",
                            [72.0, 24.0],
                            "恢复模板",
                            false,
                            palette,
                        )
                        .clicked()
                        {
                            wizard.script_manually_edited = false;
                            wizard.regenerate_default_script();
                        }
                    });
                });
                ui.add_space(6.0);
                let code_resp = ui.add(
                    egui::TextEdit::multiline(&mut wizard.script_code)
                        .font(egui::TextStyle::Monospace)
                        .desired_rows(10)
                        .desired_width(f32::INFINITY)
                        .code_editor(),
                );
                if code_resp.changed() {
                    wizard.script_manually_edited = true;
                }
            });
            ui.add_space(6.0);
        });

    action
}

pub fn render_plugin_settings_page(
    ui: &mut egui::Ui,
    editor: &mut PluginSettingsEditorState,
    palette: &ThemePalette,
) -> PluginSettingsAction {
    let mut action = PluginSettingsAction::None;

    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        if icon_action_button(
            ui,
            "plugin-cfg-back",
            egui::vec2(36.0, 36.0),
            "返回插件管理 (Esc)",
            false,
            palette,
            |painter, rect, color| {
                paint_back_icon(painter, rect.center(), rect.width() * 0.85, color)
            },
        )
        .clicked()
        {
            action = PluginSettingsAction::Back;
        }
        let title_width = (ui.available_width() - 78.0).max(120.0);
        ui.allocate_ui_with_layout(
            egui::vec2(title_width, 36.0),
            egui::Layout::centered_and_justified(egui::Direction::LeftToRight),
            |ui| {
                ui.label(
                    egui::RichText::new(format!("{} · 配置", editor.plugin_name))
                        .strong()
                        .size(16.0)
                        .color(palette.text_primary),
                );
            },
        );
        if styled_button(ui, "plugin-cfg-save", [68.0, 36.0], "保存", true, palette).clicked() {
            action = PluginSettingsAction::Save;
        }
    });

    ui.add_space(10.0);
    let scroll_h = ui.available_height().max(160.0);
    egui::ScrollArea::vertical()
        .max_height(scroll_h)
        .auto_shrink([false, false])
        .show(ui, |ui| {
            card_frame(ui, palette, |ui| {
                ui.label(
                    egui::RichText::new("插件参数")
                        .strong()
                        .size(12.5)
                        .color(palette.text_primary),
                );
                ui.add_space(6.0);
                for field in &editor.fields {
                    let label = if field.required {
                        format!("{} *", field.label)
                    } else {
                        field.label.clone()
                    };
                    ui.push_id(&field.key, |ui| {
                        wizard_row(ui, &label, palette, |ui| match field.kind {
                            PluginSettingKind::String => {
                                let mut text = editor
                                    .values
                                    .get(&field.key)
                                    .and_then(serde_json::Value::as_str)
                                    .unwrap_or_default()
                                    .to_string();
                                if ui
                                    .add_sized(
                                        [ui.available_width(), 30.0],
                                        plugin_singleline_input(&mut text, ""),
                                    )
                                    .changed()
                                {
                                    editor
                                        .values
                                        .insert(field.key.clone(), serde_json::Value::String(text));
                                }
                            }
                            PluginSettingKind::Secret => {
                                let revealed = editor.revealed_secrets.contains(&field.key);
                                let mut text = editor
                                    .values
                                    .get(&field.key)
                                    .and_then(serde_json::Value::as_str)
                                    .unwrap_or_default()
                                    .to_string();
                                ui.horizontal(|ui| {
                                    let btn_w = 50.0;
                                    let input_w = (ui.available_width() - btn_w - 6.0).max(80.0);
                                    if ui
                                        .add_sized(
                                            [input_w, 30.0],
                                            egui::TextEdit::singleline(&mut text)
                                                .password(!revealed)
                                                .margin(egui::Margin::symmetric(8.0, 4.0)),
                                        )
                                        .changed()
                                    {
                                        editor.values.insert(
                                            field.key.clone(),
                                            serde_json::Value::String(text),
                                        );
                                    }
                                    if styled_button(
                                        ui,
                                        &format!("reveal-{}", field.key),
                                        [btn_w, 30.0],
                                        if revealed { "隐藏" } else { "显示" },
                                        false,
                                        palette,
                                    )
                                    .clicked()
                                    {
                                        if revealed {
                                            editor.revealed_secrets.remove(&field.key);
                                        } else {
                                            editor.revealed_secrets.insert(field.key.clone());
                                        }
                                    }
                                });
                            }
                            PluginSettingKind::Bool => {
                                let mut value = editor
                                    .values
                                    .get(&field.key)
                                    .and_then(serde_json::Value::as_bool)
                                    .unwrap_or(false);
                                if toggle_switch(ui, &mut value, palette).changed() {
                                    editor
                                        .values
                                        .insert(field.key.clone(), serde_json::Value::Bool(value));
                                }
                            }
                            PluginSettingKind::Int => {
                                if let (Some(min), Some(max)) = (field.min, field.max) {
                                    if min >= 0 && max >= min && max <= 10_000 {
                                        let mut value = editor
                                            .values
                                            .get(&field.key)
                                            .and_then(serde_json::Value::as_i64)
                                            .unwrap_or(min)
                                            .clamp(min, max)
                                            as usize;
                                        if stepper_control(
                                            ui,
                                            &format!("int-{}", field.key),
                                            &mut value,
                                            min as usize,
                                            max as usize,
                                            1,
                                            palette,
                                        ) {
                                            editor.values.insert(
                                                field.key.clone(),
                                                serde_json::Value::Number((value as i64).into()),
                                            );
                                            editor
                                                .int_buffers
                                                .insert(field.key.clone(), value.to_string());
                                        }
                                        return;
                                    }
                                }
                                let buf = editor
                                    .int_buffers
                                    .entry(field.key.clone())
                                    .or_insert_with(|| "0".to_string());
                                if ui
                                    .add_sized(
                                        [ui.available_width(), 30.0],
                                        plugin_singleline_input(buf, "整数"),
                                    )
                                    .changed()
                                {
                                    if let Ok(parsed) = buf.trim().parse::<i64>() {
                                        editor.values.insert(
                                            field.key.clone(),
                                            serde_json::Value::Number(parsed.into()),
                                        );
                                    }
                                }
                            }
                            PluginSettingKind::Select => {
                                let mut selected = editor
                                    .values
                                    .get(&field.key)
                                    .and_then(serde_json::Value::as_str)
                                    .unwrap_or_default()
                                    .to_string();
                                egui::ComboBox::from_id_source(format!("sel-{}", field.key))
                                    .selected_text(&selected)
                                    .width(ui.available_width().min(220.0))
                                    .show_ui(ui, |ui| {
                                        for opt in &field.options {
                                            if ui
                                                .selectable_value(&mut selected, opt.clone(), opt)
                                                .changed()
                                            {
                                                editor.values.insert(
                                                    field.key.clone(),
                                                    serde_json::Value::String(selected.clone()),
                                                );
                                            }
                                        }
                                    });
                            }
                        });
                        if let Some(desc) = &field.description {
                            if !desc.trim().is_empty() {
                                ui.label(
                                    egui::RichText::new(desc)
                                        .size(11.0)
                                        .color(palette.text_muted),
                                );
                                ui.add_space(4.0);
                            }
                        }
                    });
                }
            });

            ui.add_space(10.0);
            card_frame(ui, palette, |ui| {
                ui.label(
                    egui::RichText::new("声明的宿主权限")
                        .strong()
                        .size(12.5)
                        .color(palette.text_primary),
                );
                ui.add_space(6.0);
                let perms = [
                    ("读取剪贴板", editor.permissions.clipboard_read),
                    ("写入剪贴板", editor.permissions.clipboard_write),
                    ("打开文件/链接", editor.permissions.open_path),
                    ("启动外部命令", editor.permissions.launch_exec),
                ];
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    let mut any = false;
                    for (label, allowed) in perms {
                        if allowed {
                            any = true;
                            pill_badge(ui, label, palette.accent_soft, palette.accent_text);
                        }
                    }
                    if !any {
                        ui.label(
                            egui::RichText::new("未申请额外宿主权限")
                                .size(11.5)
                                .color(palette.text_muted),
                        );
                    }
                });
            });
        });

    action
}

pub fn render_plugin_interactive_page(
    ui: &mut egui::Ui,
    ctx: &egui::Context,
    state: &mut PluginPageState,
    palette: &ThemePalette,
) -> PluginPageAction {
    let mut action = PluginPageAction::None;

    let title = state
        .page
        .as_ref()
        .and_then(|page| page.title.as_deref())
        .filter(|t| !t.trim().is_empty())
        .unwrap_or(&state.plugin_name)
        .to_string();

    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        if icon_action_button(
            ui,
            "plugin-page-back",
            egui::vec2(36.0, 36.0),
            "返回启动器 (Esc)",
            false,
            palette,
            |painter, rect, color| {
                paint_back_icon(painter, rect.center(), rect.width() * 0.85, color)
            },
        )
        .clicked()
        {
            action = PluginPageAction::Back;
        }

        let right_buttons = 2 + usize::from(state.has_settings);
        let title_width = (ui.available_width() - right_buttons as f32 * 42.0 - 8.0).max(120.0);
        ui.allocate_ui_with_layout(
            egui::vec2(title_width, 36.0),
            egui::Layout::centered_and_justified(egui::Direction::LeftToRight),
            |ui| {
                ui.label(
                    egui::RichText::new(&title)
                        .strong()
                        .size(16.0)
                        .color(palette.text_primary),
                );
            },
        );

        if icon_action_button(
            ui,
            "plugin-page-pin",
            egui::vec2(36.0, 36.0),
            if state.keep_open_on_blur {
                "失焦保持打开：已开启"
            } else {
                "失焦保持打开：已关闭"
            },
            state.keep_open_on_blur,
            palette,
            |painter, rect, color| {
                paint_pin_icon(
                    painter,
                    rect.center(),
                    rect.width() * 0.85,
                    color,
                    state.keep_open_on_blur,
                )
            },
        )
        .clicked()
        {
            action = PluginPageAction::ToggleKeepOpen;
        }

        if state.has_settings
            && icon_action_button(
                ui,
                "plugin-page-settings",
                egui::vec2(36.0, 36.0),
                "插件配置",
                false,
                palette,
                |painter, rect, color| {
                    paint_settings_icon(painter, rect.center(), rect.width() * 0.48, color)
                },
            )
            .clicked()
        {
            action = PluginPageAction::OpenSettings(state.plugin_id.clone());
        }

        if icon_action_button(
            ui,
            "plugin-page-refresh",
            egui::vec2(36.0, 36.0),
            "刷新页面",
            false,
            palette,
            |painter, rect, color| {
                paint_refresh_icon(painter, rect.center(), rect.width() * 0.50, color)
            },
        )
        .clicked()
        {
            action = PluginPageAction::Refresh;
        }
    });

    if let Some(subtitle) = state
        .page
        .as_ref()
        .and_then(|page| page.subtitle.as_deref())
        .filter(|s| !s.trim().is_empty())
    {
        ui.add_space(4.0);
        ui.label(
            egui::RichText::new(subtitle)
                .size(11.5)
                .color(palette.text_secondary),
        );
    }

    if let Some(error) = &state.error {
        ui.add_space(8.0);
        egui::Frame::none()
            .fill(with_alpha(
                palette.danger,
                if palette.dark { 28 } else { 18 },
            ))
            .rounding(Rounding::same(10.0))
            .stroke(Stroke::new(1.0, with_alpha(palette.danger, 95)))
            .inner_margin(egui::Margin::symmetric(10.0, 8.0))
            .show(ui, |ui| {
                ui.label(egui::RichText::new(error).size(12.0).color(palette.danger));
            });
    }

    ui.add_space(8.0);
    let scroll_h = ui.available_height().max(180.0);
    let blocks = state
        .page
        .as_ref()
        .map(|page| page.blocks.clone())
        .unwrap_or_default();

    egui::ScrollArea::vertical()
        .max_height(scroll_h)
        .auto_shrink([false, false])
        .show(ui, |ui| {
            if blocks.is_empty() {
                card_frame(ui, palette, |ui| {
                    ui.vertical_centered(|ui| {
                        ui.add_space(28.0);
                        let msg = if state.loading {
                            "正在加载插件页面…"
                        } else {
                            "插件未返回页面内容"
                        };
                        ui.label(
                            egui::RichText::new(msg)
                                .size(13.0)
                                .color(palette.text_muted),
                        );
                        ui.add_space(28.0);
                    });
                });
                return;
            }

            for (index, block) in blocks.iter().enumerate() {
                ui.push_id(format!("page-block-{index}"), |ui| {
                    let block_action = render_page_block(
                        ui,
                        ctx,
                        block,
                        &mut state.form_values,
                        &mut state.image_textures,
                        palette,
                    );
                    if block_action != PluginPageAction::None {
                        action = block_action;
                    }
                });
                ui.add_space(8.0);
            }
        });

    action
}

fn render_page_block(
    ui: &mut egui::Ui,
    ctx: &egui::Context,
    block: &PageBlock,
    form_values: &mut HashMap<String, serde_json::Value>,
    image_textures: &mut HashMap<String, Option<egui::TextureHandle>>,
    palette: &ThemePalette,
) -> PluginPageAction {
    let mut action = PluginPageAction::None;

    match block {
        PageBlock::Heading { text } => {
            ui.label(
                egui::RichText::new(text)
                    .strong()
                    .size(14.5)
                    .color(palette.text_primary),
            );
        }
        PageBlock::Text { text, muted } => {
            ui.label(egui::RichText::new(text).size(12.5).color(if *muted {
                palette.text_muted
            } else {
                palette.text_secondary
            }));
        }
        PageBlock::Divider => {
            let (rect, _) =
                ui.allocate_exact_size(egui::vec2(ui.available_width(), 1.0), Sense::hover());
            ui.painter().line_segment(
                [
                    egui::pos2(rect.left(), rect.center().y),
                    egui::pos2(rect.right(), rect.center().y),
                ],
                Stroke::new(1.0, palette.divider),
            );
        }
        PageBlock::Row { children } => {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                for (child_idx, child) in children.iter().enumerate() {
                    ui.push_id(format!("row-child-{child_idx}"), |ui| {
                        let child_action =
                            render_page_block(ui, ctx, child, form_values, image_textures, palette);
                        if child_action != PluginPageAction::None {
                            action = child_action;
                        }
                    });
                }
            });
        }
        PageBlock::Input {
            id,
            label,
            placeholder,
            value,
            secret,
            submit_on_enter,
        } => {
            if let Some(label) = label.as_deref().filter(|l| !l.trim().is_empty()) {
                ui.label(
                    egui::RichText::new(label)
                        .size(12.0)
                        .color(palette.text_secondary),
                );
                ui.add_space(3.0);
            }
            let mut text = form_values
                .get(id)
                .and_then(serde_json::Value::as_str)
                .unwrap_or(value)
                .to_string();
            let resp = ui.add_sized(
                [ui.available_width().min(520.0), 32.0],
                egui::TextEdit::singleline(&mut text)
                    .password(*secret)
                    .hint_text(placeholder.as_deref().unwrap_or(""))
                    .margin(egui::Margin::symmetric(8.0, 4.0)),
            );
            if resp.changed() {
                form_values.insert(id.clone(), serde_json::Value::String(text));
            }
            if *submit_on_enter
                && resp.lost_focus()
                && ui.input(|i| i.key_pressed(egui::Key::Enter))
            {
                action = PluginPageAction::EmitEvent {
                    event_id: id.clone(),
                };
            }
        }
        PageBlock::Textarea {
            id,
            label,
            placeholder,
            value,
            rows,
        } => {
            if let Some(label) = label.as_deref().filter(|l| !l.trim().is_empty()) {
                ui.label(
                    egui::RichText::new(label)
                        .size(12.0)
                        .color(palette.text_secondary),
                );
                ui.add_space(3.0);
            }
            let mut text = form_values
                .get(id)
                .and_then(serde_json::Value::as_str)
                .unwrap_or(value)
                .to_string();
            let resp = ui.add(
                egui::TextEdit::multiline(&mut text)
                    .hint_text(placeholder.as_deref().unwrap_or(""))
                    .desired_rows((*rows).clamp(2, 16))
                    .desired_width(f32::INFINITY)
                    .margin(egui::Margin::symmetric(8.0, 6.0)),
            );
            if resp.changed() {
                form_values.insert(id.clone(), serde_json::Value::String(text));
            }
        }
        PageBlock::Select {
            id,
            label,
            value,
            options,
            submit_on_change,
        } => {
            ui.horizontal(|ui| {
                if let Some(label) = label.as_deref().filter(|l| !l.trim().is_empty()) {
                    ui.label(
                        egui::RichText::new(label)
                            .size(12.0)
                            .color(palette.text_secondary),
                    );
                }
                let mut current = form_values
                    .get(id)
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or(value)
                    .to_string();
                let current_label = options
                    .iter()
                    .find(|opt| opt.value == current)
                    .map(|opt| opt.label.as_str())
                    .unwrap_or(&current)
                    .to_string();
                let mut changed = false;
                egui::ComboBox::from_id_source(format!("page-select-{id}"))
                    .selected_text(current_label)
                    .width(156.0)
                    .show_ui(ui, |ui| {
                        for opt in options {
                            if ui
                                .selectable_value(&mut current, opt.value.clone(), &opt.label)
                                .changed()
                            {
                                changed = true;
                            }
                        }
                    });
                if changed {
                    form_values.insert(id.clone(), serde_json::Value::String(current));
                    if *submit_on_change {
                        action = PluginPageAction::EmitEvent {
                            event_id: id.clone(),
                        };
                    }
                }
            });
        }
        PageBlock::Toggle {
            id,
            label,
            value,
            submit_on_change,
        } => {
            ui.horizontal(|ui| {
                let mut current = form_values
                    .get(id)
                    .and_then(serde_json::Value::as_bool)
                    .unwrap_or(*value);
                if toggle_switch(ui, &mut current, palette).changed() {
                    form_values.insert(id.clone(), serde_json::Value::Bool(current));
                    if *submit_on_change {
                        action = PluginPageAction::EmitEvent {
                            event_id: id.clone(),
                        };
                    }
                }
                ui.label(
                    egui::RichText::new(label)
                        .size(12.5)
                        .color(palette.text_primary),
                );
            });
        }
        PageBlock::Button { id, label, style } => {
            let width = (label.chars().count() as f32 * 13.0 + 28.0).clamp(74.0, 200.0);
            let primary = matches!(style, ButtonStyle::Primary);
            let resp = if matches!(style, ButtonStyle::Danger) {
                danger_button(ui, &format!("page-btn-{id}"), [width, 32.0], label, palette)
            } else {
                styled_button(
                    ui,
                    &format!("page-btn-{id}"),
                    [width, 32.0],
                    label,
                    primary,
                    palette,
                )
            };
            if resp.clicked() {
                action = PluginPageAction::EmitEvent {
                    event_id: id.clone(),
                };
            }
        }
        PageBlock::Output {
            id: _,
            label,
            text,
            copyable,
            monospace,
        } => {
            card_frame(ui, palette, |ui| {
                ui.horizontal(|ui| {
                    if let Some(label) = label.as_deref().filter(|l| !l.trim().is_empty()) {
                        ui.label(
                            egui::RichText::new(label)
                                .strong()
                                .size(12.0)
                                .color(palette.text_secondary),
                        );
                    }
                    if *copyable && !text.is_empty() {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if styled_button(
                                ui,
                                "output-copy",
                                [58.0, 24.0],
                                "复制",
                                false,
                                palette,
                            )
                            .clicked()
                            {
                                action = PluginPageAction::CopyText(text.clone());
                            }
                        });
                    }
                });
                ui.add_space(4.0);
                let mut readonly = text.clone();
                let mut edit = egui::TextEdit::multiline(&mut readonly)
                    .desired_width(f32::INFINITY)
                    .desired_rows(text.lines().count().clamp(2, 10))
                    .frame(false)
                    .interactive(true);
                if *monospace {
                    edit = edit.font(egui::TextStyle::Monospace);
                }
                ui.add(edit);
            });
        }
        PageBlock::KvList { items } => {
            card_frame(ui, palette, |ui| {
                for (idx, item) in items.iter().enumerate() {
                    if idx > 0 {
                        ui.separator();
                    }
                    ui.horizontal(|ui| {
                        ui.label(
                            egui::RichText::new(&item.key)
                                .size(12.0)
                                .color(palette.text_secondary),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if item.copyable
                                && icon_action_button(
                                    ui,
                                    &format!("kv-copy-{idx}"),
                                    egui::vec2(24.0, 24.0),
                                    "复制",
                                    false,
                                    palette,
                                    paint_copy_icon,
                                )
                                .clicked()
                            {
                                action = PluginPageAction::CopyText(item.value.clone());
                            }
                            ui.label(
                                egui::RichText::new(&item.value)
                                    .strong()
                                    .size(12.0)
                                    .color(palette.text_primary),
                            );
                        });
                    });
                }
            });
        }
        PageBlock::Image {
            path,
            caption,
            max_height,
        } => {
            let texture = resolve_page_image_texture(ctx, path, image_textures);
            card_frame(ui, palette, |ui| {
                if let Some(texture) = texture {
                    let max_h = max_height.unwrap_or(220.0).clamp(48.0, 360.0);
                    let max_w = ui.available_width();
                    let size = texture.size_vec2();
                    let scale = (max_w / size.x).min(max_h / size.y).min(1.0);
                    ui.image((texture.id(), size * scale));
                } else {
                    ui.label(
                        egui::RichText::new(format!("无法加载图片：{path}"))
                            .size(11.5)
                            .color(palette.text_muted),
                    );
                }
                if let Some(caption) = caption.as_deref().filter(|c| !c.trim().is_empty()) {
                    ui.add_space(4.0);
                    ui.label(
                        egui::RichText::new(caption)
                            .size(11.0)
                            .color(palette.text_secondary),
                    );
                }
            });
        }
        PageBlock::List { items } => {
            for (idx, item) in items.iter().enumerate() {
                ui.push_id(format!("page-list-{idx}"), |ui| {
                    let resp = plugin_result_row(ui, item, "", false, palette);
                    if resp.clicked() {
                        action = PluginPageAction::TriggerAction(item.primary_action.clone());
                    }
                    if !item.secondary_actions.is_empty() {
                        resp.context_menu(|ui| {
                            for sec in &item.secondary_actions {
                                if ui.button(&sec.label).clicked() {
                                    action = PluginPageAction::TriggerAction(sec.action.clone());
                                    ui.close_menu();
                                }
                            }
                        });
                    }
                });
                ui.add_space(5.0);
            }
        }
    }

    action
}

pub fn plugin_match_row(
    ui: &mut egui::Ui,
    plugin: &LoadedPlugin,
    texture: Option<&egui::TextureHandle>,
    query: &str,
    selected: bool,
    palette: &ThemePalette,
) -> egui::Response {
    let width = ui.available_width();
    let height = 48.0;
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, height), Sense::click());
    let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);

    if ui.is_rect_visible(rect) {
        let hover_t =
            ui.ctx()
                .animate_bool_with_time(response.id.with("hover"), response.hovered(), 0.12);
        let (fill, stroke) = plugin_row_visuals(hover_t, selected, palette);
        ui.painter().rect(rect, Rounding::same(11.0), fill, stroke);
        if selected {
            let indicator = egui::Rect::from_min_max(
                egui::pos2(rect.left() + 2.5, rect.top() + 10.0),
                egui::pos2(rect.left() + 5.5, rect.bottom() - 10.0),
            );
            ui.painter()
                .rect_filled(indicator, Rounding::same(2.0), palette.accent);
        }

        let icon_rect = egui::Rect::from_center_size(
            egui::pos2(rect.left() + 27.0, rect.center().y),
            egui::vec2(32.0, 32.0),
        );
        if let Some(texture) = texture {
            let size = texture.size_vec2();
            let scale = (icon_rect.width() / size.x)
                .min(icon_rect.height() / size.y)
                .min(1.0);
            let image_rect = egui::Rect::from_center_size(icon_rect.center(), size * scale);
            ui.painter().image(
                texture.id(),
                image_rect,
                egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0)),
                Color32::WHITE,
            );
        } else {
            let (badge_bg, badge_fg) = palette.soft_badge_colors(plugin.name());
            ui.painter()
                .rect_filled(icon_rect, Rounding::same(9.0), badge_bg);
            paint_plugin_icon(ui.painter(), icon_rect.shrink(6.0), badge_fg);
        }

        let right_badge = plugin
            .primary_keyword()
            .map(|kw| format!("{kw} ␣"))
            .unwrap_or_else(|| "插件".to_string());
        let badge_w = (right_badge.chars().count() as f32 * 8.0 + 16.0).clamp(40.0, 88.0);
        let badge_rect = egui::Rect::from_center_size(
            egui::pos2(rect.right() - 12.0 - badge_w * 0.5, rect.center().y),
            egui::vec2(badge_w, 22.0),
        );
        ui.painter()
            .rect_filled(badge_rect, Rounding::same(6.0), palette.badge_bg);
        ui.painter().text(
            badge_rect.center(),
            egui::Align2::CENTER_CENTER,
            &right_badge,
            FontId::proportional(10.5),
            palette.badge_text,
        );

        let text_max_w = (rect.width() - 78.0 - badge_w).max(40.0);
        let title_font = FontId::proportional(12.5);
        let elided_name = elide_text_to_width(ui, plugin.name(), &title_font, text_max_w);
        let title_job = highlighted_layout_job(
            &elided_name,
            query,
            title_font,
            palette.text_primary,
            palette.accent_text,
            palette.accent_soft,
        );
        let title_galley = ui.fonts(|fonts| fonts.layout_job(title_job));
        ui.painter().galley(
            egui::pos2(
                rect.left() + 54.0,
                rect.top() + 16.5 - title_galley.size().y * 0.5,
            ),
            title_galley,
            palette.text_primary,
        );

        let sub = if !plugin.manifest.description.is_empty() {
            plugin.manifest.description.clone()
        } else {
            plugin.manifest.capability_labels().join(" · ")
        };
        let sub_font = FontId::proportional(10.5);
        let elided_sub = elide_text_to_width(ui, &sub, &sub_font, text_max_w);
        ui.painter().text(
            egui::pos2(rect.left() + 54.0, rect.top() + 33.5),
            egui::Align2::LEFT_CENTER,
            elided_sub,
            sub_font,
            palette.text_secondary,
        );
    }

    response
}

pub fn plugin_result_row(
    ui: &mut egui::Ui,
    item: &PluginResultItem,
    query: &str,
    selected: bool,
    palette: &ThemePalette,
) -> egui::Response {
    let width = ui.available_width();
    let height = 48.0;
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, height), Sense::click());
    let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);

    if ui.is_rect_visible(rect) {
        let hover_t =
            ui.ctx()
                .animate_bool_with_time(response.id.with("hover"), response.hovered(), 0.12);
        let (fill, stroke) = plugin_row_visuals(hover_t, selected, palette);
        ui.painter().rect(rect, Rounding::same(11.0), fill, stroke);
        if selected {
            let indicator = egui::Rect::from_min_max(
                egui::pos2(rect.left() + 2.5, rect.top() + 10.0),
                egui::pos2(rect.left() + 5.5, rect.bottom() - 10.0),
            );
            ui.painter()
                .rect_filled(indicator, Rounding::same(2.0), palette.accent);
        }

        let badge_text = item
            .badge
            .as_deref()
            .map(str::trim)
            .filter(|b| !b.is_empty())
            .unwrap_or("插件");
        let short_badge: String = badge_text.chars().take(4).collect();
        let icon_rect = egui::Rect::from_center_size(
            egui::pos2(rect.left() + 27.0, rect.center().y),
            egui::vec2(32.0, 32.0),
        );
        let (badge_bg, badge_fg) = palette.soft_badge_colors(badge_text);
        ui.painter()
            .rect_filled(icon_rect, Rounding::same(9.0), badge_bg);
        ui.painter().text(
            icon_rect.center(),
            egui::Align2::CENTER_CENTER,
            &short_badge,
            FontId::proportional(if short_badge.chars().count() <= 2 {
                11.0
            } else {
                9.0
            }),
            badge_fg,
        );

        let text_max_w = (rect.width() - 66.0).max(40.0);
        let title_font = FontId::proportional(12.5);
        let elided_title = elide_text_to_width(ui, &item.title, &title_font, text_max_w);
        let title_job = highlighted_layout_job(
            &elided_title,
            query,
            title_font,
            palette.text_primary,
            palette.accent_text,
            palette.accent_soft,
        );
        let title_galley = ui.fonts(|fonts| fonts.layout_job(title_job));
        let title_y = if item
            .subtitle
            .as_deref()
            .is_some_and(|s| !s.trim().is_empty())
        {
            rect.top() + 16.5 - title_galley.size().y * 0.5
        } else {
            rect.center().y - title_galley.size().y * 0.5
        };
        ui.painter().galley(
            egui::pos2(rect.left() + 54.0, title_y),
            title_galley,
            palette.text_primary,
        );

        if let Some(subtitle) = item.subtitle.as_deref().filter(|s| !s.trim().is_empty()) {
            let sub_font = FontId::proportional(10.5);
            let elided_sub = elide_text_to_width(ui, subtitle, &sub_font, text_max_w);
            ui.painter().text(
                egui::pos2(rect.left() + 54.0, rect.top() + 33.5),
                egui::Align2::LEFT_CENTER,
                elided_sub,
                sub_font,
                palette.text_secondary,
            );
        }
    }

    response
}

fn resolve_page_image_texture<'a>(
    ctx: &egui::Context,
    path: &str,
    cache: &'a mut HashMap<String, Option<egui::TextureHandle>>,
) -> Option<&'a egui::TextureHandle> {
    if !cache.contains_key(path) {
        let handle = load_page_image(Path::new(path)).map(|color_img| {
            ctx.load_texture(
                format!("plugin-page-img-{path}"),
                color_img,
                egui::TextureOptions::LINEAR,
            )
        });
        cache.insert(path.to_string(), handle);
    }
    cache.get(path).and_then(Option::as_ref)
}

fn load_page_image(path: &Path) -> Option<egui::ColorImage> {
    let img = image::open(path).ok()?;
    let resized = img.thumbnail(800, 600).to_rgba8();
    let (w, h) = resized.dimensions();
    Some(egui::ColorImage::from_rgba_unmultiplied(
        [w as usize, h as usize],
        resized.as_raw(),
    ))
}

fn card_frame(ui: &mut egui::Ui, palette: &ThemePalette, add_contents: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::none()
        .fill(palette.surface)
        .rounding(Rounding::same(12.0))
        .stroke(Stroke::NONE)
        .inner_margin(egui::Margin::symmetric(12.0, 10.0))
        .show(ui, add_contents);
}

fn wizard_row(
    ui: &mut egui::Ui,
    label: &str,
    palette: &ThemePalette,
    add_control: impl FnOnce(&mut egui::Ui),
) {
    ui.horizontal(|ui| {
        ui.allocate_ui_with_layout(
            egui::vec2(96.0, 32.0),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.label(
                    egui::RichText::new(label)
                        .size(12.0)
                        .color(palette.text_secondary),
                );
            },
        );
        ui.allocate_ui_with_layout(
            egui::vec2(ui.available_width(), 32.0),
            egui::Layout::left_to_right(egui::Align::Center),
            add_control,
        );
    });
    ui.add_space(4.0);
}

fn plugin_singleline_input<'a>(value: &'a mut String, hint: &'a str) -> egui::TextEdit<'a> {
    egui::TextEdit::singleline(value)
        .hint_text(hint)
        .font(egui::TextStyle::Body)
        .vertical_align(egui::Align::Center)
        .margin(egui::Margin::symmetric(8.0, 4.0))
}

fn pill_badge(ui: &mut egui::Ui, text: &str, bg: Color32, fg: Color32) {
    egui::Frame::none()
        .fill(bg)
        .rounding(Rounding::same(6.0))
        .inner_margin(egui::Margin::symmetric(6.0, 2.0))
        .show(ui, |ui| {
            ui.label(egui::RichText::new(text).size(10.0).color(fg));
        });
}

fn danger_button(
    ui: &mut egui::Ui,
    id_salt: &str,
    size: [f32; 2],
    label: &str,
    palette: &ThemePalette,
) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(egui::vec2(size[0], size[1]), Sense::click());
    let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
    let hover_t =
        ui.ctx()
            .animate_bool_with_time(ui.make_persistent_id(id_salt), response.hovered(), 0.12);
    if ui.is_rect_visible(rect) {
        let fill = lerp_color(
            with_alpha(palette.danger, 28),
            with_alpha(palette.danger, 52),
            hover_t,
        );
        ui.painter()
            .rect_filled(rect, Rounding::same(9.0), fill);
        ui.painter().text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            label,
            FontId::proportional(13.0),
            palette.danger,
        );
    }
    response
}

fn plugin_row_visuals(hover_t: f32, selected: bool, palette: &ThemePalette) -> (Color32, Stroke) {
    if selected {
        return (palette.accent_soft, Stroke::NONE);
    }
    let fill = lerp_color(palette.surface, palette.surface_hover, hover_t);
    (fill, Stroke::NONE)
}

fn first_char_badge(name: &str) -> String {
    name.trim()
        .chars()
        .next()
        .map(|ch| ch.to_uppercase().to_string())
        .unwrap_or_else(|| "P".to_string())
}
