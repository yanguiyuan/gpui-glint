//! Native GPUI right-sidebar view for `web.sidebar` plugins with `panel = "tool_history"`.
//!
//! Top bar provides a project/session `Select` switcher, search bar, and status filters.
//! Below it, each tool call renders as an inline collapsible accordion item that expands
//! in-place to show the native `mcp_result_view::PreviewState` / arguments / metadata.

#[cfg(test)]
mod tests;
mod views;

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::Duration;

use gpui::{
    AppContext as _, ClipboardItem, Context, Entity, FontWeight, InteractiveElement as _,
    IntoElement, ParentElement as _, Render, SharedString, StatefulInteractiveElement as _,
    Styled as _, Subscription, Task, Window, div, prelude::FluentBuilder as _, px, rgb,
};
use gpui_glint::components::{
    CodeCard, Icon, IconButton, RoundedCard, Select, SelectEvent, SelectOption, TaskSlot, TextEntry,
};
use gpui_glint::theme::ThemePreset;

use crate::{mcp_history, mcp_result_view, storage::Store, tool_sources};
use glint_plugin_host::{ResolvedWebSidebar, WebSidebarGroupBy};

const ALL_GROUPS_KEY: &str = "__all__";

struct HistoryGroup {
    key: String,
    title: String,
    subtitle: String,
    badge: String,
    latest_ms: i64,
    failed_count: usize,
    indices: Vec<usize>,
}

impl HistoryGroup {
    fn option_label(&self) -> String {
        let count = self.indices.len();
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
    active: bool,
    group_select: Entity<Select>,
    groups: Vec<HistoryGroup>,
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
    db_path: Result<PathBuf, String>,
    detail_error: Option<String>,
    error: Option<String>,
    refresh_task: TaskSlot,
    record_task: TaskSlot,
    poll_task: Option<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

impl ToolHistorySidebar {
    fn theme(&self, cx: &gpui::App) -> ThemePreset {
        gpui_glint::theme::active_theme(cx)
    }

    pub fn new(config: ResolvedWebSidebar, cx: &mut Context<Self>) -> Self {
        let group_select = cx.new(|cx| {
            Select::new([SelectOption::new(ALL_GROUPS_KEY, "全部会话")], cx)
                .placeholder("选择项目 / 会话")
                .searchable(true)
                .selected(ALL_GROUPS_KEY)
        });
        let search = cx.new(|cx| TextEntry::new(cx, "搜索工具、会话、目录或错误…", ""));
        let detail_raw = cx.new(|cx| {
            CodeCard::new(cx, "json", "")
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
            this.close_detail();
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
            active: false,
            group_select,
            groups: Vec::new(),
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
            db_path: Store::default_path(),
            detail_error: None,
            error: None,
            refresh_task: TaskSlot::default(),
            record_task: TaskSlot::default(),
            poll_task: None,
            _subscriptions: vec![group_sub, search_sub],
        }
    }

    pub fn update_config(&mut self, config: ResolvedWebSidebar, cx: &mut Context<Self>) {
        if self.config == config {
            return;
        }
        self.refresh_task.cancel();
        self.close_detail();
        self.rows.clear();
        self.error = None;
        self.total = 0;
        self.selected_group = None;
        self.user_selected_group = false;
        self.config = config;
        self.sync_group_select(cx);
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
            self.refresh_task.cancel();
            if self.record_task.is_loading() {
                self.close_detail();
            }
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
        if self.refresh_task.is_loading() && sync_external {
            return;
        }
        let generation = self.refresh_task.begin();
        if !sync_external {
            self.close_detail();
        }
        let path = self.db_path.clone();
        cx.notify();
        let query = self.search.read(cx).value().to_string();
        let success = match self.status_filter {
            1 => Some(true),
            2 => Some(false),
            _ => None,
        };
        let config = self.config.clone();
        let work = cx.background_executor().spawn(async move {
            let mut store = Store::open(&path?)?;
            let sources = store.tool_call_sources()?;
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
            if source_id_filter.is_none()
                && (config.source_name.is_some() || config.source_driver.is_some())
            {
                return Err("找不到侧栏配置的工具调用数据源".to_owned());
            }
            let page = store.mcp_call_page_for_source(
                source_id_filter.as_deref(),
                &query,
                success,
                None,
                config.limit,
            )?;
            Ok::<mcp_history::Page, String>(page)
        });
        let task = cx.spawn(async move |weak, cx| {
            let result = work.await;
            let _ = weak.update(cx, |this, cx| {
                if !this.refresh_task.finish(generation) {
                    return;
                }
                match result {
                    Ok(page) => {
                        this.error = None;
                        this.rows = page.rows;
                        this.total = page.total;
                        this.sync_group_select(cx);
                        if let Some(id) = this.expanded_call_id
                            && !this.visible_rows().any(|row| row.id == id)
                        {
                            this.close_detail();
                        }
                    }
                    Err(err) => {
                        this.error = Some(err);
                    }
                }
                cx.notify();
            });
        });
        self.refresh_task.attach(generation, task);
    }

    fn sync_group_select(&mut self, cx: &mut Context<Self>) {
        self.groups = self.build_groups();
        if self.config.group_by == WebSidebarGroupBy::None {
            return;
        }
        let groups = &self.groups;
        let mut options = Vec::with_capacity(groups.len() + 1);
        for group in groups {
            options.push(SelectOption::new(group.key.clone(), group.option_label()));
        }
        options.push(SelectOption::new(
            ALL_GROUPS_KEY,
            format!("全部 ({})", self.rows.len()),
        ));

        let still_exists = self
            .selected_group
            .as_deref()
            .is_some_and(|key| key == ALL_GROUPS_KEY || groups.iter().any(|g| g.key == key));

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

    fn close_detail(&mut self) {
        self.record_task.cancel();
        self.expanded_call_id = None;
        self.selected = None;
        self.preview = None;
        self.detail_error = None;
    }

    fn toggle_call(&mut self, id: i64, cx: &mut Context<Self>) {
        let collapse = self.expanded_call_id == Some(id);
        self.close_detail();
        cx.notify();
        if collapse {
            return;
        }
        self.expanded_call_id = Some(id);
        let generation = self.record_task.begin();
        let path = self.db_path.clone();
        let work = cx
            .background_executor()
            .spawn(async move { Store::open(&path?)?.mcp_call_record(id) });
        let task = cx.spawn(async move |weak, cx| {
            let result = work.await;
            let _ = weak.update(cx, |this, cx| {
                if !this.record_task.finish(generation) {
                    return;
                }
                match result {
                    Ok(record) => {
                        this.preview = mcp_result_view::PreviewState::from_record(&record, cx);
                        this.selected = Some(record);
                        this.sync_detail_raw(cx);
                    }
                    Err(err) => {
                        this.detail_error = Some(err);
                    }
                }
                cx.notify();
            });
        });
        self.record_task.attach(generation, task);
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
        for (index, row) in self.rows.iter().enumerate() {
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
                indices: Vec::new(),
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
            entry.indices.push(index);
        }

        let mut groups: Vec<HistoryGroup> = map.into_values().collect();
        groups.sort_by(|a, b| b.latest_ms.cmp(&a.latest_ms));
        groups
    }

    // Pages and their indices are replaced together. Rendering a frame should
    // never regroup or clone the full page, including all argument previews.
    fn visible_rows(&self) -> impl ExactSizeIterator<Item = &mcp_history::Summary> {
        let group = self
            .selected_group
            .as_deref()
            .filter(|key| *key != ALL_GROUPS_KEY)
            .and_then(|key| self.groups.iter().find(|group| group.key == key));
        let count = group.map_or(self.rows.len(), |group| group.indices.len());
        (0..count).map(move |i| &self.rows[group.map_or(i, |g| g.indices[i])])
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
        && let Some(found) = sources.iter().find(|s| s.name.eq_ignore_ascii_case(name))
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
