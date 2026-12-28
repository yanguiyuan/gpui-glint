use super::{PluginWorkspaceExtensions, registry::RegistryState};
use crate::{
    AGENT_TOOL, Approval, EDITOR_ACTION, LANGUAGE_SERVER, MANAGED_APP, MAX_SETTING_VALUE, Plugin,
    PluginHost, SYNTAX_LANGUAGE, TEXT_TRANSFORM, WEB_SIDEBAR, WEB_TWEAK, plugin_setting_configs,
    plugins_directory, registry_store,
};
use glint_plugin_registry::{Release, Source};
use gpui::{
    AnyView, App, Context, Entity, FocusHandle, FontWeight, Render, SharedString, Subscription,
    Window, div, prelude::*, px, rgb,
};
use gpui_glint::{
    components::{
        Button, ButtonKind, ButtonSize, Icon, SegmentOption, SegmentedControl, ShellRenderer,
        Switch, TagBadge, TagBadgeKind, TextEntry, Toast, ToastHost, ToastKind, WorkspaceSlots,
        WorkspaceStatusBar, plugin_card_details, plugin_details_back, plugin_group,
        plugin_meta_item, plugin_row, plugin_section_title, plugin_setting_card, plugin_summary,
    },
    theme::ThemePreset,
};
use std::{cell::RefCell, collections::HashMap};

pub struct RegistrySnapshot {
    pub sources: Vec<Source>,
    pub releases: Vec<(Source, Release)>,
    pub running: bool,
    pub message: Option<String>,
}

struct SettingEntry {
    entry: Entity<TextEntry>,
    _subscriptions: Vec<Subscription>,
}

pub struct PluginWorkspace {
    pub(super) host: Entity<PluginHost>,
    pub(super) theme: ThemePreset,
    pub(super) host_shell: Option<ShellRenderer>,
    pub(super) show_agent_approval: bool,
    pub(super) manager_tab: usize,
    pub(super) selected_detail: Option<String>,
    pub(super) host_detail: bool,
    pub(super) host_plugin_panel: Option<AnyView>,
    pub(super) toasts: Entity<ToastHost>,
    pub(super) notice: String,
    setting_entries: RefCell<HashMap<String, SettingEntry>>,
    pub(crate) registry: RegistryState,
    pub(super) extensions: PluginWorkspaceExtensions,
    pub(super) focus: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

impl PluginWorkspace {
    pub fn new(
        host: Entity<PluginHost>,
        theme: ThemePreset,
        extensions: PluginWorkspaceExtensions,
        cx: &mut Context<Self>,
    ) -> Self {
        let toasts = cx.new(|_| ToastHost::new().theme(theme));
        let (registry, registry_sub) = RegistryState::new(cx);
        let host_sub = cx.observe(&host, |_, _, cx| cx.notify());
        let focus = cx.focus_handle();
        Self {
            host,
            theme,
            host_shell: None,
            show_agent_approval: false,
            manager_tab: 0,
            selected_detail: None,
            host_detail: false,
            host_plugin_panel: None,
            toasts,
            notice: String::new(),
            setting_entries: Default::default(),
            registry,
            extensions,
            focus,
            _subscriptions: vec![registry_sub, host_sub],
        }
    }

    pub(super) fn entry(
        value: &str,
        placeholder: &str,
        cx: &mut Context<Self>,
    ) -> Entity<TextEntry> {
        cx.new(|cx| TextEntry::new(cx, placeholder.to_owned(), value.to_owned()).font_size(12.))
    }

    pub fn set_host_shell(&mut self, shell: ShellRenderer) {
        self.host_shell = Some(shell);
    }

    pub fn set_theme(&mut self, theme: ThemePreset, cx: &mut Context<Self>) {
        if self.theme != theme {
            self.theme = theme;
            self.toasts.update(cx, |host, cx| host.set_theme(theme, cx));
            cx.notify();
        }
    }

    pub fn set_show_agent_approval(&mut self, show: bool) {
        self.show_agent_approval = show;
    }

    pub fn set_host_plugin_panel(&mut self, panel: AnyView) {
        self.host_plugin_panel = Some(panel);
    }

    pub fn set_host_plugin_detail(&mut self, open: bool, cx: &mut Context<Self>) {
        self.host_detail = open;
        cx.notify();
    }

    pub fn manager_tab(&self) -> usize {
        self.manager_tab
    }

    pub fn set_manager_tab(&mut self, tab: usize, cx: &mut Context<Self>) {
        self.manager_tab = tab;
        self.selected_detail = None;
        cx.notify();
    }

    pub fn selected_detail(&self) -> Option<&str> {
        self.selected_detail.as_deref()
    }

    pub fn set_selected_detail(&mut self, id: Option<String>, cx: &mut Context<Self>) {
        self.selected_detail = id;
        cx.notify();
    }

    pub fn set_extensions(&mut self, extensions: PluginWorkspaceExtensions, cx: &mut Context<Self>) {
        self.extensions = extensions;
        cx.notify();
    }

    pub fn open(&mut self, cx: &mut Context<Self>) {
        self.host.update(cx, |host, cx| host.reload_catalog(cx));
        cx.notify();
    }

    pub fn registry_snapshot(&self) -> RegistrySnapshot {
        RegistrySnapshot {
            sources: self.registry.sources.clone(),
            releases: self.registry.releases.clone(),
            running: self.registry.task.is_some(),
            message: self.registry.message.clone(),
        }
    }

    pub fn is_registry_running(&self) -> bool {
        self.registry.task.is_some()
    }

    pub fn set_registry_sources(&mut self, sources: Vec<Source>, removed: Option<&str>, cx: &mut Context<Self>) {
        if let Some(name) = removed {
            self.registry.releases.retain(|(s, _)| s.name != name);
        }
        self.registry.sources = sources;
        cx.notify();
    }

    pub fn trigger_registry_refresh(&mut self, cx: &mut Context<Self>) {
        self.refresh_registry(cx);
    }

    pub fn run_registry_operation(
        &mut self,
        work: impl FnOnce() -> Result<Vec<(Source, Release)>, String> + Send + 'static,
        refresh_plugins: bool,
        cx: &mut Context<Self>,
    ) {
        self.registry_operation(work, refresh_plugins, cx);
    }

    pub fn install_local_plugin(&mut self, cx: &mut Context<Self>) {
        let picker = cx.prompt_for_paths(gpui::PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("选择本地插件目录（包含 glint-plugin.json）".into()),
        });
        let bundled_ids = self.host.read(cx).bundled_ids().to_vec();
        let validator = self.host.read(cx).validator().clone();
        cx.spawn(async move |this, cx| {
            let result = async {
                let paths = picker
                    .await
                    .map_err(|e| e.to_string())?
                    .map_err(|e| e.to_string())?;
                let Some(path) = paths.and_then(|paths| paths.into_iter().next()) else {
                    return Ok(None);
                };
                cx.background_executor()
                    .spawn(async move {
                        crate::install_local_plugin(&path, &bundled_ids, validator.as_ref())
                    })
                    .await
                    .map(Some)
            }
            .await;
            let _ = this.update(cx, |this, cx| match result {
                Ok(Some(plugin)) => {
                    let message = format!(
                        "已安装本地插件：{} v{}",
                        plugin.manifest.name, plugin.manifest.version
                    );
                    this.host.update(cx, |host, cx| host.reload_catalog(cx));
                    this.notice = message.clone();
                    this.toasts.update(cx, |host, cx| {
                        host.push(
                            Toast::new("本地插件安装成功")
                                .kind(ToastKind::Success)
                                .description(message)
                                .duration(Some(std::time::Duration::from_secs(6))),
                            cx,
                        );
                    });
                    cx.notify();
                }
                Ok(None) => {}
                Err(error) => {
                    this.notice = format!("安装本地插件失败：{error}");
                    this.toasts.update(cx, |host, cx| {
                        host.push(
                            Toast::new("安装本地插件失败")
                                .kind(ToastKind::Error)
                                .description(error)
                                .duration(Some(std::time::Duration::from_secs(8))),
                            cx,
                        );
                    });
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn custom_setting_entry(
        &self,
        key: &str,
        default: &str,
        placeholder: &str,
        label: String,
        cx: &mut Context<Self>,
    ) -> Entity<TextEntry> {
        let mut cache = self.setting_entries.borrow_mut();
        if let Some(cached) = cache.get(key) {
            return cached.entry.clone();
        }
        let current = self
            .host
            .read(cx)
            .settings()
            .get(key)
            .cloned()
            .unwrap_or_else(|| default.to_owned());
        let entry = Self::entry(&current, placeholder, cx);
        let watched = key.to_owned();
        let fallback = default.to_owned();
        let subscriptions = vec![cx.observe(&entry, move |this, entry, cx| {
            let typed = entry.read(cx).value().trim().to_owned();
            let value = if typed.is_empty() || typed == fallback {
                String::new()
            } else {
                typed
            };
            if value.len() > MAX_SETTING_VALUE {
                this.notice = format!("{label}不能超过 {MAX_SETTING_VALUE} 个字符");
                cx.notify();
                return;
            }
            if this.host.read(cx).settings().get(&watched).map(String::as_str)
                == (!value.is_empty()).then_some(value.as_str())
            {
                return;
            }
            let result = this
                .host
                .update(cx, |host, cx| host.set_plugin_setting(&watched, &value, cx));
            match result {
                Ok(()) => {
                    this.notice = if value.is_empty() {
                        format!("{label}已恢复默认")
                    } else {
                        format!("{label}已保存")
                    };
                }
                Err(error) => {
                    this.notice = error.clone();
                    this.host.update(cx, |host, cx| host.push_error(error, cx));
                }
            }
            cx.notify();
        })];
        cache.insert(
            key.to_owned(),
            SettingEntry {
                entry: entry.clone(),
                _subscriptions: subscriptions,
            },
        );
        entry
    }

    fn origin_label(plugin: &Plugin, host: &PluginHost) -> &'static str {
        if plugin.origin.is_some() {
            "远程"
        } else if host.is_bundled(plugin) {
            "内置"
        } else {
            "本地"
        }
    }

    fn metadata_badge(label: impl Into<SharedString>, theme: ThemePreset) -> gpui::Div {
        TagBadge::new(label)
            .kind(TagBadgeKind::Metadata)
            .theme(theme)
            .render()
    }

    fn action_badge(label: &'static str, enabled: bool, theme: ThemePreset) -> gpui::Div {
        if enabled {
            TagBadge::new(label)
                .kind(TagBadgeKind::RealData)
                .compact()
                .theme(theme)
                .render()
        } else {
            Self::metadata_badge(label, theme)
        }
    }

    fn build_header(&self, showing_detail: bool, cx: &mut Context<Self>) -> gpui::Div {
        let owner = cx.entity().downgrade();
        let p = self.theme.palette();
        div()
            .h(px(52.))
            .flex_shrink_0()
            .px_5()
            .flex()
            .items_center()
            .border_b_1()
            .border_color(rgb(p.border))
            .child(
                div()
                    .flex_shrink_0()
                    .mr_4()
                    .font_weight(FontWeight::MEDIUM)
                    .child("插件管理"),
            )
            .when(!showing_detail, |header| {
                header.child(
                    SegmentedControl::new([
                        SegmentOption::new("已安装插件"),
                        SegmentOption::new("插件源"),
                    ])
                    .id("plugin-manager-sections")
                    .selected(self.manager_tab)
                    .theme(self.theme)
                    .on_change(move |index, _, cx| {
                        let _ = owner.update(cx, |this, cx| {
                            this.manager_tab = index;
                            this.selected_detail = None;
                            cx.notify();
                        });
                    })
                    .render()
                    .debug_selector(|| "plugin-manager-sections".into()),
                )
            })
            .child(div().flex_1())
            .when_some(self.extensions.on_close.clone(), |header, on_close| {
                header.child(
                    Button::new(self.extensions.close_label.clone())
                        .kind(ButtonKind::Plain)
                        .size(ButtonSize::Mini)
                        .theme(self.theme)
                        .render()
                        .debug_selector(|| "close-plugin-manager".into())
                        .on_click(move |_, window, cx| on_close(window, cx)),
                )
            })
    }

    fn build_body(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (gpui::Div, bool) {
        let p = self.theme.palette();
        let host = self.host.read(cx);
        let catalog = host.catalog().to_vec();
        let errors = host.errors().to_vec();
        let approved_agent = host.approved_agent().clone();
        let selected = self
            .selected_detail
            .as_deref()
            .filter(|id| catalog.iter().any(|plugin| plugin.identity() == *id));
        let showing_detail = self.manager_tab == 0 && (selected.is_some() || self.host_detail);
        let mut body = div().w_full().flex().flex_col().gap_3();
        if showing_detail {
            body = body
                .max_w(px(960.))
                .mx_auto()
                .gap_4()
                .debug_selector(|| "plugin-detail-layout".into());
        }
        if self.manager_tab == 1 {
            body = body.child(self.registry_configuration(cx));
        } else if self.host_detail {
            body = body.children(self.host_plugin_panel.clone());
        } else {
            if selected.is_none() {
                body = body
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(format!("已安装 · {} 个版本", catalog.len()))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        Button::new("安装本地插件")
                                            .icon(Icon::FolderOpen)
                                            .kind(ButtonKind::Plain)
                                            .size(ButtonSize::Small)
                                            .theme(self.theme)
                                            .render()
                                            .debug_selector(|| "plugin-install-local".into())
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.install_local_plugin(cx);
                                            })),
                                    )
                                    .child(
                                        Button::new("刷新已安装插件")
                                            .kind(ButtonKind::Plain)
                                            .size(ButtonSize::Small)
                                            .theme(self.theme)
                                            .render()
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.host
                                                    .update(cx, |host, cx| host.reload_catalog(cx));
                                                cx.notify();
                                            })),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(rgb(p.text_muted))
                            .child("插件开关对所有工作区生效。禁用后保留绑定配置。"),
                    );
            } else {
                body = body.child(
                    div().flex().child(
                        plugin_details_back(self.theme)
                            .debug_selector(|| "plugin-detail-back".into())
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.selected_detail = None;
                                cx.notify();
                            })),
                    ),
                );
            }
            for (kind, label) in [
                ("内置", "内置插件"),
                ("本地", "本地插件"),
                ("远程", "远程插件"),
            ] {
                let mut group = plugin_group(label);
                let mut has_rows = false;
                for plugin in &catalog {
                    if Self::origin_label(plugin, self.host.read(cx)) != kind {
                        continue;
                    }
                    let id = plugin.identity();
                    if selected.is_some_and(|sel| sel != id) {
                        continue;
                    }
                    let enabled = self.host.read(cx).plugin_enabled(plugin);
                    let details_id = id.clone();
                    let toggle_id = id.clone();
                    let toggle_owner = cx.entity().downgrade();
                    let mut badges = vec![
                        SharedString::from(format!("v{}", plugin.manifest.version)),
                        Self::origin_label(plugin, self.host.read(cx)).into(),
                    ];
                    if let Some(extra_badges) = &self.extensions.extra_badges {
                        badges.extend(extra_badges(plugin, cx as &App));
                    }
                    let has_kind = |k: &str| {
                        plugin
                            .manifest
                            .contributions
                            .iter()
                            .any(|item| item.kind == k)
                    };
                    if has_kind("websocket.message.decode") {
                        badges.push("事件解密".into());
                    }
                    if has_kind("response.header.action") && selected.is_none() {
                        badges.push("响应头动作".into());
                    }
                    if has_kind("oauth.preset") {
                        badges.push("授权预设".into());
                    }
                    if has_kind("request.presigned-upload") {
                        badges.push("快速上传".into());
                    }
                    if has_kind("collection.import") {
                        badges.push("集合导入".into());
                    }
                    if has_kind(SYNTAX_LANGUAGE) {
                        badges.push("语法高亮".into());
                    }
                    if has_kind(LANGUAGE_SERVER) {
                        badges.push("语言服务".into());
                    }
                    if has_kind(TEXT_TRANSFORM) {
                        badges.push("文本格式化".into());
                    }
                    if has_kind(MANAGED_APP) {
                        badges.push("应用管理".into());
                    }
                    if has_kind(WEB_TWEAK) {
                        badges.push("网页微调".into());
                    }
                    if has_kind(WEB_SIDEBAR) {
                        badges.push("网页侧栏".into());
                    }
                    if has_kind(EDITOR_ACTION) {
                        badges.push("编辑器右键".into());
                    }
                    let toggle = Switch::new("")
                        .checked(enabled)
                        .theme(self.theme)
                        .on_change(move |enabled, _, cx| {
                            let _ = toggle_owner.update(cx, |this, cx| {
                                let res = this.host.update(cx, |host, cx| {
                                    host.set_plugin_enabled(&toggle_id, enabled, cx)
                                });
                                if let Err(error) = res {
                                    this.notice = error.clone();
                                    this.host.update(cx, |host, cx| host.push_error(error, cx));
                                    cx.notify();
                                }
                            });
                        })
                        .render()
                        .id(format!("plugin-enabled-{id}"))
                        .debug_selector({
                            let id = id.clone();
                            move || format!("plugin-enabled-{id}")
                        });
                    let description = if has_kind("oauth.preset") {
                        "在 OAuth 2.0 中选择授权预设"
                    } else if has_kind("websocket.message.decode") {
                        "解密 WebSocket 事件消息"
                    } else if has_kind(AGENT_TOOL) {
                        "向 Agent 提供可调用工具"
                    } else if has_kind("response.header.action") {
                        "在响应头右键菜单执行动作"
                    } else if has_kind("request.presigned-upload") {
                        "选择本地文件并自动完成预签名上传"
                    } else if has_kind("collection.import") {
                        "从外部格式导入请求集合"
                    } else if has_kind(SYNTAX_LANGUAGE) && has_kind(LANGUAGE_SERVER) {
                        "提供代码语法高亮与语言服务符号跳转"
                    } else if has_kind(SYNTAX_LANGUAGE) {
                        "为文件预览、代码块与 Diff 提供语言语法高亮"
                    } else if has_kind(LANGUAGE_SERVER) {
                        "为项目文件提供语言服务符号跳转与引用查找"
                    } else if has_kind(TEXT_TRANSFORM) {
                        "在输入框与编辑器选中文本右键菜单中提供文本格式化转换"
                    } else if has_kind(MANAGED_APP) {
                        "向应用管理添加可安装、更新和卸载的开发工具"
                    } else if has_kind(WEB_TWEAK) {
                        "对挂载的 Web 应用注入自定义样式、DOM 增强脚本与工具栏动作"
                    } else if has_kind(WEB_SIDEBAR) {
                        "在挂载的 Web 应用右侧展示原生扩展侧栏"
                    } else if has_kind(EDITOR_ACTION) {
                        "在项目代码编辑器右键菜单中添加自定义快捷动作"
                    } else {
                        "在请求发送前执行动作"
                    };
                    let summary = plugin_summary(
                        plugin.manifest.name.clone(),
                        badges,
                        description,
                        self.theme,
                    );
                    if selected.is_none() {
                        has_rows = true;
                        group = group.child(plugin_row(
                            summary
                                .id(format!("installed-{id}"))
                                .debug_selector(move || format!("plugin-row-{details_id}"))
                                .cursor_pointer()
                                .hover(|style| style.bg(rgb(p.panel)))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.selected_detail = Some(id.clone());
                                    cx.notify();
                                })),
                            toggle,
                        ));
                        continue;
                    }
                    let extensions = if plugin.manifest.contributions.is_empty() {
                        plugin.manifest.hooks.iter().cloned().collect::<Vec<_>>()
                    } else {
                        plugin
                            .manifest
                            .contributions
                            .iter()
                            .map(|c| c.kind.clone())
                            .collect::<std::collections::BTreeSet<_>>()
                            .into_iter()
                            .collect()
                    }
                    .join(" · ");
                    let capabilities = if plugin.manifest.capabilities.is_empty() {
                        "无".to_owned()
                    } else {
                        plugin
                            .manifest
                            .capabilities
                            .iter()
                            .cloned()
                            .collect::<Vec<_>>()
                            .join(" · ")
                    };
                    let metadata = plugin_card_details(self.theme)
                        .bg(rgb(p.surface_subtle))
                        .child(
                            div()
                                .text_size(px(11.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rgb(p.text))
                                .child("插件信息"),
                        )
                        .child(
                            plugin_meta_item("插件 ID", plugin.manifest.id.clone(), self.theme)
                                .debug_selector({
                                    let id = id.clone();
                                    move || format!("plugin-details-body-{id}")
                                }),
                        )
                        .child(plugin_meta_item("扩展点", extensions, self.theme))
                        .child(plugin_meta_item("权限", capabilities, self.theme));
                    let mut details = div().flex().flex_col().gap_5().child(metadata);

                    let generic_settings = plugin_setting_configs(plugin);
                    if !generic_settings.is_empty() {
                        let mut section =
                            div().flex().flex_col().gap_3().child(plugin_section_title(
                                "插件配置",
                                "插件清单提供默认值；修改自动保存，脚本可通过 setting.get 读取最新值。",
                                self.theme,
                            ));
                        let mut any_customized = false;
                        let mut reset_targets = Vec::with_capacity(generic_settings.len());
                        let mut rows = Vec::with_capacity(generic_settings.len());
                        for cfg in &generic_settings {
                            let placeholder = cfg
                                .placeholder
                                .as_deref()
                                .filter(|s| !s.is_empty())
                                .unwrap_or(cfg.default.as_str());
                            let entry = self.custom_setting_entry(
                                &cfg.key,
                                &cfg.default,
                                placeholder,
                                cfg.title.clone(),
                                cx,
                            );
                            let typed = entry.read(cx).value().trim().to_owned();
                            let customized = !typed.is_empty() && typed != cfg.default;
                            any_customized |= customized;
                            reset_targets.push((entry.clone(), cfg.default.clone()));
                            let status = if customized {
                                div()
                                    .text_size(px(11.))
                                    .text_color(rgb(self.theme.color(0x258545)))
                                    .child("已自动保存")
                            } else {
                                div()
                                    .text_size(px(11.))
                                    .text_color(rgb(p.text_muted))
                                    .child("使用默认值")
                            };
                            let mut field = div()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap_2()
                                .child(
                                    div()
                                        .flex()
                                        .flex_wrap()
                                        .items_center()
                                        .justify_between()
                                        .gap_2()
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap_2()
                                                .child(
                                                    div()
                                                        .text_size(px(12.))
                                                        .font_weight(FontWeight::MEDIUM)
                                                        .text_color(rgb(p.text))
                                                        .child(cfg.title.clone()),
                                                )
                                                .child(
                                                    div()
                                                        .text_size(px(10.))
                                                        .text_color(rgb(p.text_muted))
                                                        .child(cfg.setting_id.clone()),
                                                ),
                                        )
                                        .child(status),
                                )
                                .child(
                                    div()
                                        .h(px(34.))
                                        .px_3()
                                        .flex()
                                        .items_center()
                                        .rounded(px(7.))
                                        .border_1()
                                        .border_color(rgb(p.border))
                                        .bg(rgb(p.surface))
                                        .child(entry),
                                );
                            if let Some(description) = &cfg.description {
                                field = field.child(
                                    div()
                                        .text_size(px(11.))
                                        .text_color(rgb(p.text_muted))
                                        .child(description.clone()),
                                );
                            }
                            rows.push(field);
                        }
                        let mut head = div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .pb_3()
                            .border_b_1()
                            .border_color(rgb(p.border))
                            .child(if any_customized {
                                Self::action_badge("已自定义", true, self.theme)
                            } else {
                                Self::metadata_badge("插件默认", self.theme)
                            });
                        if any_customized {
                            head = head.child(
                                Button::new("恢复默认")
                                    .kind(ButtonKind::Plain)
                                    .size(ButtonSize::Mini)
                                    .theme(self.theme)
                                    .render()
                                    .on_click(cx.listener(move |_, _, _, cx| {
                                        for (entry, default) in &reset_targets {
                                            entry.update(cx, |entry, cx| {
                                                entry.set_value(default.clone(), cx)
                                            });
                                        }
                                    })),
                            );
                        }
                        let mut card = plugin_setting_card(self.theme)
                            .p_4()
                            .gap_4()
                            .min_w_0()
                            .child(head);
                        for row in rows {
                            card = card.child(row);
                        }
                        section = section.child(card);
                        details = details.child(section);
                    }

                    if let Some(extra_sections) = &self.extensions.extra_detail_sections {
                        for section in extra_sections(plugin, self.theme, window, cx) {
                            details = details.child(section);
                        }
                    }

                    let mut card = div()
                        .flex()
                        .flex_col()
                        .gap_3()
                        .child(plugin_row(
                            summary,
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(
                                    div()
                                        .text_size(px(11.))
                                        .text_color(rgb(p.text_muted))
                                        .child(if enabled { "已启用" } else { "已停用" }),
                                )
                                .child(toggle),
                        ))
                        .child(details);
                    let mut actions = div().flex().flex_wrap().items_center().gap_2();
                    let agent_tool = self.show_agent_approval
                        && plugin
                            .manifest
                            .contributions
                            .iter()
                            .any(|c| c.kind == AGENT_TOOL);
                    if agent_tool {
                        let fingerprint = Approval::for_plugin(plugin).fingerprint;
                        let approved = approved_agent.contains(&fingerprint);
                        actions = actions.child(
                            Button::new(if approved {
                                "撤销 Agent 工具授权"
                            } else {
                                "授权 Agent 调用此版本的工具"
                            })
                            .kind(ButtonKind::Plain)
                            .size(ButtonSize::Small)
                            .theme(self.theme)
                            .render()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                let res = this.host.update(cx, |host, cx| {
                                    host.set_agent_tool_approval(fingerprint.clone(), !approved, cx)
                                });
                                if let Err(error) = res {
                                    this.host.update(cx, |host, cx| host.push_error(error, cx));
                                    cx.notify();
                                }
                            })),
                        );
                    }
                    if let Some(origin) = &plugin.origin {
                        let origin = origin.clone();
                        let plugin_id = plugin.manifest.id.clone();
                        let version = plugin.manifest.version.clone();
                        actions = actions.child(
                            Button::new("卸载此版本")
                                .kind(ButtonKind::Plain)
                                .size(ButtonSize::Mini)
                                .theme(self.theme)
                                .render()
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    let origin = origin.clone();
                                    let plugin_id = plugin_id.clone();
                                    let version = version.clone();
                                    this.registry_operation(
                                        move || {
                                            let store = registry_store()?;
                                            let record = store
                                                .installed()?
                                                .into_iter()
                                                .find(|r| {
                                                    r.source.id().ok().as_ref()
                                                        == Some(&origin.source_id)
                                                        && r.release.sha256 == origin.package_sha256
                                                })
                                                .ok_or("找不到已安装版本")?;
                                            store.uninstall(
                                                &record.source.name,
                                                &plugin_id,
                                                &version,
                                            )?;
                                            Ok(vec![])
                                        },
                                        true,
                                        cx,
                                    );
                                })),
                        );
                    }
                    let local_plugin = Self::origin_label(plugin, self.host.read(cx)) == "本地";
                    if local_plugin {
                        let plugin_id = plugin.manifest.id.clone();
                        let plugin_name = plugin.manifest.name.clone();
                        actions = actions.child(
                            Button::new("卸载本地插件")
                                .kind(ButtonKind::Plain)
                                .size(ButtonSize::Mini)
                                .theme(self.theme)
                                .render()
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    let res = this.host.update(cx, |host, cx| {
                                        host.uninstall_local_plugin(&plugin_id, cx)
                                    });
                                    match res {
                                        Ok(()) => {
                                            this.selected_detail = None;
                                            let message = format!("已卸载本地插件：{plugin_name}");
                                            this.notice = message.clone();
                                            this.toasts.update(cx, |host, cx| {
                                                host.push(
                                                    Toast::new("已卸载本地插件")
                                                        .kind(ToastKind::Success)
                                                        .description(message)
                                                        .duration(Some(
                                                            std::time::Duration::from_secs(5),
                                                        )),
                                                    cx,
                                                );
                                            });
                                        }
                                        Err(error) => {
                                            this.notice = format!("卸载本地插件失败：{error}");
                                            this.toasts.update(cx, |host, cx| {
                                                host.push(
                                                    Toast::new("卸载本地插件失败")
                                                        .kind(ToastKind::Error)
                                                        .description(error)
                                                        .duration(Some(
                                                            std::time::Duration::from_secs(8),
                                                        )),
                                                    cx,
                                                );
                                            });
                                        }
                                    }
                                    cx.notify();
                                })),
                        );
                    }
                    if agent_tool || plugin.origin.is_some() || local_plugin {
                        card = card.child(actions);
                    }
                    body = body.child(card);
                }
                if has_rows {
                    body = body.child(group);
                }
            }
            if selected.is_none()
                && let Some(panel) = self.host_plugin_panel.clone()
            {
                body = body.child(plugin_group("桌面适配").child(panel));
            }
            if selected.is_none()
                && let Ok(path) = plugins_directory()
            {
                body = body.child(
                    div()
                        .text_size(px(10.))
                        .text_color(rgb(p.text_muted))
                        .child(format!(
                            "本地开发目录：{}",
                            gpui_glint::paths::display_path(path)
                        )),
                );
            }
            for error in &errors {
                body = body.child(error.clone());
            }
            if let Some(message) = &self.registry.message {
                body = body.child(div().text_size(px(11.)).child(message.clone()));
            }
        }
        (body, showing_detail)
    }
}

impl Render for PluginWorkspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (body, showing_detail) = self.build_body(window, cx);
        let scroll = div()
            .id((
                "plugin-manager-scroll",
                if showing_detail { 2 } else { self.manager_tab },
            ))
            .debug_selector(|| "plugin-manager-scroll".into())
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .p_5()
            .child(body);
        let modal = self.registry_dialog(cx);
        let count = self.host.read(cx).catalog().len();
        let p = self.theme.palette();
        let content = if let Some(shell) = self.host_shell.clone() {
            let owner = cx.entity().downgrade();
            let topbar = div()
                .size_full()
                .px_4()
                .flex()
                .items_center()
                .gap_3()
                .child(
                    div()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(rgb(p.text))
                        .child("插件管理"),
                )
                .when(!showing_detail, |bar| {
                    bar.child(
                        SegmentedControl::new([
                            SegmentOption::new("已安装插件"),
                            SegmentOption::new("插件源"),
                        ])
                        .id("plugin-manager-sections")
                        .selected(self.manager_tab)
                        .theme(self.theme)
                        .on_change(move |index, _, cx| {
                            let _ = owner.update(cx, |this, cx| {
                                this.manager_tab = index;
                                this.selected_detail = None;
                                cx.notify();
                            });
                        })
                        .render()
                        .debug_selector(|| "plugin-manager-sections".into()),
                    )
                })
                .into_any_element();
            let layout = shell(WorkspaceSlots {
                theme: self.theme,
                topbar,
                sidebar: div().into_any_element(),
                content: div()
                    .size_full()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(scroll)
                    .into_any_element(),
                status_bar: Some(WorkspaceStatusBar::text(
                    "插件管理",
                    format!("已安装 {count} 个版本"),
                )),
                sidebar_width: 0.,
                sidebar_visible: false,
                sidebar_resize_handle: None,
                content_manages_islands: false,
            });
            div().relative().size_full().child(layout)
        } else {
            div()
                .relative()
                .size_full()
                .min_w_0()
                .flex()
                .flex_col()
                .when(!showing_detail, |page| {
                    page.child(self.build_header(showing_detail, cx))
                })
                .child(scroll)
        };
        content
            .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, window, cx| {
                if !this.registry.show_dialog {
                    return;
                }
                if event.keystroke.key == "tab" {
                    let fields = [
                        &this.registry.name,
                        &this.registry.url,
                        &this.registry.key,
                    ];
                    let current = fields
                        .iter()
                        .position(|e| {
                            gpui::Focusable::focus_handle(e.read(cx), cx).is_focused(window)
                        })
                        .unwrap_or(0);
                    let next = if event.keystroke.modifiers.shift {
                        (current + 2) % 3
                    } else {
                        (current + 1) % 3
                    };
                    window.focus(&gpui::Focusable::focus_handle(fields[next].read(cx), cx), cx);
                    cx.stop_propagation();
                } else if event.keystroke.key == "escape" {
                    if !this.registry.adding_source {
                        this.registry.show_dialog = false;
                        window.focus(&this.focus, cx);
                        cx.notify();
                    }
                    cx.stop_propagation();
                }
            }))
            .children(modal)
            .child(self.toasts.clone())
    }
}
