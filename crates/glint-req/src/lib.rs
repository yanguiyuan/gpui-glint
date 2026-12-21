pub mod model;
pub mod runner;
mod source_dialog;
pub mod storage;

use gpui::{
    AppContext, Context, Entity, SharedString, Subscription, Task, Window, div, prelude::*, px, rgb,
};
use gpui_glint::components::{
    Button, ButtonKind, ButtonSize, Dialog, Icon, IconButton, ResizableDivider, SegmentOption,
    SegmentedControl, ShellRenderer, TextEntry, Toast, ToastHost, ToastKind, WorkspaceSlots,
};
use gpui_glint::theme::ThemePreset;
use model::{
    EnricherPlugin, LayoutMode, ListRequest, MutateRequest, PriorityLevel, ProviderMeta,
    SourceConfig, SourceKind, StatusCategory, WorkItem, WorkItemDetail,
};
use source_dialog::SourceForm;
use std::collections::BTreeMap;
use std::path::PathBuf;
use uuid::Uuid;

const SIDEBAR_MIN_WIDTH: f32 = 220.;
const SIDEBAR_MAX_WIDTH: f32 = 400.;

pub type SendToAgentHandler = std::rc::Rc<dyn Fn(String, String, &mut Window, &mut gpui::App)>;
pub type OpenPluginsHandler = std::rc::Rc<dyn Fn(&mut Window, &mut gpui::App)>;

struct CreateItemForm {
    title: Entity<TextEntry>,
    description: Entity<TextEntry>,
    item_type: Entity<TextEntry>,
    priority: PriorityLevel,
    error: Option<String>,
}

pub struct ReqWorkspace {
    shell: Option<ShellRenderer>,
    theme: ThemePreset,
    config_path: PathBuf,
    db_path: PathBuf,
    sources: Vec<SourceConfig>,
    enrichers: Vec<EnricherPlugin>,
    active_source: Option<Uuid>,
    meta_by_source: BTreeMap<Uuid, ProviderMeta>,
    active_view: String,
    items: Vec<WorkItem>,
    selected_item_id: Option<String>,
    detail: Option<WorkItemDetail>,
    status_filter: Option<StatusCategory>,
    layout: LayoutMode,
    search_input: Entity<TextEntry>,
    comment_input: Entity<TextEntry>,
    sidebar_width: f32,
    sidebar_resize: Option<(gpui::Pixels, f32)>,
    list_scroll: gpui::ScrollHandle,
    detail_scroll: gpui::ScrollHandle,
    loading_meta: bool,
    loading_list: bool,
    loading_detail: bool,
    error: Option<String>,
    web_links_menu_open: bool,
    source_dialog: Option<SourceForm>,
    create_dialog: Option<CreateItemForm>,
    send_to_agent: Option<SendToAgentHandler>,
    open_plugins: Option<OpenPluginsHandler>,
    toasts: Entity<ToastHost>,
    _meta_task: Option<Task<()>>,
    _list_task: Option<Task<()>>,
    _detail_task: Option<Task<()>>,
    _enrich_task: Option<Task<()>>,
    _mutate_task: Option<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

impl ReqWorkspace {
    pub fn hosted(shell: ShellRenderer, cx: &mut Context<Self>) -> Self {
        Self::new_with_paths(
            storage::default_config_path(),
            storage::default_db_path(),
            Some(shell),
            cx,
        )
    }

    pub fn new_with_paths(
        config_path: PathBuf,
        db_path: PathBuf,
        shell: Option<ShellRenderer>,
        cx: &mut Context<Self>,
    ) -> Self {
        let saved = storage::load_config(&config_path);
        let theme = ThemePreset::Moonstone;
        let search_input = cx.new(|cx| {
            let mut e = TextEntry::new(cx, "搜索编号 / 标题 / 负责人 / 项目...", "");
            e.set_theme(theme, cx);
            e
        });
        let comment_input = cx.new(|cx| {
            let mut e = TextEntry::new(cx, "添加评论...", "");
            e.set_theme(theme, cx);
            e
        });
        let toasts = cx.new(|_| ToastHost::new().theme(theme));
        let search_sub = cx.observe(&search_input, |_, _, cx| cx.notify());
        let mut ws = Self {
            shell,
            theme,
            config_path,
            db_path,
            sources: saved.sources,
            enrichers: Vec::new(),
            active_source: saved.active_source,
            meta_by_source: BTreeMap::new(),
            active_view: String::new(),
            items: Vec::new(),
            selected_item_id: None,
            detail: None,
            status_filter: None,
            layout: LayoutMode::List,
            search_input,
            comment_input,
            sidebar_width: saved
                .sidebar_width
                .unwrap_or(248.)
                .clamp(SIDEBAR_MIN_WIDTH, SIDEBAR_MAX_WIDTH),
            sidebar_resize: None,
            list_scroll: gpui::ScrollHandle::new(),
            detail_scroll: gpui::ScrollHandle::new(),
            loading_meta: false,
            loading_list: false,
            loading_detail: false,
            error: None,
            web_links_menu_open: false,
            source_dialog: None,
            create_dialog: None,
            send_to_agent: None,
            open_plugins: None,
            toasts,
            _meta_task: None,
            _list_task: None,
            _detail_task: None,
            _enrich_task: None,
            _mutate_task: None,
            _subscriptions: vec![search_sub],
        };
        if let Some(id) = ws.active_source {
            ws.load_source(id, cx);
        }
        ws
    }

    pub fn host_theme(&self) -> ThemePreset {
        self.theme
    }

    pub fn set_host_theme(&mut self, theme: ThemePreset, cx: &mut Context<Self>) {
        if self.theme == theme {
            return;
        }
        self.theme = theme;
        self.search_input
            .update(cx, |e, cx| e.set_theme(theme, cx));
        self.comment_input
            .update(cx, |e, cx| e.set_theme(theme, cx));
        self.toasts.update(cx, |t, cx| t.set_theme(theme, cx));
        cx.notify();
    }

    pub fn set_send_to_agent(&mut self, handler: SendToAgentHandler) {
        self.send_to_agent = Some(handler);
    }

    pub fn set_open_plugins(&mut self, handler: OpenPluginsHandler) {
        self.open_plugins = Some(handler);
    }

    /// Syncs enabled `requirements.provider` plugins from the central Plugin Manager.
    pub fn sync_managed_plugins(
        &mut self,
        providers: Vec<(glint_plugin::Plugin, BTreeMap<String, String>)>,
        cx: &mut Context<Self>,
    ) {
        let mut incoming_ids = std::collections::BTreeSet::new();
        let mut newly_added_first: Option<Uuid> = None;
        let mut active_changed = false;

        for (plugin, settings) in providers {
            let identity = plugin.identity();
            incoming_ids.insert(identity.clone());
            if let Some(existing) = self
                .sources
                .iter_mut()
                .find(|s| s.managed_identity.as_deref() == Some(identity.as_str()))
            {
                let changed = existing.settings != settings
                    || existing.name != plugin.manifest.name
                    || existing
                        .managed_plugin
                        .as_ref()
                        .is_none_or(|p| p.source != plugin.source);
                if changed {
                    existing.name = plugin.manifest.name.clone();
                    existing.settings = settings;
                    existing.managed_plugin = Some(plugin);
                    if self.active_source == Some(existing.id) {
                        active_changed = true;
                    }
                }
            } else {
                let id = Uuid::new_v4();
                if newly_added_first.is_none() {
                    newly_added_first = Some(id);
                }
                self.sources.push(SourceConfig {
                    id,
                    name: plugin.manifest.name.clone(),
                    kind: SourceKind::Plugin,
                    plugin_dir: String::new(),
                    settings,
                    enabled: true,
                    managed_identity: Some(identity),
                    managed_plugin: Some(plugin),
                });
            }
        }

        let before = self.sources.len();
        self.sources.retain(|s| {
            s.managed_identity
                .as_deref()
                .is_none_or(|id| incoming_ids.contains(id))
        });
        let removed = self.sources.len() != before;

        let active_missing = self
            .active_source
            .is_some_and(|id| !self.sources.iter().any(|s| s.id == id));
        let active_is_empty_local = self
            .current_source()
            .is_some_and(|s| s.kind == SourceKind::Local && self.items.is_empty());

        if active_missing {
            if let Some(first) = self.sources.first().map(|s| s.id) {
                self.load_source(first, cx);
                return;
            }
        } else if let Some(new_id) = newly_added_first
            && active_is_empty_local
        {
            self.load_source(new_id, cx);
            return;
        } else if active_changed
            && let Some(id) = self.active_source
        {
            self.load_source(id, cx);
            return;
        }

        if removed || newly_added_first.is_some() {
            cx.notify();
        }
    }

    pub fn sync_managed_enrichers(
        &mut self,
        plugins: Vec<(glint_plugin::Plugin, std::collections::BTreeMap<String, String>, String)>,
        cx: &mut Context<Self>,
    ) {
        let next: Vec<EnricherPlugin> = plugins
            .into_iter()
            .map(|(plugin, settings, hook)| {
                let identity = plugin.identity();
                let session_id = Uuid::new_v5(&Uuid::NAMESPACE_OID, identity.as_bytes());
                EnricherPlugin {
                    identity,
                    session_id,
                    plugin,
                    settings,
                    hook,
                }
            })
            .collect();
        if self.enrichers == next {
            return;
        }
        for enricher in &next {
            runner::clear_session_cache(enricher.session_id);
        }
        self.enrichers = next;
        if let Some(selected_id) = self.selected_item_id.clone() {
            self.select_item(selected_id, cx);
        }
    }

    fn persist_config(&self) {
        let user_sources: Vec<SourceConfig> = self
            .sources
            .iter()
            .filter(|s| !s.is_managed())
            .cloned()
            .collect();
        let persisted_active = self.active_source.filter(|id| {
            user_sources.iter().any(|s| s.id == *id)
        });
        let saved = storage::SavedWorkspace {
            sources: user_sources,
            active_source: persisted_active,
            sidebar_width: Some(self.sidebar_width),
        };
        let _ = storage::save_config(&self.config_path, &saved);
    }

    fn push_toast(&self, msg: impl Into<SharedString>, kind: ToastKind, cx: &mut Context<Self>) {
        let msg = msg.into();
        self.toasts.update(cx, |host, cx| {
            host.push(Toast::new(msg).kind(kind), cx);
        });
    }

    fn current_source(&self) -> Option<&SourceConfig> {
        let id = self.active_source?;
        self.sources.iter().find(|s| s.id == id)
    }

    fn current_meta(&self) -> Option<&ProviderMeta> {
        let id = self.active_source?;
        self.meta_by_source.get(&id)
    }

    fn load_source(&mut self, source_id: Uuid, cx: &mut Context<Self>) {
        let Some(source) = self.sources.iter().find(|s| s.id == source_id).cloned() else {
            return;
        };
        self.active_source = Some(source_id);
        self.selected_item_id = None;
        self.detail = None;
        self.web_links_menu_open = false;
        self.error = None;
        self.loading_meta = true;
        self.persist_config();
        cx.notify();

        let task = cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { runner::fetch_meta(&source) })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.loading_meta = false;
                match res {
                    Ok(meta) => {
                        let first_view = meta
                            .views
                            .first()
                            .map(|v| v.id.clone())
                            .unwrap_or_else(|| "default".into());
                        this.meta_by_source.insert(source_id, meta);
                        if this.active_source == Some(source_id) {
                            this.active_view = first_view.clone();
                            this.load_view(source_id, first_view, cx);
                        }
                    }
                    Err(err) => {
                        this.error = Some(err);
                    }
                }
                cx.notify();
            });
        });
        self._meta_task = Some(task);
    }

    fn load_view(&mut self, source_id: Uuid, view_id: String, cx: &mut Context<Self>) {
        let Some(source) = self.sources.iter().find(|s| s.id == source_id).cloned() else {
            return;
        };
        self.active_view = view_id.clone();
        self.error = None;

        if let Some(cached) = storage::load_cached_list(&self.db_path, source_id, &view_id) {
            self.items = cached.items;
        }
        self.loading_list = true;
        cx.notify();

        let db_path = self.db_path.clone();
        let req = ListRequest {
            view_id: view_id.clone(),
            page_size: 100,
            ..Default::default()
        };
        let task = cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { runner::fetch_list(&db_path, &source, &req) })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.loading_list = false;
                if this.active_source == Some(source_id) && this.active_view == view_id {
                    match res {
                        Ok(resp) => {
                            this.items = resp.items;
                            this.error = None;
                        }
                        Err(err) => {
                            this.error = Some(err);
                        }
                    }
                }
                cx.notify();
            });
        });
        self._list_task = Some(task);
    }

    fn select_item(&mut self, item_id: String, cx: &mut Context<Self>) {
        let Some(source) = self.current_source().cloned() else {
            return;
        };
        self.selected_item_id = Some(item_id.clone());
        self.web_links_menu_open = false;
        self.loading_detail = true;
        cx.notify();

        let db_path = self.db_path.clone();
        let source_id = source.id;
        let expected_id = item_id.clone();
        let enrichers = self.enrichers.clone();
        self._enrich_task = None;
        let task = cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { runner::fetch_detail(&db_path, &source, &item_id) })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.loading_detail = false;
                if this.active_source == Some(source_id)
                    && this.selected_item_id.as_deref() == Some(expected_id.as_str())
                {
                    match res {
                        Ok(detail) => {
                            let item_for_enrich = detail.item.clone();
                            this.detail = Some(detail);
                            if !enrichers.is_empty() {
                                let enrich_source_id = source_id;
                                let enrich_expected_id = expected_id.clone();
                                let enrich_task = cx.spawn(async move |this, cx| {
                                    let (enriched, enrich_errors) = cx
                                        .background_executor()
                                        .spawn(async move {
                                            runner::enrich_item(&enrichers, &item_for_enrich)
                                        })
                                        .await;
                                    let _ = this.update(cx, |this, cx| {
                                        if this.active_source == Some(enrich_source_id)
                                            && this.selected_item_id.as_deref()
                                                == Some(enrich_expected_id.as_str())
                                        {
                                            if let Some(detail) = &mut this.detail {
                                                for block in enriched {
                                                    for link in block.web_links {
                                                        let url = link.url.trim();
                                                        if !url.is_empty()
                                                            && !detail
                                                                .item
                                                                .web_links
                                                                .iter()
                                                                .any(|x| x.url == url)
                                                        {
                                                            detail.item.web_links.push(link);
                                                        }
                                                    }
                                                    for field in block.fields {
                                                        if !field.name.trim().is_empty()
                                                            && !field.value.trim().is_empty()
                                                            && !detail.fields.iter().any(|x| {
                                                                x.name == field.name
                                                                    && x.value == field.value
                                                            })
                                                        {
                                                            detail.fields.push(field);
                                                        }
                                                    }
                                                }
                                                cx.notify();
                                            }
                                            if let Some(first_err) = enrich_errors.into_iter().next()
                                            {
                                                this.push_toast(first_err, ToastKind::Error, cx);
                                            }
                                        }
                                    });
                                });
                                this._enrich_task = Some(enrich_task);
                            }
                        }
                        Err(err) => {
                            this.push_toast(err, ToastKind::Error, cx);
                        }
                    }
                }
                cx.notify();
            });
        });
        self._detail_task = Some(task);
    }

    fn trigger_mutate(
        &mut self,
        req: MutateRequest,
        success_msg: &'static str,
        cx: &mut Context<Self>,
    ) {
        let Some(source) = self.current_source().cloned() else {
            return;
        };
        let source_id = source.id;
        let view_id = self.active_view.clone();
        let selected_id = self.selected_item_id.clone();
        let db_path = self.db_path.clone();

        let task = cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { runner::mutate_item(&db_path, &source, &req) })
                .await;
            let _ = this.update(cx, |this, cx| {
                match res {
                    Ok(_) => {
                        this.push_toast(success_msg, ToastKind::Success, cx);
                        if this.active_source == Some(source_id) {
                            this.load_view(source_id, view_id, cx);
                            if let Some(id) = selected_id {
                                this.select_item(id, cx);
                            }
                        }
                    }
                    Err(err) => {
                        this.push_toast(err, ToastKind::Error, cx);
                    }
                }
                cx.notify();
            });
        });
        self._mutate_task = Some(task);
    }

    fn open_new_source_dialog(&mut self, cx: &mut Context<Self>) {
        let mut cfg = SourceConfig::local_default();
        cfg.name.clear();
        cfg.kind = SourceKind::Plugin;
        self.source_dialog = Some(SourceForm::from_config(&cfg, None, self.theme, cx));
        cx.notify();
    }

    fn open_edit_source_dialog(&mut self, id: Uuid, cx: &mut Context<Self>) {
        if let Some(cfg) = self.sources.iter().find(|s| s.id == id).cloned() {
            self.source_dialog = Some(SourceForm::from_config(&cfg, Some(id), self.theme, cx));
            cx.notify();
        }
    }

    fn open_create_item_dialog(&mut self, cx: &mut Context<Self>) {
        let theme = self.theme;
        let title = cx.new(|cx| {
            let mut e = TextEntry::new(cx, "输入需求标题...", "");
            e.set_theme(theme, cx);
            e
        });
        let description = cx.new(|cx| {
            let mut e = TextEntry::new(cx, "补充背景或验收标准（可选）", "");
            e.set_theme(theme, cx);
            e
        });
        let item_type = cx.new(|cx| {
            let mut e = TextEntry::new(cx, "类型（如 需求 / 缺陷 / 任务）", "需求");
            e.set_theme(theme, cx);
            e
        });
        self.create_dialog = Some(CreateItemForm {
            title,
            description,
            item_type,
            priority: PriorityLevel::Normal,
            error: None,
        });
        cx.notify();
    }

    fn filtered_items(&self, cx: &Context<Self>) -> Vec<&WorkItem> {
        let q = self
            .search_input
            .read(cx)
            .value()
            .trim()
            .to_ascii_lowercase();
        self.items
            .iter()
            .filter(|item| {
                if let Some(cat) = self.status_filter {
                    if item.status_category != cat {
                        return false;
                    }
                }
                if q.is_empty() {
                    return true;
                }
                item.key.to_ascii_lowercase().contains(&q)
                    || item.title.to_ascii_lowercase().contains(&q)
                    || item
                        .assignee
                        .as_deref()
                        .is_some_and(|a| a.to_ascii_lowercase().contains(&q))
                    || item
                        .project
                        .as_deref()
                        .is_some_and(|p| p.to_ascii_lowercase().contains(&q))
            })
            .collect()
    }

    fn render_topbar(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let tokens = self.theme.tokens();
        let source_name = self
            .current_source()
            .map(|s| s.name.clone())
            .unwrap_or_else(|| "需求管理".into());
        let view_name = self
            .current_meta()
            .and_then(|m| m.views.iter().find(|v| v.id == self.active_view))
            .map(|v| v.name.clone())
            .unwrap_or_default();
        let supports_write = self.current_meta().is_some_and(|m| m.supports_write);

        let mut bar = div()
            .size_full()
            .flex()
            .items_center()
            .gap_3()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .flex_shrink_0()
                    .child(
                        div()
                            .text_size(px(12.))
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(rgb(tokens.text))
                            .child(source_name),
                    )
                    .when(!view_name.is_empty(), |el| {
                        el.child(
                            div()
                                .text_size(px(12.))
                                .text_color(rgb(tokens.text_muted))
                                .child(format!("/ {view_name}")),
                        )
                    })
                    .when(self.loading_meta || self.loading_list, |el| {
                        el.child(
                            div()
                                .text_size(px(11.))
                                .text_color(rgb(tokens.text_muted))
                                .child("同步中..."),
                        )
                    }),
            )
            .child(gpui_glint::components::window_drag_region());

        let mut actions = div().flex().items_center().gap_2();
        if supports_write {
            actions = actions.child(
                Button::new("新建需求")
                    .icon(Icon::Plus)
                    .kind(ButtonKind::Primary)
                    .size(ButtonSize::Small)
                    .theme(self.theme)
                    .render()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.open_create_item_dialog(cx);
                    })),
            );
        }
        actions = actions.child(
            IconButton::new(Icon::Refresh, "刷新")
                .theme(self.theme)
                .render()
                .on_click(cx.listener(|this, _, _, cx| {
                    if let Some(id) = this.active_source {
                        let view = this.active_view.clone();
                        if view.is_empty() {
                            this.load_source(id, cx);
                        } else {
                            this.load_view(id, view, cx);
                        }
                    }
                })),
        );
        bar = bar.child(actions);
        bar.into_any_element()
    }

    fn render_sidebar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = self.theme.tokens();
        let mut list = div().flex().flex_col().gap_2().p_2();

        for source in &self.sources {
            let sid = source.id;
            let active = self.active_source == Some(sid);
            let managed = source.is_managed();
            let kind_tag = if managed {
                "已安装"
            } else {
                match source.kind {
                    SourceKind::Local => "本地",
                    SourceKind::Plugin => "插件",
                }
            };
            let mut section = div().flex().flex_col().gap_1();
            section = section.child(
                div()
                    .id(SharedString::from(format!("req-src-{sid}")))
                    .flex()
                    .items_center()
                    .justify_between()
                    .px_2()
                    .py_1p5()
                    .rounded(px(6.))
                    .cursor_pointer()
                    .when(active, |el| el.bg(rgb(tokens.surface_muted)))
                    .hover(|el| el.bg(rgb(tokens.surface_muted)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.load_source(sid, cx);
                    }))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .min_w_0()
                            .child(
                                div()
                                    .text_size(px(12.5))
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .text_color(rgb(tokens.text))
                                    .truncate()
                                    .child(source.name.clone()),
                            )
                            .child(
                                div()
                                    .px_1()
                                    .rounded(px(4.))
                                    .bg(rgb(tokens.surface_subtle))
                                    .text_size(px(10.))
                                    .text_color(rgb(tokens.text_muted))
                                    .child(kind_tag),
                            ),
                    )
                    .child(
                        IconButton::new(
                            Icon::Settings,
                            if managed {
                                "在插件管理中配置"
                            } else {
                                "编辑数据源"
                            },
                        )
                        .theme(self.theme)
                        .render()
                        .on_click(cx.listener(move |this, _, window, cx| {
                            cx.stop_propagation();
                            if managed {
                                if let Some(handler) = &this.open_plugins {
                                    handler(window, cx);
                                } else {
                                    this.push_toast(
                                        "请在「插件管理」中修改此插件配置",
                                        ToastKind::Info,
                                        cx,
                                    );
                                }
                            } else {
                                this.open_edit_source_dialog(sid, cx);
                            }
                        })),
                    ),
            );

            if active {
                if let Some(meta) = self.meta_by_source.get(&sid) {
                    for view in &meta.views {
                        let vid = view.id.clone();
                        let selected = self.active_view == vid;
                        section = section.child(
                            div()
                                .id(SharedString::from(format!("req-view-{sid}-{vid}")))
                                .pl_5()
                                .pr_2()
                                .py_1()
                                .rounded(px(6.))
                                .cursor_pointer()
                                .text_size(px(12.))
                                .text_color(rgb(if selected {
                                    tokens.accent
                                } else {
                                    tokens.text_muted
                                }))
                                .when(selected, |el| el.bg(rgb(tokens.surface_subtle)))
                                .hover(|el| el.bg(rgb(tokens.surface_muted)))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.load_view(sid, vid.clone(), cx);
                                }))
                                .child(view.name.clone()),
                        );
                    }
                }
            }
            list = list.child(section);
        }

        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(tokens.surface))
            .border_r_1()
            .border_color(rgb(tokens.border))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px_3()
                    .py_2()
                    .border_b_1()
                    .border_color(rgb(tokens.border))
                    .child(
                        div()
                            .text_size(px(12.))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(rgb(tokens.text))
                            .child("数据源与视图"),
                    )
                    .child(
                        IconButton::new(Icon::Plus, "添加数据源")
                            .theme(self.theme)
                            .render()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.open_new_source_dialog(cx);
                            })),
                    ),
            )
            .child(div().flex_1().min_h_0().overflow_hidden().child(list))
    }

    fn render_toolbar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = self.theme.tokens();
        let filter_idx = match self.status_filter {
            None => 0,
            Some(StatusCategory::Todo) => 1,
            Some(StatusCategory::InProgress) => 2,
            Some(StatusCategory::Done) | Some(StatusCategory::Cancelled) => 3,
        };
        let layout_idx = match self.layout {
            LayoutMode::List => 0,
            LayoutMode::Kanban => 1,
        };
        let weak_filter = cx.entity().downgrade();
        let weak_layout = cx.entity().downgrade();

        div()
            .flex()
            .items_center()
            .justify_between()
            .gap_3()
            .px_3()
            .py_2()
            .border_b_1()
            .border_color(rgb(tokens.border))
            .bg(rgb(tokens.surface))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .flex_1()
                    .min_w_0()
                    .child(div().w(px(260.)).child(self.search_input.clone()))
                    .child(
                        SegmentedControl::new([
                            SegmentOption::new("全部"),
                            SegmentOption::new("未开始"),
                            SegmentOption::new("进行中"),
                            SegmentOption::new("已完成"),
                        ])
                        .id("req-status-filter")
                        .compact()
                        .selected(filter_idx)
                        .theme(self.theme)
                        .on_change(move |idx, _, cx| {
                            let _ = weak_filter.update(cx, |this, cx| {
                                this.status_filter = match idx {
                                    1 => Some(StatusCategory::Todo),
                                    2 => Some(StatusCategory::InProgress),
                                    3 => Some(StatusCategory::Done),
                                    _ => None,
                                };
                                cx.notify();
                            });
                        }),
                    ),
            )
            .child(
                SegmentedControl::new([SegmentOption::new("列表"), SegmentOption::new("看板")])
                    .id("req-layout-mode")
                    .compact()
                    .selected(layout_idx)
                    .theme(self.theme)
                    .on_change(move |idx, _, cx| {
                        let _ = weak_layout.update(cx, |this, cx| {
                            this.layout = if idx == 1 {
                                LayoutMode::Kanban
                            } else {
                                LayoutMode::List
                            };
                            cx.notify();
                        });
                    }),
            )
    }

    fn render_list_view(&self, items: &[&WorkItem], cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = self.theme.tokens();
        let mut container = div()
            .id("req-items-list-scroll")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.list_scroll)
            .flex()
            .flex_col()
            .p_2()
            .gap_1();

        if items.is_empty() && !self.loading_list {
            return container.child(
                div()
                    .py_10()
                    .flex()
                    .justify_center()
                    .text_size(px(13.))
                    .text_color(rgb(tokens.text_muted))
                    .child("暂无匹配的工作项"),
            );
        }

        for item in items {
            let item_id = item.id.clone();
            let selected = self.selected_item_id.as_deref() == Some(item.id.as_str());
            let prio_color = match item.priority_level {
                PriorityLevel::Urgent => tokens.danger,
                PriorityLevel::High => tokens.warning,
                PriorityLevel::Normal => tokens.accent,
                PriorityLevel::Low => tokens.text_muted,
            };
            let status_color = match item.status_category {
                StatusCategory::Done => tokens.success,
                StatusCategory::InProgress => tokens.accent,
                StatusCategory::Cancelled | StatusCategory::Todo => tokens.text_muted,
            };
            let prio_label = if item.priority_label.is_empty() {
                item.priority_level.label().to_owned()
            } else {
                item.priority_label.clone()
            };

            container = container.child(
                div()
                    .id(SharedString::from(format!("req-row-{}", item.id)))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .px_2p5()
                    .py_2()
                    .rounded(px(6.))
                    .cursor_pointer()
                    .border_1()
                    .border_color(rgb(if selected {
                        tokens.accent
                    } else {
                        tokens.border
                    }))
                    .bg(rgb(if selected {
                        tokens.surface_muted
                    } else {
                        tokens.surface
                    }))
                    .hover(|el| el.bg(rgb(tokens.surface_muted)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.select_item(item_id.clone(), cx);
                    }))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .px_1p5()
                                    .py_0p5()
                                    .rounded(px(4.))
                                    .bg(rgb(tokens.surface_subtle))
                                    .text_size(px(10.5))
                                    .text_color(rgb(prio_color))
                                    .child(prio_label),
                            )
                            .when(!item.key.is_empty(), |el| {
                                el.child(
                                    div()
                                        .flex_shrink_0()
                                        .text_size(px(11.5))
                                        .text_color(rgb(tokens.text_muted))
                                        .child(item.key.clone()),
                                )
                            })
                            .when(!item.item_type.is_empty(), |el| {
                                el.child(
                                    div()
                                        .flex_shrink_0()
                                        .px_1()
                                        .rounded(px(3.))
                                        .bg(rgb(tokens.surface_subtle))
                                        .text_size(px(10.5))
                                        .text_color(rgb(tokens.text_muted))
                                        .child(item.item_type.clone()),
                                )
                            })
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_size(px(12.5))
                                    .text_color(rgb(tokens.text))
                                    .truncate()
                                    .child(item.title.clone()),
                            ),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .gap_2()
                            .when_some(item.project.clone(), |el, proj| {
                                el.child(
                                    div()
                                        .text_size(px(11.))
                                        .text_color(rgb(tokens.text_muted))
                                        .child(proj),
                                )
                            })
                            .when_some(item.assignee.clone(), |el, assignee| {
                                el.child(
                                    div()
                                        .text_size(px(11.))
                                        .text_color(rgb(tokens.text_muted))
                                        .child(assignee),
                                )
                            })
                            .child(
                                div()
                                    .px_2()
                                    .py_0p5()
                                    .rounded(px(99.))
                                    .bg(rgb(tokens.surface_subtle))
                                    .text_size(px(11.))
                                    .text_color(rgb(status_color))
                                    .child(if item.status_name.is_empty() {
                                        item.status_category.label().to_owned()
                                    } else {
                                        item.status_name.clone()
                                    }),
                            ),
                    ),
            );
        }
        container
    }

    fn render_kanban_view(&self, items: &[&WorkItem], cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = self.theme.tokens();
        let columns = [
            (StatusCategory::Todo, "未开始", "todo"),
            (StatusCategory::InProgress, "进行中", "in-progress"),
            (StatusCategory::Done, "已完成", "done"),
        ];
        let mut board = div()
            .id("req-kanban-board")
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_x_scroll()
            .flex()
            .gap_3()
            .p_3();
        for (cat, label, col_key) in columns {
            let col_items: Vec<&WorkItem> = items
                .iter()
                .copied()
                .filter(|i| i.status_category == cat)
                .collect();
            let mut cards = div()
                .id(SharedString::from(format!("req-kanban-col-{col_key}")))
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .flex()
                .flex_col()
                .gap_2()
                .pr_1();
            for item in &col_items {
                let item_id = item.id.clone();
                let selected = self.selected_item_id.as_deref() == Some(item.id.as_str());
                cards = cards.child(
                    div()
                        .id(SharedString::from(format!("req-card-{}", item.id)))
                        .flex_shrink_0()
                        .p_2p5()
                        .rounded(px(6.))
                        .bg(rgb(tokens.surface))
                        .border_1()
                        .border_color(if selected {
                            rgb(tokens.accent)
                        } else {
                            rgb(tokens.border)
                        })
                        .cursor_pointer()
                        .hover(|el| el.border_color(rgb(tokens.accent)))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.select_item(item_id.clone(), cx);
                        }))
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(
                            div()
                                .text_size(px(11.))
                                .text_color(rgb(tokens.text_muted))
                                .child(format!("{} · {}", item.key, item.item_type)),
                        )
                        .child(
                            div()
                                .text_size(px(12.5))
                                .text_color(rgb(tokens.text))
                                .child(item.title.clone()),
                        )
                        .when_some(item.assignee.clone(), |el, assignee| {
                            el.child(
                                div()
                                    .text_size(px(11.))
                                    .text_color(rgb(tokens.text_muted))
                                    .child(assignee),
                            )
                        }),
                );
            }
            let col = div()
                .flex_1()
                .min_w(px(240.))
                .h_full()
                .min_h_0()
                .flex()
                .flex_col()
                .gap_2()
                .p_2()
                .rounded(px(8.))
                .bg(rgb(tokens.surface_subtle))
                .border_1()
                .border_color(rgb(tokens.border))
                .child(
                    div()
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .justify_between()
                        .px_1()
                        .child(
                            div()
                                .text_size(px(12.))
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(rgb(tokens.text))
                                .child(format!("{label} ({})", col_items.len())),
                        ),
                )
                .child(cards);
            board = board.child(col);
        }
        board
    }

    fn render_detail_drawer(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let selected_id = self.selected_item_id.as_ref()?;
        let tokens = self.theme.tokens();
        let fallback_item = self.items.iter().find(|i| &i.id == selected_id);
        let item = self.detail.as_ref().map(|d| &d.item).or(fallback_item)?;

        let web_links = item.resolved_web_links();
        let mut header_actions = div().flex().items_center().gap_1p5();
        if self.send_to_agent.is_some() {
            let title_for_agent = format!("{} {}", item.key, item.title);
            let mut body_for_agent = format!("# {} {}\n\n", item.key, item.title);
            if let Some(proj) = &item.project {
                body_for_agent.push_str(&format!("- 项目：{proj}\n"));
            }
            body_for_agent.push_str(&format!("- 状态：{}\n", item.status_name));
            if let Some(assignee) = &item.assignee {
                body_for_agent.push_str(&format!("- 负责人：{assignee}\n"));
            }
            for link in &web_links {
                body_for_agent.push_str(&format!("- {}：{}\n", link.label, link.url));
            }
            if let Some(detail) = &self.detail {
                if !detail.description.trim().is_empty() {
                    body_for_agent.push_str("\n## 描述\n");
                    body_for_agent.push_str(&detail.description);
                    body_for_agent.push('\n');
                }
            }
            header_actions = header_actions.child(
                Button::new("交给 Agent")
                    .icon(Icon::Send)
                    .kind(ButtonKind::Glass)
                    .size(ButtonSize::Small)
                    .theme(self.theme)
                    .render()
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.web_links_menu_open = false;
                        if let Some(handler) = &this.send_to_agent {
                            handler(title_for_agent.clone(), body_for_agent.clone(), window, cx);
                        }
                    })),
            );
        }
        if !web_links.is_empty() {
            let menu_open = self.web_links_menu_open;
            let trigger = div()
                .id("req-web-links-trigger")
                .h(px(26.))
                .px_2()
                .rounded(px(6.))
                .bg(rgb(if menu_open {
                    tokens.surface_muted
                } else {
                    tokens.surface_subtle
                }))
                .border_1()
                .border_color(rgb(if menu_open {
                    tokens.accent
                } else {
                    tokens.border
                }))
                .cursor_pointer()
                .hover(|el| el.bg(rgb(tokens.surface_muted)))
                .flex()
                .items_center()
                .gap_1()
                .text_color(rgb(tokens.text))
                .child(Icon::External.render(13.))
                .child(Icon::ChevronDown.render(11.))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.web_links_menu_open = !this.web_links_menu_open;
                    cx.notify();
                }));

            let mut menu_wrapper = div().relative().child(trigger);
            if menu_open {
                let mut menu_panel = div()
                    .id("req-web-links-menu")
                    .mt_1()
                    .min_w(px(180.))
                    .max_w(px(280.))
                    .p_1()
                    .rounded(px(8.))
                    .bg(rgb(tokens.surface))
                    .border_1()
                    .border_color(rgb(tokens.border))
                    .shadow_md()
                    .flex()
                    .flex_col()
                    .gap_0p5()
                    .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                        this.web_links_menu_open = false;
                        cx.notify();
                    }));
                for (idx, link) in web_links.iter().enumerate() {
                    let url = link.url.clone();
                    let label = link.label.clone();
                    menu_panel = menu_panel.child(
                        div()
                            .id(SharedString::from(format!("req-web-link-{idx}")))
                            .px_2()
                            .py_1p5()
                            .rounded(px(5.))
                            .cursor_pointer()
                            .hover(|el| el.bg(rgb(tokens.surface_subtle)))
                            .flex()
                            .items_center()
                            .gap_2()
                            .text_size(px(12.))
                            .text_color(rgb(tokens.text))
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .text_color(rgb(tokens.text_muted))
                                    .child(Icon::External.render(12.)),
                            )
                            .child(div().flex_1().min_w_0().truncate().child(label))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.web_links_menu_open = false;
                                cx.open_url(&url);
                                cx.notify();
                            })),
                    );
                }
                menu_wrapper = menu_wrapper.child(
                    gpui::deferred(
                        gpui::anchored()
                            .snap_to_window_with_margin(px(8.))
                            .child(menu_panel),
                    )
                    .with_priority(20),
                );
            }
            header_actions = header_actions.child(menu_wrapper);
        }
        header_actions = header_actions.child(
            IconButton::new(Icon::Close, "关闭详情")
                .theme(self.theme)
                .render()
                .on_click(cx.listener(|this, _, _, cx| {
                    this.selected_item_id = None;
                    this.detail = None;
                    this.web_links_menu_open = false;
                    cx.notify();
                })),
        );

        let mut body = div()
            .id("req-detail-scroll")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.detail_scroll)
            .flex()
            .flex_col()
            .gap_3()
            .p_3()
            .child(
                div()
                    .flex_shrink_0()
                    .text_size(px(14.5))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(rgb(tokens.text))
                    .child(item.title.clone()),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .flex()
                    .flex_wrap()
                    .gap_2()
                    .child(meta_chip("状态", &item.status_name, tokens))
                    .child(meta_chip(
                        "优先级",
                        if item.priority_label.is_empty() {
                            item.priority_level.label()
                        } else {
                            &item.priority_label
                        },
                        tokens,
                    ))
                    .when_some(item.assignee.as_deref(), |el, v| {
                        el.child(meta_chip("负责人", v, tokens))
                    })
                    .when_some(item.project.as_deref(), |el, v| {
                        el.child(meta_chip("项目", v, tokens))
                    })
                    .when_some(item.iteration.as_deref(), |el, v| {
                        el.child(meta_chip("迭代", v, tokens))
                    }),
            );

        if self.loading_detail {
            body = body.child(
                div()
                    .text_size(px(12.))
                    .text_color(rgb(tokens.text_muted))
                    .child("正在加载详情..."),
            );
        } else if let Some(detail) = &self.detail {
            if !detail.transitions.is_empty() {
                let mut tr_row = div().flex_shrink_0().flex().flex_wrap().gap_1p5();
                for tr in &detail.transitions {
                    let tid = tr.id.clone();
                    let target = tr.target_status_id.clone();
                    let iid = detail.item.id.clone();
                    tr_row = tr_row.child(
                        Button::new(tr.name.clone())
                            .kind(ButtonKind::Glass)
                            .size(ButtonSize::Small)
                            .theme(self.theme)
                            .render()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.trigger_mutate(
                                    MutateRequest::Transition {
                                        item_id: iid.clone(),
                                        transition_id: tid.clone(),
                                        target_status_id: target.clone(),
                                    },
                                    "状态已更新",
                                    cx,
                                );
                            })),
                    );
                }
                body = body.child(section_block("状态流转", tr_row, tokens));
            }

            if !detail.description.trim().is_empty() {
                body = body.child(section_block(
                    "描述",
                    div()
                        .p_2p5()
                        .rounded(px(6.))
                        .bg(rgb(tokens.surface_subtle))
                        .text_size(px(12.5))
                        .text_color(rgb(tokens.text))
                        .child(detail.description.clone()),
                    tokens,
                ));
            }

            if !detail.fields.is_empty() {
                let mut fields_col = div().flex().flex_col().gap_1p5();
                for f in &detail.fields {
                    fields_col = fields_col.child(
                        div()
                            .flex()
                            .justify_between()
                            .gap_2()
                            .text_size(px(12.))
                            .child(
                                div()
                                    .text_color(rgb(tokens.text_muted))
                                    .child(f.name.clone()),
                            )
                            .child(
                                div()
                                    .text_color(rgb(tokens.text))
                                    .child(f.value.clone()),
                            ),
                    );
                }
                body = body.child(section_block("扩展属性", fields_col, tokens));
            }

            if !detail.children.is_empty() {
                let mut children_col = div().flex().flex_col().gap_1();
                for child in &detail.children {
                    let cid = child.id.clone();
                    children_col = children_col.child(
                        div()
                            .id(SharedString::from(format!("req-child-{cid}")))
                            .px_2()
                            .py_1()
                            .rounded(px(5.))
                            .bg(rgb(tokens.surface_subtle))
                            .cursor_pointer()
                            .hover(|el| el.bg(rgb(tokens.surface_muted)))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.select_item(cid.clone(), cx);
                            }))
                            .text_size(px(12.))
                            .text_color(rgb(tokens.text))
                            .child(format!(
                                "{} {} [{}]",
                                child.key, child.title, child.status_name
                            )),
                    );
                }
                body = body.child(section_block("子工作项", children_col, tokens));
            }

            let mut comments_col = div().flex().flex_col().gap_2();
            for c in &detail.comments {
                comments_col = comments_col.child(
                    div()
                        .p_2()
                        .rounded(px(6.))
                        .bg(rgb(tokens.surface_subtle))
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(
                            div()
                                .text_size(px(11.))
                                .font_weight(gpui::FontWeight::MEDIUM)
                                .text_color(rgb(tokens.text_muted))
                                .child(c.author.clone()),
                        )
                        .child(
                            div()
                                .text_size(px(12.))
                                .text_color(rgb(tokens.text))
                                .child(c.body.clone()),
                        ),
                );
            }
            if self.current_meta().is_some_and(|m| m.supports_write) {
                let iid = detail.item.id.clone();
                comments_col = comments_col.child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(div().flex_1().min_w_0().child(self.comment_input.clone()))
                        .child(
                            Button::new("发送")
                                .kind(ButtonKind::Primary)
                                .size(ButtonSize::Small)
                                .theme(self.theme)
                                .render()
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    let text =
                                        this.comment_input.read(cx).value().trim().to_owned();
                                    if !text.is_empty() {
                                        this.comment_input
                                            .update(cx, |e, cx| e.set_value("", cx));
                                        this.trigger_mutate(
                                            MutateRequest::Comment {
                                                item_id: iid.clone(),
                                                body: text,
                                            },
                                            "评论已发送",
                                            cx,
                                        );
                                    }
                                })),
                        ),
                );
            }
            body = body.child(section_block("动态与评论", comments_col, tokens));
        }

        Some(
            div()
                .w(px(420.))
                .flex_shrink_0()
                .h_full()
                .flex()
                .flex_col()
                .bg(rgb(tokens.surface))
                .border_l_1()
                .border_color(rgb(tokens.border))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .px_3()
                        .py_2()
                        .border_b_1()
                        .border_color(rgb(tokens.border))
                        .child(
                            div()
                                .text_size(px(12.))
                                .font_weight(gpui::FontWeight::MEDIUM)
                                .text_color(rgb(tokens.text_muted))
                                .child(item.key.clone()),
                        )
                        .child(header_actions),
                )
                .child(body),
        )
    }

    fn render_create_dialog(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let form = self.create_dialog.as_ref()?;
        let tokens = self.theme.tokens();
        let weak_close = cx.entity().downgrade();
        let mut content = div()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .text_size(px(15.))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(rgb(tokens.text))
                    .child("新建工作项"),
            )
            .child(form.title.clone())
            .child(form.item_type.clone())
            .child(form.description.clone());
        if let Some(err) = &form.error {
            content = content.child(
                div()
                    .text_size(px(12.))
                    .text_color(rgb(tokens.danger))
                    .child(err.clone()),
            );
        }
        content = content.child(
            div()
                .flex()
                .justify_end()
                .gap_2()
                .child(
                    Button::new("取消")
                        .kind(ButtonKind::Glass)
                        .size(ButtonSize::Small)
                        .theme(self.theme)
                        .render()
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.create_dialog = None;
                            cx.notify();
                        })),
                )
                .child(
                    Button::new("创建")
                        .kind(ButtonKind::Primary)
                        .size(ButtonSize::Small)
                        .theme(self.theme)
                        .render()
                        .on_click(cx.listener(|this, _, _, cx| {
                            let Some(form) = this.create_dialog.as_mut() else {
                                return;
                            };
                            let title = form.title.read(cx).value().trim().to_owned();
                            if title.is_empty() {
                                form.error = Some("标题不能为空".into());
                                cx.notify();
                                return;
                            }
                            let description = form.description.read(cx).value().trim().to_owned();
                            let item_type = form.item_type.read(cx).value().trim().to_owned();
                            let priority_level = form.priority;
                            this.create_dialog = None;
                            this.trigger_mutate(
                                MutateRequest::Create {
                                    title,
                                    description,
                                    item_type,
                                    priority_level,
                                    parent_id: None,
                                },
                                "已创建工作项",
                                cx,
                            );
                        })),
                ),
        );
        Some(
            Dialog::new("req-create-dialog", content)
                .width(460.)
                .theme(self.theme)
                .on_close(move |_, _, cx| {
                    let _ = weak_close.update(cx, |this, cx| {
                        this.create_dialog = None;
                        cx.notify();
                    });
                })
                .render(),
        )
    }
}

fn meta_chip(label: &str, value: &str, tokens: gpui_glint::theme::ThemeTokens) -> impl IntoElement {
    div()
        .px_2()
        .py_0p5()
        .rounded(px(5.))
        .bg(rgb(tokens.surface_subtle))
        .text_size(px(11.5))
        .text_color(rgb(tokens.text))
        .child(format!("{label}: {value}"))
}

fn section_block(
    title: &str,
    content: impl IntoElement,
    tokens: gpui_glint::theme::ThemeTokens,
) -> impl IntoElement {
    div()
        .flex_shrink_0()
        .flex()
        .flex_col()
        .gap_1p5()
        .child(
            div()
                .text_size(px(11.5))
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(rgb(tokens.text_muted))
                .child(title.to_owned()),
        )
        .child(content)
}

impl Render for ReqWorkspace {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = self.theme.tokens();
        let filtered = self.filtered_items(cx);
        let main_view = match self.layout {
            LayoutMode::List => self.render_list_view(&filtered, cx).into_any_element(),
            LayoutMode::Kanban => self.render_kanban_view(&filtered, cx).into_any_element(),
        };

        let mut center = div()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .h_full()
            .flex()
            .flex_col()
            .bg(rgb(tokens.canvas))
            .child(self.render_toolbar(cx));

        if let Some(err) = &self.error {
            center = center.child(
                div()
                    .px_3()
                    .py_2()
                    .bg(rgb(tokens.surface_muted))
                    .text_size(px(12.))
                    .text_color(rgb(tokens.danger))
                    .child(err.clone()),
            );
        }
        center = center.child(main_view);

        let mut content = div()
            .size_full()
            .relative()
            .flex()
            .child(center)
            .when_some(self.render_detail_drawer(cx), |el, drawer| el.child(drawer))
            .child(self.toasts.clone());

        if let Some(form) = &self.source_dialog {
            let editing_id = form.editing_id;
            let on_delete: Option<Box<dyn Fn(&mut Self, &mut Window, &mut Context<Self>)>> =
                editing_id.map(|id| {
                    Box::new(
                        move |this: &mut Self, _: &mut Window, cx: &mut Context<Self>| {
                            this.sources.retain(|s| s.id != id);
                            if this.active_source == Some(id) {
                                this.active_source = this.sources.first().map(|s| s.id);
                                if let Some(next) = this.active_source {
                                    this.load_source(next, cx);
                                }
                            }
                            this.source_dialog = None;
                            this.persist_config();
                            cx.notify();
                        },
                    ) as Box<dyn Fn(&mut Self, &mut Window, &mut Context<Self>)>
                });
            content = content.child(form.render(
                self.theme,
                cx,
                |this, kind, _, cx| {
                    if let Some(f) = &mut this.source_dialog {
                        f.kind = kind;
                        cx.notify();
                    }
                },
                |this, _, cx| {
                    let theme = this.theme;
                    if let Some(f) = &mut this.source_dialog {
                        let existing = f.collect_current_settings(cx);
                        f.load_plugin_fields(&existing, theme, cx);
                        cx.notify();
                    }
                },
                |this, _, cx| {
                    let built = this.source_dialog.as_ref().map(|f| f.build_config(cx));
                    match built {
                        Some(Ok(cfg)) => {
                            let id = cfg.id;
                            if let Some(slot) = this.sources.iter_mut().find(|s| s.id == id) {
                                *slot = cfg;
                            } else {
                                this.sources.push(cfg);
                            }
                            this.source_dialog = None;
                            this.persist_config();
                            this.load_source(id, cx);
                            this.push_toast("数据源已保存", ToastKind::Success, cx);
                        }
                        Some(Err(err)) => {
                            if let Some(f) = &mut this.source_dialog {
                                f.error = Some(err);
                                cx.notify();
                            }
                        }
                        None => {}
                    }
                },
                on_delete,
                |this, _, cx| {
                    this.source_dialog = None;
                    cx.notify();
                },
            ));
        }

        if let Some(dialog) = self.render_create_dialog(cx) {
            content = content.child(dialog);
        }

        let sidebar = self.render_sidebar(cx).into_any_element();
        let resize_handle = ResizableDivider::horizontal("req-sidebar-resize")
            .theme(self.theme)
            .dragging(self.sidebar_resize.is_some())
            .on_drag_start(cx.listener(|this, event: &gpui::MouseDownEvent, _, cx| {
                this.sidebar_resize = Some((event.position.x, this.sidebar_width));
                cx.stop_propagation();
            }))
            .into_any_element();

        let root = if let Some(shell) = self.shell.clone() {
            let topbar = self.render_topbar(cx);
            shell(WorkspaceSlots {
                topbar,
                sidebar,
                content: content.into_any_element(),
                sidebar_width: self.sidebar_width,
                sidebar_visible: true,
                sidebar_resize_handle: Some(resize_handle),
                content_manages_islands: false,
                theme: self.theme,
            })
        } else {
            div()
                .size_full()
                .flex()
                .child(sidebar)
                .child(resize_handle)
                .child(content)
                .into_any_element()
        };

        div()
            .size_full()
            .on_mouse_move(cx.listener(|this, event: &gpui::MouseMoveEvent, _, cx| {
                if let Some((start_x, start_w)) = this.sidebar_resize {
                    let delta: f32 = (event.position.x - start_x).into();
                    this.sidebar_width =
                        (start_w + delta).clamp(SIDEBAR_MIN_WIDTH, SIDEBAR_MAX_WIDTH);
                    cx.notify();
                }
            }))
            .on_mouse_up(
                gpui::MouseButton::Left,
                cx.listener(|this, _, _, _| {
                    if this.sidebar_resize.take().is_some() {
                        this.persist_config();
                    }
                }),
            )
            .child(root)
    }
}
