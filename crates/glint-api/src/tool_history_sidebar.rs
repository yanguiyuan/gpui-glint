//! Native GPUI right-sidebar view for `web.sidebar` plugins with `panel = "tool_history"`.
//!
//! Displays MCP / external tool-call history filtered by the plugin's declared source,
//! grouped by session (`workspace_id`), workspace path, date, or flat list, and reuses
//! `mcp_result_view::PreviewState` for rich result inspection.

use std::collections::{BTreeMap, HashSet};
use std::time::Duration;

use gpui::{
    AppContext as _, ClipboardItem, Context, Entity, FontWeight, InteractiveElement as _,
    IntoElement, ParentElement as _, Render, SharedString, StatefulInteractiveElement as _,
    Styled as _, Subscription, Task, Window, div, prelude::FluentBuilder as _, px, rgb,
};
use gpui_glint::components::{CodeCard, Icon, IconButton, TextEntry};
use gpui_glint::theme::ThemePreset;

use crate::{
    mcp_history, mcp_result_view,
    plugins::{ResolvedWebSidebar, WebSidebarGroupBy},
    storage::Store,
    tool_sources,
};

struct HistoryGroup {
    key: String,
    title: String,
    subtitle: String,
    badge: String,
    latest_ms: i64,
    latest_time: String,
    failed_count: usize,
    rows: Vec<mcp_history::Summary>,
}

pub struct ToolHistorySidebar {
    config: ResolvedWebSidebar,
    theme: ThemePreset,
    active: bool,
    search: Entity<TextEntry>,
    last_query: String,
    status_filter: usize,
    rows: Vec<mcp_history::Summary>,
    total: usize,
    expanded_groups: HashSet<String>,
    user_toggled_groups: HashSet<String>,
    selected: Option<mcp_history::Record>,
    detail_tab: usize,
    preview: Option<mcp_result_view::PreviewState>,
    detail_raw: Entity<CodeCard>,
    loading: bool,
    error: Option<String>,
    refresh_task: Option<Task<()>>,
    record_task: Option<Task<()>>,
    poll_task: Option<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

impl ToolHistorySidebar {
    pub fn new(config: ResolvedWebSidebar, theme: ThemePreset, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| TextEntry::new(cx, "搜索工具、会话、目录或错误…", "").theme(theme));
        let detail_raw = cx.new(|cx| {
            CodeCard::new(cx, "json", "")
                .theme(theme)
                .read_only(true)
                .show_header(false)
                .soft_wrap(true)
                .viewport()
        });
        let search_sub = cx.observe(&search, |this, entry, cx| {
            let next = entry.read(cx).value().to_string();
            if next != this.last_query {
                this.last_query = next;
                this.refresh(false, cx);
            }
        });
        Self {
            config,
            theme,
            active: false,
            search,
            last_query: String::new(),
            status_filter: 0,
            rows: Vec::new(),
            total: 0,
            expanded_groups: HashSet::new(),
            user_toggled_groups: HashSet::new(),
            selected: None,
            detail_tab: 0,
            preview: None,
            detail_raw,
            loading: false,
            error: None,
            refresh_task: None,
            record_task: None,
            poll_task: None,
            _subscriptions: vec![search_sub],
        }
    }

    pub fn set_theme(&mut self, theme: ThemePreset, cx: &mut Context<Self>) {
        if self.theme == theme {
            return;
        }
        self.theme = theme;
        self.search.update(cx, |s, cx| s.set_theme(theme, cx));
        self.detail_raw.update(cx, |c, cx| c.set_theme(theme, cx));
        if let Some(preview) = &mut self.preview {
            preview.set_theme(theme, cx);
        }
        cx.notify();
    }

    pub fn update_config(&mut self, config: ResolvedWebSidebar, cx: &mut Context<Self>) {
        if self.config == config {
            return;
        }
        self.config = config;
        if self.active {
            self.restart_poll(cx);
            self.refresh(true, cx);
        }
        cx.notify();
    }

    pub fn set_active(&mut self, active: bool, cx: &mut Context<Self>) {
        if self.active == active {
            return;
        }
        self.active = active;
        if active {
            self.refresh(true, cx);
            self.restart_poll(cx);
        } else {
            self.poll_task = None;
        }
        cx.notify();
    }

    fn restart_poll(&mut self, cx: &mut Context<Self>) {
        let interval = Duration::from_secs(self.config.poll_interval_secs.max(2));
        self.poll_task = Some(cx.spawn(async move |weak, cx| {
            loop {
                cx.background_executor().timer(interval).await;
                let keep_going = weak
                    .update(cx, |this, cx| {
                        if !this.active {
                            return false;
                        }
                        this.refresh(true, cx);
                        true
                    })
                    .unwrap_or(false);
                if !keep_going {
                    break;
                }
            }
        }));
    }

    pub fn refresh(&mut self, sync_external: bool, cx: &mut Context<Self>) {
        if self.loading && !sync_external {
            // Allow user-triggered filter changes to supersede in-flight load.
        } else if self.loading {
            return;
        }
        self.loading = true;
        let query = self.search.read(cx).value().to_string();
        let success = match self.status_filter {
            1 => Some(true),
            2 => Some(false),
            _ => None,
        };
        let config = self.config.clone();
        let work = cx.background_executor().spawn(async move {
            let path = Store::default_path()?;
            let mut store = Store::open(&path)?;
            let sources = store.tool_call_sources().unwrap_or_default();
            let resolved_source = resolve_source(&config, &sources);
            if sync_external && let Some(src) = &resolved_source {
                if let Ok(batch) = tool_sources::fetch_source_batch(src) {
                    let _ = store.apply_sync_batch(&batch);
                }
            }
            let source_id_filter: Option<String> = config
                .source_id
                .clone()
                .or_else(|| resolved_source.as_ref().map(|s| s.id.clone()));
            let page = store.mcp_call_page_for_source(
                source_id_filter.as_deref(),
                &query,
                success,
                None,
                config.limit,
            )?;
            Ok::<mcp_history::Page, String>(page)
        });
        self.refresh_task = Some(cx.spawn(async move |weak, cx| {
            let result = work.await;
            let _ = weak.update(cx, |this, cx| {
                this.loading = false;
                this.refresh_task = None;
                match result {
                    Ok(page) => {
                        this.error = None;
                        this.rows = page.rows;
                        this.total = page.total;
                        this.ensure_default_expanded();
                    }
                    Err(err) => {
                        this.error = Some(err);
                    }
                }
                cx.notify();
            });
        }));
    }

    fn ensure_default_expanded(&mut self) {
        let groups = self.build_groups();
        if let Some(first) = groups.first()
            && !self.user_toggled_groups.contains(&first.key)
        {
            self.expanded_groups.insert(first.key.clone());
        }
    }

    fn select_call(&mut self, id: i64, cx: &mut Context<Self>) {
        if self
            .selected
            .as_ref()
            .is_some_and(|rec| rec.summary.id == id)
        {
            return;
        }
        let work = cx.background_executor().spawn(async move {
            let path = Store::default_path()?;
            let store = Store::open(&path)?;
            store.mcp_call_record(id)
        });
        self.record_task = Some(cx.spawn(async move |weak, cx| {
            let result = work.await;
            let _ = weak.update(cx, |this, cx| {
                this.record_task = None;
                match result {
                    Ok(record) => {
                        this.preview =
                            mcp_result_view::PreviewState::from_record(&record, this.theme, cx);
                        this.selected = Some(record);
                        this.sync_detail_raw(cx);
                    }
                    Err(err) => {
                        this.error = Some(err);
                    }
                }
                cx.notify();
            });
        }));
    }

    fn sync_detail_raw(&mut self, cx: &mut Context<Self>) {
        let Some(record) = &self.selected else {
            return;
        };
        let text = match self.detail_tab {
            0 => serde_json::to_string_pretty(&record.result).unwrap_or_default(),
            1 => serde_json::to_string_pretty(&record.arguments).unwrap_or_default(),
            _ => {
                let meta = serde_json::json!({
                    "id": record.summary.id,
                    "source_id": record.summary.source_id,
                    "client": record.summary.client,
                    "tool": record.summary.tool,
                    "session_id": record.summary.session_id,
                    "turn_id": record.summary.turn_id,
                    "workspace": gpui_glint::paths::display_path(&record.summary.workspace),
                    "started_at": record.summary.timestamp(),
                    "duration_ms": record.summary.duration_ms,
                    "success": record.summary.success,
                    "error": record.error,
                    "meta": record.meta,
                });
                serde_json::to_string_pretty(&meta).unwrap_or_default()
            }
        };
        self.detail_raw.update(cx, |card, cx| {
            card.set_language("json", cx);
            card.set_content(text, cx);
        });
    }

    fn build_groups(&self) -> Vec<HistoryGroup> {
        if self.config.group_by == WebSidebarGroupBy::None {
            if self.rows.is_empty() {
                return Vec::new();
            }
            let latest_ms = self.rows[0].started_at_ms;
            let latest_time = self.rows[0].time();
            let failed_count = self.rows.iter().filter(|r| !r.success).count();
            return vec![HistoryGroup {
                key: "__all__".into(),
                title: "全部调用".into(),
                subtitle: String::new(),
                badge: String::new(),
                latest_ms,
                latest_time,
                failed_count,
                rows: self.rows.clone(),
            }];
        }

        let mut map: BTreeMap<String, HistoryGroup> = BTreeMap::new();
        for row in &self.rows {
            let (key, title, subtitle, badge) = match self.config.group_by {
                WebSidebarGroupBy::Session => {
                    let sid = row.session_id.trim();
                    let key = if sid.is_empty() {
                        "__no_session__".to_owned()
                    } else {
                        sid.to_owned()
                    };
                    let clean_ws = gpui_glint::paths::display_path(&row.workspace);
                    let folder = workspace_basename(&clean_ws);
                    let title = if !folder.is_empty() {
                        folder
                    } else if !sid.is_empty() {
                        sid.to_owned()
                    } else {
                        "未分组会话".to_owned()
                    };
                    let badge = if !sid.is_empty() {
                        sid.to_owned()
                    } else {
                        String::new()
                    };
                    (key, title, clean_ws, badge)
                }
                WebSidebarGroupBy::Workspace => {
                    let clean_ws = gpui_glint::paths::display_path(&row.workspace);
                    let key = if clean_ws.is_empty() {
                        "__no_workspace__".to_owned()
                    } else {
                        clean_ws.clone()
                    };
                    let folder = workspace_basename(&clean_ws);
                    let title = if folder.is_empty() {
                        "未知目录".to_owned()
                    } else {
                        folder
                    };
                    (key, title, clean_ws, String::new())
                }
                WebSidebarGroupBy::Date => {
                    let date = row.date();
                    (date.clone(), date, String::new(), String::new())
                }
                WebSidebarGroupBy::None => unreachable!(),
            };

            let entry = map.entry(key.clone()).or_insert_with(|| HistoryGroup {
                key,
                title: title.clone(),
                subtitle: subtitle.clone(),
                badge: badge.clone(),
                latest_ms: row.started_at_ms,
                latest_time: row.time(),
                failed_count: 0,
                rows: Vec::new(),
            });
            if row.started_at_ms > entry.latest_ms {
                entry.latest_ms = row.started_at_ms;
                entry.latest_time = row.time();
            }
            if entry.subtitle.is_empty() && !subtitle.is_empty() {
                entry.subtitle = subtitle;
                if entry.title == entry.badge || entry.title == "未分组会话" {
                    entry.title = title;
                }
            }
            if !row.success {
                entry.failed_count += 1;
            }
            entry.rows.push(row.clone());
        }

        let mut groups: Vec<HistoryGroup> = map.into_values().collect();
        groups.sort_by(|a, b| b.latest_ms.cmp(&a.latest_ms));
        groups
    }

    fn render_header(&self, cx: &mut Context<Self>) -> gpui::Div {
        let tokens = self.theme.tokens();
        let filters = [(0, "全部"), (1, "成功"), (2, "失败")];
        div()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .gap_2()
            .px_3()
            .py_2p5()
            .border_b_1()
            .border_color(rgb(tokens.border_subtle))
            .bg(rgb(tokens.surface))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .min_w_0()
                            .child(
                                Icon::Clock
                                    .render(14.)
                                    .text_color(rgb(tokens.accent)),
                            )
                            .child(
                                div()
                                    .truncate()
                                    .text_size(px(13.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(rgb(tokens.text))
                                    .child(SharedString::from(self.config.title.clone())),
                            )
                            .child(
                                div()
                                    .px_1p5()
                                    .py(px(1.))
                                    .rounded(px(999.))
                                    .bg(rgb(tokens.surface_subtle))
                                    .text_size(px(10.5))
                                    .text_color(rgb(tokens.text_muted))
                                    .child(format!("{}", self.total)),
                            ),
                    )
                    .child(
                        IconButton::new(Icon::Refresh, "立即同步并刷新")
                            .plain()
                            .theme(self.theme)
                            .render()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.refresh(true, cx);
                            })),
                    ),
            )
            .child(self.search.clone())
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .children(filters.into_iter().map(|(idx, label)| {
                        let active = self.status_filter == idx;
                        div()
                            .id(("web-sidebar-filter", idx))
                            .px_2p5()
                            .py(px(3.))
                            .rounded(px(999.))
                            .cursor_pointer()
                            .text_size(px(11.5))
                            .bg(rgb(if active {
                                tokens.accent_tint
                            } else {
                                tokens.surface_subtle
                            }))
                            .text_color(rgb(if active {
                                tokens.accent
                            } else {
                                tokens.text_muted
                            }))
                            .hover(|s| s.bg(rgb(tokens.surface_hover)))
                            .child(label)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if this.status_filter != idx {
                                    this.status_filter = idx;
                                    this.refresh(false, cx);
                                    cx.notify();
                                }
                            }))
                    })),
            )
    }

    fn render_list(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let tokens = self.theme.tokens();
        if let Some(err) = &self.error {
            return div()
                .flex_1()
                .min_h_0()
                .p_3()
                .text_size(px(12.))
                .text_color(rgb(tokens.danger))
                .child(SharedString::from(format!("加载失败：{err}")))
                .into_any_element();
        }

        let groups = self.build_groups();
        if groups.is_empty() {
            return div()
                .flex_1()
                .min_h_0()
                .flex()
                .items_center()
                .justify_center()
                .p_4()
                .text_size(px(12.))
                .text_color(rgb(tokens.text_muted))
                .child(if self.loading {
                    "正在加载调用记录…"
                } else {
                    "暂无匹配的调用记录"
                })
                .into_any_element();
        }

        let selected_id = self.selected.as_ref().map(|r| r.summary.id);
        let flat = self.config.group_by == WebSidebarGroupBy::None;

        let mut list = div()
            .id("web-tool-history-list")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap_2()
            .p_2();

        for (group_idx, group) in groups.into_iter().enumerate() {
            let expanded = flat || self.expanded_groups.contains(&group.key);
            let group_key = group.key.clone();
            let count = group.rows.len();

            let mut card = div()
                .flex()
                .flex_col()
                .rounded(px(8.))
                .border_1()
                .border_color(rgb(tokens.border_subtle))
                .bg(rgb(tokens.surface))
                .overflow_hidden();

            if !flat {
                let mut header = div()
                    .id(("web-sidebar-group", group_idx))
                    .px_2p5()
                    .py_2()
                    .cursor_pointer()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .bg(rgb(tokens.surface_subtle))
                    .hover(|s| s.bg(rgb(tokens.surface_hover)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.user_toggled_groups.insert(group_key.clone());
                        if !this.expanded_groups.remove(&group_key) {
                            this.expanded_groups.insert(group_key.clone());
                        }
                        cx.notify();
                    }))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .min_w_0()
                            .child(
                                (if expanded {
                                    Icon::ChevronDown
                                } else {
                                    Icon::ChevronRight
                                })
                                .render(12.)
                                .text_color(rgb(tokens.text_muted)),
                            )
                            .child(
                                Icon::Folder
                                    .render(12.)
                                    .text_color(rgb(tokens.accent)),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(px(12.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(rgb(tokens.text))
                                    .child(SharedString::from(group.title.clone())),
                            )
                            .when(group.failed_count > 0, |row| {
                                row.child(
                                    div()
                                        .px_1p5()
                                        .py(px(1.))
                                        .rounded(px(999.))
                                        .bg(rgb(tokens.surface))
                                        .text_size(px(10.))
                                        .text_color(rgb(tokens.danger))
                                        .child(format!("{} 失败", group.failed_count)),
                                )
                            })
                            .child(
                                div()
                                    .px_1p5()
                                    .py(px(1.))
                                    .rounded(px(999.))
                                    .bg(rgb(tokens.surface))
                                    .text_size(px(10.))
                                    .text_color(rgb(tokens.text_muted))
                                    .child(format!("{count}")),
                            ),
                    );

                if !group.badge.is_empty() || !group.subtitle.is_empty() {
                    header = header.child(
                        div()
                            .pl(px(18.))
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .min_w_0()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .font_family("Menlo")
                                    .text_size(px(10.5))
                                    .text_color(rgb(tokens.text_muted))
                                    .child(SharedString::from(if !group.badge.is_empty() {
                                        group.badge.clone()
                                    } else {
                                        group.subtitle.clone()
                                    })),
                            )
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .text_size(px(10.))
                                    .text_color(rgb(tokens.text_muted))
                                    .child(SharedString::from(group.latest_time.clone())),
                            ),
                    );
                }

                card = card.child(header);
            }

            if expanded {
                let mut rows_col = div().flex().flex_col();
                for row in group.rows {
                    let row_id = row.id;
                    let is_selected = selected_id == Some(row_id);
                    let dot_color = if row.success {
                        tokens.success
                    } else {
                        tokens.danger
                    };
                    let preview_line = if row.arg_preview.is_empty() {
                        row.client.clone()
                    } else {
                        row.arg_preview.clone()
                    };
                    rows_col = rows_col.child(
                        div()
                            .id(("web-sidebar-call", row_id as usize))
                            .px_2p5()
                            .py_1p5()
                            .border_t_1()
                            .border_color(rgb(tokens.border_subtle))
                            .cursor_pointer()
                            .bg(rgb(if is_selected {
                                tokens.accent_tint
                            } else {
                                tokens.surface
                            }))
                            .hover(|s| {
                                s.bg(rgb(if is_selected {
                                    tokens.accent_tint
                                } else {
                                    tokens.surface_hover
                                }))
                            })
                            .flex()
                            .flex_col()
                            .gap_0p5()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.select_call(row_id, cx);
                            }))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap_2()
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap_1p5()
                                            .min_w_0()
                                            .child(
                                                div()
                                                    .w(px(6.))
                                                    .h(px(6.))
                                                    .rounded(px(999.))
                                                    .flex_shrink_0()
                                                    .bg(rgb(dot_color)),
                                            )
                                            .child(
                                                div()
                                                    .truncate()
                                                    .text_size(px(12.))
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .text_color(rgb(tokens.text))
                                                    .child(SharedString::from(row.tool.clone())),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .flex_shrink_0()
                                            .text_size(px(10.5))
                                            .text_color(rgb(tokens.text_muted))
                                            .child(format!("{} · {} ms", row.time(), row.duration_ms)),
                                    ),
                            )
                            .when(!preview_line.is_empty(), |item| {
                                item.child(
                                    div()
                                        .pl(px(12.))
                                        .truncate()
                                        .font_family("Menlo")
                                        .text_size(px(10.5))
                                        .text_color(rgb(tokens.text_muted))
                                        .child(SharedString::from(preview_line)),
                                )
                            }),
                    );
                }
                card = card.child(rows_col);
            }

            list = list.child(card);
        }

        list.into_any_element()
    }

    fn render_detail(&self, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        let record = self.selected.as_ref()?;
        let tokens = self.theme.tokens();
        let tabs = [(0, "结果"), (1, "参数"), (2, "元信息")];
        let copy_payload = if self.detail_tab == 0 {
            self.preview
                .as_ref()
                .and_then(|p| p.copy_text())
                .map(str::to_owned)
                .unwrap_or_else(|| {
                    serde_json::to_string_pretty(&record.result).unwrap_or_default()
                })
        } else {
            self.detail_raw.read(cx).content().to_string()
        };

        let body = if self.detail_tab == 0
            && let Some(preview) = &self.preview
        {
            preview.render_embedded(self.theme).into_any_element()
        } else {
            div()
                .size_full()
                .min_h_0()
                .child(self.detail_raw.clone())
                .into_any_element()
        };

        Some(
            div()
                .h(px(280.))
                .flex_shrink_0()
                .border_t_1()
                .border_color(rgb(tokens.border))
                .bg(rgb(tokens.surface))
                .flex()
                .flex_col()
                .min_h_0()
                .child(
                    div()
                        .flex_shrink_0()
                        .px_2p5()
                        .py_1p5()
                        .border_b_1()
                        .border_color(rgb(tokens.border_subtle))
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_1()
                                .children(tabs.into_iter().map(|(idx, label)| {
                                    let active = self.detail_tab == idx;
                                    div()
                                        .id(("web-sidebar-detail-tab", idx))
                                        .px_2()
                                        .py(px(2.))
                                        .rounded(px(5.))
                                        .cursor_pointer()
                                        .text_size(px(11.5))
                                        .bg(rgb(if active {
                                            tokens.accent_tint
                                        } else {
                                            tokens.surface
                                        }))
                                        .text_color(rgb(if active {
                                            tokens.accent
                                        } else {
                                            tokens.text_muted
                                        }))
                                        .hover(|s| s.bg(rgb(tokens.surface_hover)))
                                        .child(label)
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            if this.detail_tab != idx {
                                                this.detail_tab = idx;
                                                this.sync_detail_raw(cx);
                                                cx.notify();
                                            }
                                        }))
                                })),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_1()
                                .child(
                                    IconButton::new(Icon::Copy, "复制当前内容")
                                        .plain()
                                        .theme(self.theme)
                                        .render()
                                        .on_click(cx.listener(move |_, _, _, cx| {
                                            cx.write_to_clipboard(ClipboardItem::new_string(
                                                copy_payload.clone(),
                                            ));
                                        })),
                                )
                                .child(
                                    IconButton::new(Icon::Close, "关闭详情")
                                        .plain()
                                        .theme(self.theme)
                                        .render()
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.selected = None;
                                            this.preview = None;
                                            cx.notify();
                                        })),
                                ),
                        ),
                )
                .child(div().flex_1().min_h_0().p_2().child(body))
                .into_any_element(),
        )
    }
}

impl Render for ToolHistorySidebar {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = self.theme.tokens();
        let detail = self.render_detail(cx);
        div()
            .size_full()
            .min_h_0()
            .min_w_0()
            .overflow_hidden()
            .flex()
            .flex_col()
            .bg(rgb(tokens.canvas))
            .child(self.render_header(cx))
            .child(self.render_list(cx))
            .when_some(detail, |col, detail| col.child(detail))
    }
}

fn resolve_source(
    config: &ResolvedWebSidebar,
    sources: &[tool_sources::DataSource],
) -> Option<tool_sources::DataSource> {
    if let Some(id) = config.source_id.as_deref() {
        return sources.iter().find(|s| s.id == id).cloned();
    }
    if let Some(name) = config.source_name.as_deref()
        && let Some(found) = sources
            .iter()
            .find(|s| s.name.eq_ignore_ascii_case(name))
    {
        return Some(found.clone());
    }
    if let Some(driver) = config.source_driver.as_deref()
        && let Some(found) = sources
            .iter()
            .find(|s| s.driver.as_str().eq_ignore_ascii_case(driver))
    {
        return Some(found.clone());
    }
    None
}

fn workspace_basename(clean_path: &str) -> String {
    let trimmed = clean_path.trim().trim_end_matches(['\\', '/']);
    if trimmed.is_empty() {
        return String::new();
    }
    trimmed
        .rsplit(['\\', '/'])
        .next()
        .unwrap_or(trimmed)
        .to_owned()
}
