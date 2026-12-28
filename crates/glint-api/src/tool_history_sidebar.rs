//! Native GPUI right-sidebar view for `web.sidebar` plugins with `panel = "tool_history"`.
//!
//! Top bar provides a project/session `Select` switcher, search bar, and status filters.
//! Below it, each tool call renders as an inline collapsible accordion item that expands
//! in-place to show the native `mcp_result_view::PreviewState` / arguments / metadata.

use std::collections::BTreeMap;
use std::time::Duration;

use gpui::{
    AppContext as _, ClipboardItem, Context, Entity, FontWeight, InteractiveElement as _,
    IntoElement, ParentElement as _, Render, SharedString, StatefulInteractiveElement as _,
    Styled as _, Subscription, Task, Window, div, prelude::FluentBuilder as _, px, rgb,
};
use gpui_glint::components::{
    CodeCard, Icon, IconButton, RoundedCard, Select, SelectEvent, SelectOption, TextEntry,
};
use gpui_glint::theme::ThemePreset;

use crate::{
    mcp_history, mcp_result_view,
    storage::Store,
    tool_sources,
};
use glint_plugin_host::{ResolvedWebSidebar, WebSidebarGroupBy};

const ALL_GROUPS_KEY: &str = "__all__";

struct HistoryGroup {
    key: String,
    title: String,
    subtitle: String,
    badge: String,
    latest_ms: i64,
    failed_count: usize,
    rows: Vec<mcp_history::Summary>,
}

impl HistoryGroup {
    fn option_label(&self) -> String {
        let count = self.rows.len();
        let base = if !self.badge.is_empty() && self.title != self.badge {
            format!("{} · {}", self.title, self.badge)
        } else {
            self.title.clone()
        };
        if self.failed_count > 0 {
            format!("{base} ({count}, {} 失败)", self.failed_count)
        } else {
            format!("{base} ({count})")
        }
    }
}

pub struct ToolHistorySidebar {
    config: ResolvedWebSidebar,
    theme: ThemePreset,
    active: bool,
    group_select: Entity<Select>,
    selected_group: Option<String>,
    user_selected_group: bool,
    search: Entity<TextEntry>,
    last_query: String,
    status_filter: usize,
    rows: Vec<mcp_history::Summary>,
    total: usize,
    expanded_call_id: Option<i64>,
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
        let group_select = cx.new(|cx| {
            Select::new([SelectOption::new(ALL_GROUPS_KEY, "全部会话")], cx)
                .placeholder("选择项目 / 会话")
                .searchable(true)
                .theme(theme)
                .selected(ALL_GROUPS_KEY)
        });
        let search = cx.new(|cx| TextEntry::new(cx, "搜索工具、会话、目录或错误…", "").theme(theme));
        let detail_raw = cx.new(|cx| {
            CodeCard::new(cx, "json", "")
                .theme(theme)
                .read_only(true)
                .show_header(false)
                .soft_wrap(true)
                .viewport()
        });
        let group_sub = cx.subscribe(&group_select, |this, select, event: &SelectEvent, cx| {
            let SelectEvent::Changed(value) = event;
            select.update(cx, |s, cx| s.set_selected(Some(value.clone()), cx));
            this.selected_group = Some(value.to_string());
            this.user_selected_group = true;
            this.expanded_call_id = None;
            this.selected = None;
            this.preview = None;
            cx.notify();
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
            group_select,
            selected_group: None,
            user_selected_group: false,
            search,
            last_query: String::new(),
            status_filter: 0,
            rows: Vec::new(),
            total: 0,
            expanded_call_id: None,
            selected: None,
            detail_tab: 0,
            preview: None,
            detail_raw,
            loading: false,
            error: None,
            refresh_task: None,
            record_task: None,
            poll_task: None,
            _subscriptions: vec![group_sub, search_sub],
        }
    }

    pub fn set_theme(&mut self, theme: ThemePreset, cx: &mut Context<Self>) {
        if self.theme == theme {
            return;
        }
        self.theme = theme;
        self.group_select.update(cx, |s, cx| s.set_theme(theme, cx));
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
        if self.loading && sync_external {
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
                        this.sync_group_select(cx);
                    }
                    Err(err) => {
                        this.error = Some(err);
                    }
                }
                cx.notify();
            });
        }));
    }

    fn sync_group_select(&mut self, cx: &mut Context<Self>) {
        if self.config.group_by == WebSidebarGroupBy::None {
            return;
        }
        let groups = self.build_groups();
        let mut options = Vec::with_capacity(groups.len() + 1);
        for group in &groups {
            options.push(SelectOption::new(group.key.clone(), group.option_label()));
        }
        options.push(SelectOption::new(
            ALL_GROUPS_KEY,
            format!("全部 ({})", self.rows.len()),
        ));

        let still_exists = self.selected_group.as_deref().is_some_and(|key| {
            key == ALL_GROUPS_KEY || groups.iter().any(|g| g.key == key)
        });

        let next_selected = if self.user_selected_group && still_exists {
            self.selected_group.clone()
        } else {
            groups
                .first()
                .map(|g| g.key.clone())
                .or_else(|| Some(ALL_GROUPS_KEY.to_owned()))
        };
        self.selected_group = next_selected.clone();

        self.group_select.update(cx, |select, cx| {
            select.set_options(options, cx);
            select.set_selected(next_selected.map(SharedString::from), cx);
        });
    }

    fn toggle_call(&mut self, id: i64, cx: &mut Context<Self>) {
        if self.expanded_call_id == Some(id) {
            self.expanded_call_id = None;
            self.selected = None;
            self.preview = None;
            self.record_task = None;
            cx.notify();
            return;
        }
        self.expanded_call_id = Some(id);
        self.selected = None;
        self.preview = None;
        cx.notify();

        let work = cx.background_executor().spawn(async move {
            let path = Store::default_path()?;
            let store = Store::open(&path)?;
            store.mcp_call_record(id)
        });
        self.record_task = Some(cx.spawn(async move |weak, cx| {
            let result = work.await;
            let _ = weak.update(cx, |this, cx| {
                this.record_task = None;
                if this.expanded_call_id != Some(id) {
                    return;
                }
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
            return Vec::new();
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
                failed_count: 0,
                rows: Vec::new(),
            });
            if row.started_at_ms > entry.latest_ms {
                entry.latest_ms = row.started_at_ms;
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

    fn visible_rows(&self) -> Vec<mcp_history::Summary> {
        if self.config.group_by == WebSidebarGroupBy::None {
            return self.rows.clone();
        }
        let Some(selected_key) = self.selected_group.as_deref() else {
            return self.rows.clone();
        };
        if selected_key == ALL_GROUPS_KEY {
            return self.rows.clone();
        }
        self.build_groups()
            .into_iter()
            .find(|g| g.key == selected_key)
            .map(|g| g.rows)
            .unwrap_or_else(|| self.rows.clone())
    }

    fn render_header(&self, cx: &mut Context<Self>) -> gpui::Div {
        let tokens = self.theme.tokens();
        let filters = [(0, "全部"), (1, "成功"), (2, "失败")];
        let show_group_select = self.config.group_by != WebSidebarGroupBy::None;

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
                            .child(Icon::Clock.render(14.).text_color(rgb(tokens.accent)))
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
            .when(show_group_select, |col| {
                col.child(div().w_full().min_w_0().child(self.group_select.clone()))
            })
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

    fn render_inline_detail(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let tokens = self.theme.tokens();
        let Some(record) = self.selected.as_ref() else {
            return div()
                .px_3()
                .py_3()
                .border_t_1()
                .border_color(rgb(tokens.border_subtle))
                .text_size(px(11.5))
                .text_color(rgb(tokens.text_muted))
                .child("正在加载详情…")
                .into_any_element();
        };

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

        div()
            .flex_shrink_0()
            .rounded_b(px(7.))
            .border_t_1()
            .border_color(rgb(tokens.border_subtle))
            .flex()
            .flex_col()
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
                        IconButton::new(Icon::Copy, "复制当前内容")
                            .plain()
                            .theme(self.theme)
                            .render()
                            .on_click(cx.listener(move |_, _, _, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(
                                    copy_payload.clone(),
                                ));
                            })),
                    ),
            )
            .child(
                div()
                    .h(px(260.))
                    .min_h_0()
                    .p_2()
                    .overflow_hidden()
                    .child(body),
            )
            .into_any_element()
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

        let rows = self.visible_rows();
        if rows.is_empty() {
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

        let mut list = div()
            .id("web-tool-history-list")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap_1p5()
            .p_2();

        for row in rows {
            let row_id = row.id;
            let is_expanded = self.expanded_call_id == Some(row_id);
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

            let header = div()
                .id(("web-sidebar-call", row_id as usize))
                .px_2p5()
                .py_2()
                .cursor_pointer()
                .when(is_expanded, |el| {
                    el.rounded_t(px(7.)).bg(rgb(tokens.accent_tint))
                })
                .when(!is_expanded, |el| el.rounded(px(7.)))
                .hover(|s| {
                    s.bg(rgb(if is_expanded {
                        tokens.accent_tint
                    } else {
                        tokens.surface_hover
                    }))
                })
                .flex()
                .flex_col()
                .gap_0p5()
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.toggle_call(row_id, cx);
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
                                    (if is_expanded {
                                        Icon::ChevronDown
                                    } else {
                                        Icon::ChevronRight
                                    })
                                    .render(11.)
                                    .text_color(rgb(tokens.text_muted)),
                                )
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
                            .pl(px(22.))
                            .truncate()
                            .font_family("Menlo")
                            .text_size(px(10.5))
                            .text_color(rgb(tokens.text_muted))
                            .child(SharedString::from(preview_line)),
                    )
                });

            let mut card = RoundedCard::new()
                .theme(self.theme)
                .radius(8.)
                .bg(tokens.surface)
                .outer_bg(tokens.canvas)
                .border_color(if is_expanded {
                    tokens.accent
                } else {
                    tokens.border_subtle
                })
                .child(header);

            if is_expanded {
                card = card.child(self.render_inline_detail(cx));
            }

            list = list.child(card);
        }

        list.into_any_element()
    }
}

impl Render for ToolHistorySidebar {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = self.theme.tokens();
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
