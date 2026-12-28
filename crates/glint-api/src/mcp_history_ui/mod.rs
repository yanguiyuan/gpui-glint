mod dialog;
#[cfg(test)]
mod tests;
mod views;

use crate::tool_sources::{self, DataSource, SourceConfig, SourceDriver};
use crate::{mcp_history, mcp_result_view, storage};
use gpui::{App, Context, Entity, EventEmitter, IntoElement, Render, Subscription, Task, Window, prelude::*};
use gpui_glint::{
    components::{CodeCard, Select, SelectEvent, SelectOption, TextEntry},
    theme::ThemePreset,
};
use std::{rc::Rc, time::Duration};

pub(crate) type StoreAccess = Rc<dyn Fn(&mut App, &mut dyn FnMut(&mut storage::Store))>;
pub(crate) type ActiveCheck = Rc<dyn Fn(&App) -> bool>;

#[derive(Clone, Default)]
pub(crate) struct HostStatus {
    pub(crate) connected: bool,
    pub(crate) server_error: Option<String>,
}

pub(crate) enum McpHistoryEvent {
    Notice(String),
    DialogClosed,
}

pub(crate) struct McpHistoryView {
    pub(super) theme: ThemePreset,
    store: StoreAccess,
    is_active: ActiveCheck,
    pub(super) host_status: HostStatus,
    pub(super) search: Entity<TextEntry>,
    pub(super) filter: usize,
    pub(super) sources: Vec<DataSource>,
    pub(super) source_filter: Entity<Select>,
    pub(super) selected_source: Option<String>,
    pub(super) rows: Vec<mcp_history::Summary>,
    pub(super) total: usize,
    pub(super) has_more: bool,
    pub(super) before: Option<i64>,
    pub(super) pages: Vec<Option<i64>>,
    pub(super) selected: Option<mcp_history::Record>,
    pub(super) detail: Entity<CodeCard>,
    pub(super) preview: Option<mcp_result_view::PreviewState>,
    pub(super) preview_mode: bool,
    pub(super) tab: usize,
    pub(super) error: Option<String>,
    pub(super) syncing: bool,
    sync_task: Option<Task<()>>,
    poll_task: Option<Task<()>>,
    pub(super) show_sources_dialog: bool,
    pub(super) editing_source_id: Option<String>,
    pub(super) source_name: Entity<TextEntry>,
    pub(super) source_driver: Entity<Select>,
    pub(super) source_path: Entity<TextEntry>,
    pub(super) source_interval: Entity<TextEntry>,
    pub(super) source_message: Option<(bool, String)>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<McpHistoryEvent> for McpHistoryView {}

impl Render for McpHistoryView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.render_workspace(cx)
            .children(self.render_sources_dialog(cx))
    }
}

pub(crate) struct McpHistorySidebar {
    view: Entity<McpHistoryView>,
    _subscription: Subscription,
}

impl McpHistorySidebar {
    pub(crate) fn new(view: Entity<McpHistoryView>, cx: &mut Context<Self>) -> Self {
        let subscription = cx.observe(&view, |_, _, cx| cx.notify());
        Self {
            view,
            _subscription: subscription,
        }
    }
}

impl Render for McpHistorySidebar {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.view.update(cx, |view, cx| view.render_sidebar(cx))
    }
}

fn entry(value: &str, placeholder: &str, cx: &mut Context<McpHistoryView>) -> Entity<TextEntry> {
    cx.new(|cx| TextEntry::new(cx, placeholder.to_owned(), value.to_owned()).font_size(12.))
}

impl McpHistoryView {
    pub(crate) fn new(
        theme: ThemePreset,
        store: StoreAccess,
        is_active: ActiveCheck,
        cx: &mut Context<Self>,
    ) -> Self {
        let source_filter = cx.new(|cx| {
            Select::new(
                [
                    SelectOption::new("", "全部数据源"),
                    SelectOption::new(mcp_history::BUILTIN_GLINT_MCP_SOURCE_ID, "Glint MCP"),
                ],
                cx,
            )
            .selected("")
            .width(196.)
        });
        let source_driver = cx.new(|cx| {
            Select::new(
                [
                    SelectOption::new(
                        SourceDriver::DevSpaceSqlite.as_str(),
                        SourceDriver::DevSpaceSqlite.label(),
                    ),
                    SelectOption::new(
                        SourceDriver::JsonlFile.as_str(),
                        SourceDriver::JsonlFile.label(),
                    ),
                ],
                cx,
            )
            .selected(SourceDriver::DevSpaceSqlite.as_str())
            .width(210.)
        });
        let search = entry("", "搜索工具、客户端、工作区或错误…", cx);
        let mut last_query = String::new();
        let search_sub = cx.observe(&search, move |this, entry, cx| {
            let query = entry.read(cx).value().to_owned();
            if query != last_query {
                last_query = query;
                this.before = None;
                this.pages.clear();
                this.reload_history(cx);
            }
        });
        let filter_sub = cx.subscribe(
            &source_filter,
            |this, select, event: &SelectEvent, cx| {
                let SelectEvent::Changed(value) = event;
                select.update(cx, |s, cx| s.set_selected(Some(value.clone()), cx));
                this.selected_source = (!value.is_empty()).then(|| value.to_string());
                this.before = None;
                this.pages.clear();
                this.reload_history(cx);
            },
        );
        let driver_sub = cx.subscribe(
            &source_driver,
            |this, select, event: &SelectEvent, cx| {
                let SelectEvent::Changed(value) = event;
                select.update(cx, |s, cx| s.set_selected(Some(value.clone()), cx));
                this.source_message = None;
                cx.notify();
            },
        );
        Self {
            theme,
            store,
            is_active,
            host_status: HostStatus::default(),
            search,
            filter: 0,
            sources: vec![],
            source_filter,
            selected_source: None,
            rows: vec![],
            total: 0,
            has_more: false,
            before: None,
            pages: vec![],
            selected: None,
            detail: cx.new(|cx| {
                CodeCard::new(cx, "json", "")
                    .read_only(true)
                    .show_header(false)
                    .viewport()
            }),
            preview: None,
            preview_mode: true,
            tab: 0,
            error: None,
            syncing: false,
            sync_task: None,
            poll_task: None,
            show_sources_dialog: false,
            editing_source_id: None,
            source_name: entry("", "例如：DevSpace", cx),
            source_driver,
            source_path: entry("", "例如：~/.local/share/devspace/database.sqlite", cx),
            source_interval: entry("5", "5", cx),
            source_message: None,
            _subscriptions: vec![search_sub, filter_sub, driver_sub],
        }
    }

    fn query_store<R>(&self, cx: &mut App, f: impl FnOnce(&mut storage::Store) -> R) -> Option<R> {
        let mut f = Some(f);
        let mut out = None;
        let store = self.store.clone();
        (store)(cx, &mut |s| {
            if let Some(func) = f.take() {
                out = Some(func(s));
            }
        });
        out
    }

    pub(crate) fn total(&self) -> usize {
        self.total
    }

    pub(crate) fn show_sources_dialog(&self) -> bool {
        self.show_sources_dialog
    }

    pub(crate) fn close_sources_dialog(&mut self, cx: &mut Context<Self>) {
        self.show_sources_dialog = false;
        cx.notify();
    }

    pub(crate) fn set_error(&mut self, error: Option<String>, cx: &mut Context<Self>) {
        self.error = error;
        cx.notify();
    }

    pub(crate) fn set_host_status(&mut self, status: HostStatus, cx: &mut Context<Self>) {
        self.host_status = status;
        cx.notify();
    }

    pub(crate) fn set_theme(&mut self, theme: ThemePreset, cx: &mut Context<Self>) {
        self.theme = theme;
        self.search.update(cx, |entry, cx| entry.set_theme(theme, cx));
        self.detail
            .update(cx, |editor, cx| editor.set_theme(theme, cx));
        if let Some(preview) = self.preview.as_mut() {
            preview.set_theme(theme, cx);
        }
        self.source_filter
            .update(cx, |select, cx| select.set_theme(theme, cx));
        self.source_driver
            .update(cx, |select, cx| select.set_theme(theme, cx));
        for field in [&self.source_name, &self.source_path, &self.source_interval] {
            field.update(cx, |e, cx| e.set_theme(theme, cx));
        }
        cx.notify();
    }

    pub(crate) fn open_with(&mut self, store: &storage::Store, cx: &mut Context<Self>) {
        self.reload_sources_with(store, cx);
        self.reload_history_with(store, cx);
        self.sync_enabled_tool_sources(cx);
        self.ensure_tool_sources_poller(cx);
    }

    pub(crate) fn reload_sources_with(&mut self, store: &storage::Store, cx: &mut Context<Self>) {
        self.apply_sources_result(store.tool_call_sources(), cx);
    }

    pub(super) fn reload_tool_sources(&mut self, cx: &mut Context<Self>) {
        let Some(result) = self.query_store(cx, |store| store.tool_call_sources()) else {
            return;
        };
        self.apply_sources_result(result, cx);
    }

    fn apply_sources_result(
        &mut self,
        result: Result<Vec<DataSource>, String>,
        cx: &mut Context<Self>,
    ) {
        match result {
            Ok(sources) => {
                self.sources = sources;
                let mut options = vec![
                    SelectOption::new("", "全部数据源"),
                    SelectOption::new(mcp_history::BUILTIN_GLINT_MCP_SOURCE_ID, "Glint MCP"),
                ];
                for source in &self.sources {
                    options.push(SelectOption::new(source.id.clone(), source.name.clone()));
                }
                if self.selected_source.as_ref().is_some_and(|id| {
                    id != mcp_history::BUILTIN_GLINT_MCP_SOURCE_ID
                        && !self.sources.iter().any(|s| &s.id == id)
                }) {
                    self.selected_source = None;
                }
                let selected = self.selected_source.clone().unwrap_or_default();
                self.source_filter.update(cx, |select, cx| {
                    select.set_options(options, cx);
                    select.set_selected(Some(selected.into()), cx);
                });
            }
            Err(error) => self.error = Some(error),
        }
        cx.notify();
    }

    pub(super) fn source_display_name(&self, source_id: &str) -> String {
        if source_id.is_empty() || source_id == mcp_history::BUILTIN_GLINT_MCP_SOURCE_ID {
            return "Glint MCP".into();
        }
        self.sources
            .iter()
            .find(|s| s.id == source_id)
            .map(|s| s.name.clone())
            .unwrap_or_else(|| source_id.to_owned())
    }

    fn ensure_tool_sources_poller(&mut self, cx: &mut Context<Self>) {
        if self.poll_task.is_some() {
            return;
        }
        self.poll_task = Some(cx.spawn(async move |weak, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(3)).await;
                let keep_going = weak.update(cx, |this, cx| {
                    if !(this.is_active)(cx) || this.syncing {
                        return;
                    }
                    let now = chrono::Utc::now().timestamp_millis();
                    let due: Vec<DataSource> = this
                        .sources
                        .iter()
                        .filter(|s| {
                            s.enabled
                                && s.mode == tool_sources::SourceMode::Pull
                                && s.last_sync_at_ms.is_none_or(|last| {
                                    now.saturating_sub(last)
                                        >= (s.config.poll_interval_secs.max(2) as i64) * 1000
                                })
                        })
                        .cloned()
                        .collect();
                    if !due.is_empty() {
                        this.run_tool_source_sync(due, false, cx);
                    }
                });
                if keep_going.is_err() {
                    break;
                }
            }
        }));
    }

    pub(super) fn sync_enabled_tool_sources(&mut self, cx: &mut Context<Self>) {
        let targets: Vec<DataSource> = self
            .sources
            .iter()
            .filter(|s| s.enabled && s.mode == tool_sources::SourceMode::Pull)
            .cloned()
            .collect();
        if !targets.is_empty() {
            self.run_tool_source_sync(targets, true, cx);
        }
    }

    pub(super) fn sync_single_tool_source(&mut self, source_id: &str, cx: &mut Context<Self>) {
        if let Some(source) = self.sources.iter().find(|s| s.id == source_id).cloned() {
            self.run_tool_source_sync(vec![source], true, cx);
        }
    }

    fn run_tool_source_sync(
        &mut self,
        sources: Vec<DataSource>,
        notify_when_idle: bool,
        cx: &mut Context<Self>,
    ) {
        if sources.is_empty() || self.syncing {
            return;
        }
        self.syncing = true;
        cx.notify();
        let work = cx.background_executor().spawn(async move {
            sources
                .into_iter()
                .map(|source| {
                    let id = source.id.clone();
                    let name = source.name.clone();
                    let res = tool_sources::fetch_source_batch(&source);
                    (id, name, res)
                })
                .collect::<Vec<_>>()
        });
        self.sync_task = Some(cx.spawn(async move |weak, cx| {
            let results = work.await;
            let _ = weak.update(cx, |this, cx| {
                this.syncing = false;
                this.sync_task = None;
                let outcome = this.query_store(cx, |store| {
                    let mut total_inserted = 0usize;
                    let mut first_error = None;
                    for (id, name, outcome) in results {
                        match outcome {
                            Ok(batch) => match store.apply_sync_batch(&batch) {
                                Ok(sync) => total_inserted += sync.inserted,
                                Err(err) => {
                                    let _ = store.record_source_sync_error(&id, &err);
                                    if first_error.is_none() {
                                        first_error = Some(format!("{name}：{err}"));
                                    }
                                }
                            },
                            Err(err) => {
                                let _ = store.record_source_sync_error(&id, &err);
                                if first_error.is_none() {
                                    first_error = Some(format!("{name}：{err}"));
                                }
                            }
                        }
                    }
                    (total_inserted, first_error)
                });
                let (total_inserted, first_error) = outcome.unwrap_or((0, None));
                this.reload_tool_sources(cx);
                if total_inserted > 0 || notify_when_idle {
                    this.reload_history(cx);
                }
                if let Some(error) = first_error {
                    this.error = Some(error);
                } else if notify_when_idle {
                    this.error = None;
                }
                cx.notify();
            });
        }));
    }

    pub(crate) fn reload_history_with(&mut self, store: &storage::Store, cx: &mut Context<Self>) {
        let success = match self.filter {
            1 => Some(true),
            2 => Some(false),
            _ => None,
        };
        let query = self.search.read(cx).value().to_owned();
        let page = store.mcp_call_page_for_source(
            self.selected_source.as_deref(),
            &query,
            success,
            self.before,
            100,
        );
        self.apply_history_page(page, Some(store), cx);
    }

    pub(super) fn reload_history(&mut self, cx: &mut Context<Self>) {
        let success = match self.filter {
            1 => Some(true),
            2 => Some(false),
            _ => None,
        };
        let query = self.search.read(cx).value().to_owned();
        let selected_source = self.selected_source.clone();
        let before = self.before;
        let Some(page) = self.query_store(cx, |store| {
            store.mcp_call_page_for_source(selected_source.as_deref(), &query, success, before, 100)
        }) else {
            return;
        };
        self.apply_history_page(page, None, cx);
    }

    fn apply_history_page(
        &mut self,
        result: Result<mcp_history::Page, String>,
        direct_store: Option<&storage::Store>,
        cx: &mut Context<Self>,
    ) {
        match result {
            Ok(page) => {
                self.rows = page.rows;
                self.total = page.total;
                self.has_more = page.has_more;
                if !self
                    .selected
                    .as_ref()
                    .is_some_and(|selected| self.rows.iter().any(|row| row.id == selected.summary.id))
                {
                    if let Some(row) = self.rows.first() {
                        let id = row.id;
                        if let Some(store) = direct_store {
                            self.select_history_with(id, store, cx);
                        } else {
                            self.select_mcp_history(id, cx);
                        }
                    } else {
                        self.selected = None;
                        self.sync_mcp_history_detail(cx);
                    }
                }
            }
            Err(error) => self.error = Some(error),
        }
        cx.notify();
    }

    fn select_history_with(&mut self, id: i64, store: &storage::Store, cx: &mut Context<Self>) {
        match store.mcp_call_record(id) {
            Ok(record) => self.apply_selected_record(record, cx),
            Err(error) => self.error = Some(error),
        }
        cx.notify();
    }

    pub(super) fn select_mcp_history(&mut self, id: i64, cx: &mut Context<Self>) {
        let Some(result) = self.query_store(cx, |store| store.mcp_call_record(id)) else {
            return;
        };
        match result {
            Ok(record) => self.apply_selected_record(record, cx),
            Err(error) => self.error = Some(error),
        }
        cx.notify();
    }

    fn apply_selected_record(&mut self, record: mcp_history::Record, cx: &mut Context<Self>) {
        if self.tab == 2 && record.error.is_none() {
            self.tab = 1;
        } else if self.tab == 3 && record.meta.is_none() {
            self.tab = 0;
        }
        self.selected = Some(record);
        self.sync_mcp_history_detail(cx);
    }

    pub(super) fn sync_mcp_history_detail(&mut self, cx: &mut Context<Self>) {
        let content = self
            .selected
            .as_ref()
            .map(|record| {
                let value = match self.tab {
                    0 => &record.arguments,
                    1 => &record.result,
                    2 => record.error.as_ref().unwrap_or(&record.result),
                    3 => record.meta.as_ref().unwrap_or(&record.arguments),
                    _ => &record.arguments,
                };
                serde_json::to_string_pretty(value).unwrap_or_default()
            })
            .unwrap_or_default();
        self.detail
            .update(cx, |editor, cx| editor.set_content(content, cx));
        self.preview = if self.tab == 1 {
            self.selected
                .as_ref()
                .and_then(|record| mcp_result_view::PreviewState::from_record(record, self.theme, cx))
        } else {
            None
        };
    }

    pub(super) fn open_tool_sources_dialog(&mut self, cx: &mut Context<Self>) {
        self.reload_tool_sources(cx);
        self.reset_tool_source_form(cx);
        self.show_sources_dialog = true;
        cx.notify();
    }

    pub(super) fn reset_tool_source_form(&mut self, cx: &mut Context<Self>) {
        self.editing_source_id = None;
        self.source_name.update(cx, |e, cx| e.set_value("", cx));
        self.source_driver.update(cx, |s, cx| {
            s.set_selected(Some(SourceDriver::DevSpaceSqlite.as_str().into()), cx)
        });
        self.source_path.update(cx, |e, cx| e.set_value("", cx));
        self.source_interval.update(cx, |e, cx| e.set_value("5", cx));
        self.source_message = None;
    }

    pub(super) fn edit_tool_source(&mut self, source: &DataSource, cx: &mut Context<Self>) {
        self.editing_source_id = Some(source.id.clone());
        self.source_name
            .update(cx, |e, cx| e.set_value(source.name.clone(), cx));
        self.source_driver.update(cx, |s, cx| {
            s.set_selected(Some(source.driver.as_str().into()), cx)
        });
        self.source_path
            .update(cx, |e, cx| e.set_value(source.config.path.clone(), cx));
        self.source_interval.update(cx, |e, cx| {
            e.set_value(source.config.poll_interval_secs.to_string(), cx)
        });
        self.source_message = None;
        cx.notify();
    }

    fn current_source_form(&self, cx: &App) -> (String, SourceDriver, SourceConfig) {
        let name = self.source_name.read(cx).value().to_owned();
        let driver = self
            .source_driver
            .read(cx)
            .value()
            .map(|v| SourceDriver::parse(v.as_ref()))
            .unwrap_or(SourceDriver::DevSpaceSqlite);
        let path = self.source_path.read(cx).value().to_owned();
        let poll_interval_secs = self
            .source_interval
            .read(cx)
            .value()
            .trim()
            .parse::<u64>()
            .unwrap_or(5);
        (
            name,
            driver,
            SourceConfig {
                path,
                poll_interval_secs,
            },
        )
    }

    pub(super) fn test_tool_source_form(&mut self, cx: &mut Context<Self>) {
        let (_, driver, config) = self.current_source_form(cx);
        self.source_message = match tool_sources::test_source_config(driver, &config) {
            Ok(msg) => Some((true, msg)),
            Err(err) => Some((false, err)),
        };
        cx.notify();
    }

    pub(super) fn save_tool_source_form(&mut self, cx: &mut Context<Self>) {
        let (name, driver, config) = self.current_source_form(cx);
        let editing_id = self.editing_source_id.clone();
        let Some(result) = self.query_store(cx, |store| {
            store.upsert_tool_call_source(editing_id.as_deref(), &name, driver, &config, true)
        }) else {
            return;
        };
        match result {
            Ok(saved) => {
                self.reload_tool_sources(cx);
                self.reset_tool_source_form(cx);
                self.source_message =
                    Some((true, format!("已保存数据源「{}」，正在同步…", saved.name)));
                self.sync_single_tool_source(&saved.id, cx);
            }
            Err(err) => {
                self.source_message = Some((false, err));
            }
        }
        cx.notify();
    }

    pub(super) fn delete_tool_source(&mut self, source_id: &str, cx: &mut Context<Self>) {
        let Some(result) = self.query_store(cx, |store| {
            store.delete_tool_call_source(source_id, true)
        }) else {
            return;
        };
        match result {
            Ok(()) => {
                if self.editing_source_id.as_deref() == Some(source_id) {
                    self.reset_tool_source_form(cx);
                }
                self.reload_tool_sources(cx);
                self.reload_history(cx);
                self.source_message = Some((true, "已删除数据源及其历史记录".into()));
            }
            Err(err) => {
                self.source_message = Some((false, err));
            }
        }
        cx.notify();
    }

    pub(super) fn toggle_tool_source(
        &mut self,
        source_id: &str,
        enabled: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(result) = self.query_store(cx, |store| {
            store.set_tool_call_source_enabled(source_id, enabled)
        }) else {
            return;
        };
        match result {
            Ok(()) => {
                self.reload_tool_sources(cx);
                if enabled {
                    self.sync_single_tool_source(source_id, cx);
                }
            }
            Err(err) => {
                self.source_message = Some((false, err));
            }
        }
        cx.notify();
    }
}
