mod dialog;
#[cfg(test)]
mod tests;
mod views;

use super::*;
use crate::tool_sources::{self, DataSource, SourceConfig, SourceDriver};
use std::time::Duration;

pub(super) struct State {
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
    pub(super) sync_task: Option<Task<()>>,
    pub(super) poll_task: Option<Task<()>>,
    pub(super) show_sources_dialog: bool,
    pub(super) editing_source_id: Option<String>,
    pub(super) source_name: Entity<TextEntry>,
    pub(super) source_driver: Entity<Select>,
    pub(super) source_path: Entity<TextEntry>,
    pub(super) source_interval: Entity<TextEntry>,
    pub(super) source_message: Option<(bool, String)>,
    pub(super) server: Option<mcp::Server>,
    pub(super) task: Option<Task<()>>,
    pub(super) server_error: Option<String>,
}

impl State {
    pub(super) fn new(cx: &mut Context<Workbench>) -> Self {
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
        Self {
            search: Workbench::entry("", "搜索工具、客户端、工作区或错误…", cx),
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
            source_name: Workbench::entry("", "例如：DevSpace", cx),
            source_driver,
            source_path: Workbench::entry(
                "",
                "例如：~/.local/share/devspace/database.sqlite",
                cx,
            ),
            source_interval: Workbench::entry("5", "5", cx),
            source_message: None,
            server: None,
            task: None,
            server_error: None,
        }
    }
}

impl Workbench {
    pub(super) fn init_tool_source_subscriptions(&mut self, cx: &mut Context<Self>) {
        self.subscriptions.push(cx.subscribe(
            &self.mcp_history.source_filter,
            |this, select, event: &SelectEvent, cx| {
                let SelectEvent::Changed(value) = event;
                select.update(cx, |s, cx| s.set_selected(Some(value.clone()), cx));
                this.mcp_history.selected_source =
                    (!value.is_empty()).then(|| value.to_string());
                this.mcp_history.before = None;
                this.mcp_history.pages.clear();
                this.reload_mcp_history(cx);
            },
        ));
        self.subscriptions.push(cx.subscribe(
            &self.mcp_history.source_driver,
            |this, select, event: &SelectEvent, cx| {
                let SelectEvent::Changed(value) = event;
                select.update(cx, |s, cx| s.set_selected(Some(value.clone()), cx));
                this.mcp_history.source_message = None;
                cx.notify();
            },
        ));
        self.reload_tool_sources(cx);
    }

    pub(super) fn reload_tool_sources(&mut self, cx: &mut Context<Self>) {
        match self.workspace.storage.tool_call_sources() {
            Ok(sources) => {
                self.mcp_history.sources = sources;
                let mut options = vec![
                    SelectOption::new("", "全部数据源"),
                    SelectOption::new(mcp_history::BUILTIN_GLINT_MCP_SOURCE_ID, "Glint MCP"),
                ];
                for source in &self.mcp_history.sources {
                    options.push(SelectOption::new(source.id.clone(), source.name.clone()));
                }
                if self.mcp_history.selected_source.as_ref().is_some_and(|id| {
                    id != mcp_history::BUILTIN_GLINT_MCP_SOURCE_ID
                        && !self.mcp_history.sources.iter().any(|s| &s.id == id)
                }) {
                    self.mcp_history.selected_source = None;
                }
                let selected = self
                    .mcp_history
                    .selected_source
                    .clone()
                    .unwrap_or_default();
                self.mcp_history.source_filter.update(cx, |select, cx| {
                    select.set_options(options, cx);
                    select.set_selected(Some(selected.into()), cx);
                });
            }
            Err(error) => self.mcp_history.error = Some(error),
        }
    }

    fn source_display_name(&self, source_id: &str) -> String {
        if source_id.is_empty() || source_id == mcp_history::BUILTIN_GLINT_MCP_SOURCE_ID {
            return "Glint MCP".into();
        }
        self.mcp_history
            .sources
            .iter()
            .find(|s| s.id == source_id)
            .map(|s| s.name.clone())
            .unwrap_or_else(|| source_id.to_owned())
    }

    pub(super) fn open_mcp_history(&mut self, cx: &mut Context<Self>) {
        self.page = crate::Page::Mcp;
        self.show_collection_menu = false;
        self.tree_menu = None;
        self.directory_settings = None;
        self.reload_tool_sources(cx);
        self.reload_mcp_history(cx);
        self.sync_enabled_tool_sources(cx);
        self.ensure_tool_sources_poller(cx);
    }

    fn ensure_tool_sources_poller(&mut self, cx: &mut Context<Self>) {
        if self.mcp_history.poll_task.is_some() {
            return;
        }
        self.mcp_history.poll_task = Some(cx.spawn(async move |weak, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(3)).await;
                let keep_going = weak.update(cx, |this, cx| {
                    if this.page != crate::Page::Mcp || this.mcp_history.syncing {
                        return;
                    }
                    let now = chrono::Utc::now().timestamp_millis();
                    let due: Vec<DataSource> = this
                        .mcp_history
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
            .mcp_history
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
        if let Some(source) = self
            .mcp_history
            .sources
            .iter()
            .find(|s| s.id == source_id)
            .cloned()
        {
            self.run_tool_source_sync(vec![source], true, cx);
        }
    }

    fn run_tool_source_sync(
        &mut self,
        sources: Vec<DataSource>,
        notify_when_idle: bool,
        cx: &mut Context<Self>,
    ) {
        if sources.is_empty() || self.mcp_history.syncing {
            return;
        }
        self.mcp_history.syncing = true;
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
        self.mcp_history.sync_task = Some(cx.spawn(async move |weak, cx| {
            let results = work.await;
            let _ = weak.update(cx, |this, cx| {
                this.mcp_history.syncing = false;
                this.mcp_history.sync_task = None;
                let mut total_inserted = 0usize;
                let mut first_error = None;
                for (id, name, outcome) in results {
                    match outcome {
                        Ok(batch) => match this.workspace.storage.apply_sync_batch(&batch) {
                            Ok(sync) => total_inserted += sync.inserted,
                            Err(err) => {
                                let _ = this
                                    .workspace
                                    .storage
                                    .record_source_sync_error(&id, &err);
                                if first_error.is_none() {
                                    first_error = Some(format!("{name}：{err}"));
                                }
                            }
                        },
                        Err(err) => {
                            let _ = this.workspace.storage.record_source_sync_error(&id, &err);
                            if first_error.is_none() {
                                first_error = Some(format!("{name}：{err}"));
                            }
                        }
                    }
                }
                this.reload_tool_sources(cx);
                if total_inserted > 0 || notify_when_idle {
                    this.reload_mcp_history(cx);
                }
                if let Some(error) = first_error {
                    this.mcp_history.error = Some(error);
                } else if notify_when_idle {
                    this.mcp_history.error = None;
                }
                cx.notify();
            });
        }));
    }

    pub(super) fn reload_mcp_history(&mut self, cx: &mut Context<Self>) {
        let success = match self.mcp_history.filter {
            1 => Some(true),
            2 => Some(false),
            _ => None,
        };
        match self.workspace.storage.mcp_call_page_for_source(
            self.mcp_history.selected_source.as_deref(),
            self.mcp_history.search.read(cx).value(),
            success,
            self.mcp_history.before,
            100,
        ) {
            Ok(page) => {
                self.mcp_history.rows = page.rows;
                self.mcp_history.total = page.total;
                self.mcp_history.has_more = page.has_more;
                if !self.mcp_history.selected.as_ref().is_some_and(|selected| {
                    self.mcp_history
                        .rows
                        .iter()
                        .any(|row| row.id == selected.summary.id)
                }) {
                    if let Some(row) = self.mcp_history.rows.first() {
                        self.select_mcp_history(row.id, cx);
                    } else {
                        self.mcp_history.selected = None;
                        self.sync_mcp_history_detail(cx);
                    }
                }
            }
            Err(error) => self.mcp_history.error = Some(error),
        }
        cx.notify();
    }

    fn select_mcp_history(&mut self, id: i64, cx: &mut Context<Self>) {
        match self.workspace.storage.mcp_call_record(id) {
            Ok(record) => {
                if self.mcp_history.tab == 2 && record.error.is_none() {
                    self.mcp_history.tab = 1;
                } else if self.mcp_history.tab == 3 && record.meta.is_none() {
                    self.mcp_history.tab = 0;
                }
                self.mcp_history.selected = Some(record);
                self.sync_mcp_history_detail(cx);
            }
            Err(error) => self.mcp_history.error = Some(error),
        }
        cx.notify();
    }

    fn sync_mcp_history_detail(&mut self, cx: &mut Context<Self>) {
        let content = self
            .mcp_history
            .selected
            .as_ref()
            .map(|record| {
                let value = match self.mcp_history.tab {
                    0 => &record.arguments,
                    1 => &record.result,
                    2 => record.error.as_ref().unwrap_or(&record.result),
                    3 => record.meta.as_ref().unwrap_or(&record.arguments),
                    _ => &record.arguments,
                };
                serde_json::to_string_pretty(value).unwrap_or_default()
            })
            .unwrap_or_default();
        self.mcp_history
            .detail
            .update(cx, |editor, cx| editor.set_content(content, cx));
        self.mcp_history.preview = if self.mcp_history.tab == 1 {
            self.mcp_history
                .selected
                .as_ref()
                .and_then(|record| mcp_result_view::PreviewState::from_record(record, self.theme, cx))
        } else {
            None
        };
    }

    pub(super) fn open_tool_sources_dialog(&mut self, cx: &mut Context<Self>) {
        self.reload_tool_sources(cx);
        self.reset_tool_source_form(cx);
        self.mcp_history.show_sources_dialog = true;
        cx.notify();
    }

    fn reset_tool_source_form(&mut self, cx: &mut Context<Self>) {
        self.mcp_history.editing_source_id = None;
        self.mcp_history
            .source_name
            .update(cx, |e, cx| e.set_value("", cx));
        self.mcp_history.source_driver.update(cx, |s, cx| {
            s.set_selected(Some(SourceDriver::DevSpaceSqlite.as_str().into()), cx)
        });
        self.mcp_history
            .source_path
            .update(cx, |e, cx| e.set_value("", cx));
        self.mcp_history
            .source_interval
            .update(cx, |e, cx| e.set_value("5", cx));
        self.mcp_history.source_message = None;
    }

    fn edit_tool_source(&mut self, source: &DataSource, cx: &mut Context<Self>) {
        self.mcp_history.editing_source_id = Some(source.id.clone());
        self.mcp_history
            .source_name
            .update(cx, |e, cx| e.set_value(source.name.clone(), cx));
        self.mcp_history.source_driver.update(cx, |s, cx| {
            s.set_selected(Some(source.driver.as_str().into()), cx)
        });
        self.mcp_history
            .source_path
            .update(cx, |e, cx| e.set_value(source.config.path.clone(), cx));
        self.mcp_history.source_interval.update(cx, |e, cx| {
            e.set_value(source.config.poll_interval_secs.to_string(), cx)
        });
        self.mcp_history.source_message = None;
        cx.notify();
    }

    fn current_source_form(&self, cx: &App) -> (String, SourceDriver, SourceConfig) {
        let name = self.mcp_history.source_name.read(cx).value().to_owned();
        let driver = self
            .mcp_history
            .source_driver
            .read(cx)
            .value()
            .map(|v| SourceDriver::parse(v.as_ref()))
            .unwrap_or(SourceDriver::DevSpaceSqlite);
        let path = self.mcp_history.source_path.read(cx).value().to_owned();
        let poll_interval_secs = self
            .mcp_history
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

    fn test_tool_source_form(&mut self, cx: &mut Context<Self>) {
        let (_, driver, config) = self.current_source_form(cx);
        self.mcp_history.source_message = match tool_sources::test_source_config(driver, &config) {
            Ok(msg) => Some((true, msg)),
            Err(err) => Some((false, err)),
        };
        cx.notify();
    }

    fn save_tool_source_form(&mut self, cx: &mut Context<Self>) {
        let (name, driver, config) = self.current_source_form(cx);
        let editing_id = self.mcp_history.editing_source_id.clone();
        match self.workspace.storage.upsert_tool_call_source(
            editing_id.as_deref(),
            &name,
            driver,
            &config,
            true,
        ) {
            Ok(saved) => {
                self.reload_tool_sources(cx);
                self.reset_tool_source_form(cx);
                self.mcp_history.source_message =
                    Some((true, format!("已保存数据源「{}」，正在同步…", saved.name)));
                self.sync_single_tool_source(&saved.id, cx);
            }
            Err(err) => {
                self.mcp_history.source_message = Some((false, err));
            }
        }
        cx.notify();
    }

    fn delete_tool_source(&mut self, source_id: &str, cx: &mut Context<Self>) {
        match self
            .workspace
            .storage
            .delete_tool_call_source(source_id, true)
        {
            Ok(()) => {
                if self.mcp_history.editing_source_id.as_deref() == Some(source_id) {
                    self.reset_tool_source_form(cx);
                }
                self.reload_tool_sources(cx);
                self.reload_mcp_history(cx);
                self.mcp_history.source_message = Some((true, "已删除数据源及其历史记录".into()));
            }
            Err(err) => {
                self.mcp_history.source_message = Some((false, err));
            }
        }
        cx.notify();
    }

    fn toggle_tool_source(&mut self, source_id: &str, enabled: bool, cx: &mut Context<Self>) {
        match self
            .workspace
            .storage
            .set_tool_call_source_enabled(source_id, enabled)
        {
            Ok(()) => {
                self.reload_tool_sources(cx);
                if enabled {
                    self.sync_single_tool_source(source_id, cx);
                }
            }
            Err(err) => {
                self.mcp_history.source_message = Some((false, err));
            }
        }
        cx.notify();
    }

}

impl Workbench {
    pub(super) fn execute_mcp_call(&mut self, call: mcp::Call, cx: &mut Context<Self>) {
        let result = self.execute_workspace_tool(
            crate::workspace_service::Invocation {
                metadata: call.metadata,
                name: call.name,
                arguments: call.arguments,
                deadline: call.deadline,
                rejection: call.rejection,
            },
            cx,
        );
        let _ = call.reply.send(result);
    }
}
