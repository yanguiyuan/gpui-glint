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

    pub(super) fn mcp_history_sidebar(&self, cx: &mut Context<Self>) -> gpui::Div {
        let p = self.theme.palette();
        let show_source_badge =
            self.mcp_history.selected_source.is_none() && !self.mcp_history.sources.is_empty();
        let mut list = div()
            .id("mcp-history-list")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .px_2()
            .pb_3();
        let mut day = String::new();
        for row in &self.mcp_history.rows {
            let date = row.date();
            if day != date {
                day = date.clone();
                let count = self
                    .mcp_history
                    .rows
                    .iter()
                    .filter(|row| row.date() == date)
                    .count();
                list = list.child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .px_2()
                        .pt_4()
                        .pb_2()
                        .debug_selector(move || format!("mcp-history-day-{date}").into())
                        .text_size(px(10.))
                        .text_color(rgb(p.text_muted))
                        .font_weight(FontWeight::MEDIUM)
                        .child(day.clone())
                        .child(div().flex_1())
                        .child(format!("{count} 次")),
                );
            }
            let selected = self
                .mcp_history
                .selected
                .as_ref()
                .is_some_and(|record| record.summary.id == row.id);
            let id = row.id;
            let color = self
                .theme
                .color(if row.success { 0x24864c } else { 0xd9342b });
            let source_badge = show_source_badge.then(|| self.source_display_name(&row.source_id));
            list = list.child(
                div()
                    .id(("mcp-history-call", id as u64))
                    .debug_selector(move || format!("mcp-history-call-{id}").into())
                    .px_2()
                    .py_2()
                    .mb_1()
                    .rounded(px(7.))
                    .cursor_pointer()
                    .when(selected, |s| s.bg(rgb(p.accent_tint)))
                    .hover(|s| s.bg(rgb(p.panel)))
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(div().text_color(rgb(color)).text_size(px(10.)).child("●"))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .font_family("Menlo")
                                    .text_size(px(11.))
                                    .child(
                                        row.tool
                                            .strip_prefix("glint_")
                                            .unwrap_or(&row.tool)
                                            .to_owned(),
                                    ),
                            )
                            .when_some(source_badge, |title_row, badge| {
                                title_row.child(
                                    div()
                                        .flex_shrink_0()
                                        .px_1p5()
                                        .py(px(1.))
                                        .rounded(px(4.))
                                        .bg(rgb(p.surface_subtle))
                                        .text_size(px(9.))
                                        .text_color(rgb(p.text_muted))
                                        .child(badge),
                                )
                            }),
                    )
                    .when(!row.arg_preview.is_empty(), |item| {
                        item.child(
                            div()
                                .pl(px(15.))
                                .min_w_0()
                                .truncate()
                                .font_family("Menlo")
                                .text_size(px(10.))
                                .text_color(rgb(p.text_muted))
                                .child(row.arg_preview.clone()),
                        )
                    })
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .pl(px(15.))
                            .text_size(px(10.))
                            .text_color(rgb(p.text_muted))
                            .child(row.time())
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .child(row.client.clone()),
                            )
                            .child(format!("{} ms", row.duration_ms)),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| this.select_mcp_history(id, cx))),
            );
        }
        if self.mcp_history.rows.is_empty() {
            list = list.child(
                div()
                    .px_2()
                    .py_4()
                    .text_size(px(11.))
                    .text_color(rgb(p.text_muted))
                    .child(
                        if self.mcp_history.search.read(cx).value().is_empty()
                            && self.mcp_history.filter == 0
                        {
                            "暂无调用记录"
                        } else {
                            "没有匹配的调用"
                        },
                    ),
            );
        }
        let owner = cx.entity().downgrade();
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .px_3()
                    .pt_4()
                    .pb_3()
                    .flex_shrink_0()
                    .flex()
                    .flex_col()
                    .gap_2p5()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("调用历史")
                            .child(div().flex_1())
                            .child(
                                div()
                                    .text_size(px(10.))
                                    .text_color(rgb(p.text_muted))
                                    .child(format!("{} 次", self.mcp_history.total)),
                            )
                            .child(
                                IconButton::new(Icon::Database, "管理数据源")
                                    .plain()
                                    .theme(self.theme)
                                    .render()
                                    .size(px(24.))
                                    .debug_selector(|| "mcp-history-manage-sources".into())
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.open_tool_sources_dialog(cx);
                                    })),
                            ),
                    )
                    .child(
                        div()
                            .w_full()
                            .debug_selector(|| "mcp-history-source-filter".into())
                            .child(self.mcp_history.source_filter.clone()),
                    )
                    .child(self.mcp_history.search.clone())
                    .child(
                        SegmentedControl::new([
                            SegmentOption::new("全部"),
                            SegmentOption::new("成功"),
                            SegmentOption::new("失败"),
                        ])
                        .id("mcp-history-outcome")
                        .selected(self.mcp_history.filter)
                        .theme(self.theme)
                        .on_change(move |index, _, cx| {
                            let _ = owner.update(cx, |this, cx| {
                                this.mcp_history.filter = index;
                                this.mcp_history.before = None;
                                this.mcp_history.pages.clear();
                                this.reload_mcp_history(cx);
                            });
                        })
                        .render(),
                    ),
            )
            .child(list)
            .child(
                div()
                    .flex_shrink_0()
                    .border_t_1()
                    .border_color(rgb(p.border))
                    .p_3()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        Button::new("上一页")
                            .kind(ButtonKind::Plain)
                            .size(ButtonSize::Mini)
                            .theme(self.theme)
                            .when(self.mcp_history.pages.is_empty(), |b| b.disabled())
                            .render()
                            .debug_selector(|| "mcp-history-previous".into())
                            .on_click(cx.listener(|this, _, _, cx| {
                                if let Some(before) = this.mcp_history.pages.pop() {
                                    this.mcp_history.before = before;
                                    this.reload_mcp_history(cx);
                                }
                            })),
                    )
                    .child(
                        div()
                            .flex_1()
                            .text_size(px(10.))
                            .text_color(rgb(p.text_muted))
                            .text_center()
                            .child(format!("第 {} 页", self.mcp_history.pages.len() + 1)),
                    )
                    .child(
                        Button::new("下一页")
                            .kind(ButtonKind::Plain)
                            .size(ButtonSize::Mini)
                            .theme(self.theme)
                            .when(!self.mcp_history.has_more, |b| b.disabled())
                            .render()
                            .debug_selector(|| "mcp-history-next".into())
                            .on_click(cx.listener(|this, _, _, cx| {
                                if this.mcp_history.has_more {
                                    let before = this.mcp_history.rows.last().map(|row| row.id);
                                    this.mcp_history.pages.push(this.mcp_history.before);
                                    this.mcp_history.before = before;
                                    this.reload_mcp_history(cx);
                                }
                            })),
                    ),
            )
    }

    pub(super) fn mcp_history_workspace(&self, cx: &mut Context<Self>) -> gpui::Div {
        let p = self.theme.palette();
        let connected = self.mcp_history.server.is_some();
        let enabled_external = self
            .mcp_history
            .sources
            .iter()
            .filter(|s| s.enabled)
            .count();
        let status_text = if self.mcp_history.syncing {
            "● 同步中…".to_owned()
        } else if enabled_external > 0 {
            format!(
                "{} · {} 个外部数据源",
                if connected { "● 已就绪" } else { "○ MCP 未启动" },
                enabled_external
            )
        } else if connected {
            "● 已就绪".to_owned()
        } else {
            "○ 未启动".to_owned()
        };
        let mut body = div()
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(p.surface))
            .debug_selector(|| "mcp-history-workspace".into())
            .child(
                div()
                    .flex_shrink_0()
                    .px_5()
                    .py_4()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(
                        div()
                            .flex_1()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .text_size(px(18.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child("Agent 调用历史"),
                            )
                            .child(
                                div()
                                    .text_size(px(11.))
                                    .text_color(rgb(p.text_muted))
                                    .child("按日期聚合查看内置 MCP 与外部数据源的 agent 工具调用"),
                            ),
                    )
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(rgb(p.text_muted))
                            .child(status_text),
                    )
                    .child(
                        Button::new("数据源")
                            .icon(Icon::Database)
                            .kind(ButtonKind::Plain)
                            .size(ButtonSize::Mini)
                            .theme(self.theme)
                            .render()
                            .debug_selector(|| "mcp-history-sources-button".into())
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.open_tool_sources_dialog(cx);
                            })),
                    )
                    .child(
                        Button::new("刷新")
                            .icon(Icon::Refresh)
                            .kind(ButtonKind::Plain)
                            .size(ButtonSize::Mini)
                            .theme(self.theme)
                            .render()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.sync_enabled_tool_sources(cx);
                                this.reload_mcp_history(cx);
                            })),
                    )
                    .child(
                        Button::new("复制连接配置")
                            .icon(Icon::Copy)
                            .kind(ButtonKind::Tinted)
                            .size(ButtonSize::Regular)
                            .theme(self.theme)
                            .render()
                            .debug_selector(|| "mcp-history-copy-config".into())
                            .on_click(cx.listener(|this, _, _, cx| {
                                match mcp::configuration() {
                                    Ok(config) => {
                                        cx.write_to_clipboard(ClipboardItem::new_string(
                                            serde_json::to_string_pretty(&config).unwrap(),
                                        ));
                                        this.notice = "已复制 MCP 连接配置".into();
                                    }
                                    Err(error) => this.notice = error,
                                };
                                cx.notify();
                            })),
                    ),
            )
            .when_some(
                self.mcp_history
                    .server_error
                    .as_ref()
                    .or(self.mcp_history.error.as_ref())
                    .cloned(),
                |s, error| {
                    s.child(
                        div()
                            .px_5()
                            .py_2()
                            .text_size(px(11.))
                            .text_color(rgb(self.theme.color(0xd9342b)))
                            .child(format!("数据源提示：{error}")),
                    )
                },
            );
        if let Some(record) = &self.mcp_history.selected {
            let summary = &record.summary;
            let source_name = self.source_display_name(&summary.source_id);
            let has_error = record.error.is_some();
            let has_meta = record.meta.is_some();
            body = body
                .child(
                    div()
                        .px_5()
                        .py_3()
                        .flex_shrink_0()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .border_b_1()
                        .border_color(rgb(p.border))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_3()
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .font_family("Menlo")
                                        .text_size(px(13.))
                                        .font_weight(FontWeight::MEDIUM)
                                        .child(summary.tool.clone()),
                                )
                                .child(
                                    div()
                                        .px_2()
                                        .py(px(2.))
                                        .rounded(px(5.))
                                        .bg(rgb(p.surface_subtle))
                                        .text_size(px(10.))
                                        .text_color(rgb(p.text_muted))
                                        .child(source_name),
                                )
                                .child(
                                    div()
                                        .text_size(px(11.))
                                        .text_color(rgb(self.theme.color(if summary.success {
                                            0x24864c
                                        } else {
                                            0xd9342b
                                        })))
                                        .child(if summary.success { "成功" } else { "失败" }),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .gap_3()
                                .text_size(px(11.))
                                .text_color(rgb(p.text_muted))
                                .child(summary.timestamp())
                                .child(summary.client.clone())
                                .child(format!("{} ms", summary.duration_ms))
                                .child(format!("请求 {}", summary.rpc_id))
                                .when(!summary.turn_id.is_empty(), |meta| {
                                    meta.child(format!("Turn {}", summary.turn_id))
                                })
                                .when(!summary.session_id.is_empty(), |meta| {
                                    meta.child(format!("会话 {}", summary.session_id))
                                })
                                .when(!summary.workspace.is_empty(), |meta| {
                                    meta.child(summary.workspace.clone())
                                }),
                        ),
                )
                .child(
                    div()
                        .h(px(40.))
                        .flex_shrink_0()
                        .px_5()
                        .flex()
                        .items_center()
                        .gap_5()
                        .child(
                            tab_button("参数", self.mcp_history.tab == 0, self.theme)
                                .debug_selector(|| "mcp-history-arguments-tab".into())
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.mcp_history.tab = 0;
                                    this.sync_mcp_history_detail(cx);
                                    cx.notify();
                                })),
                        )
                        .child(
                            tab_button("结果", self.mcp_history.tab == 1, self.theme)
                                .debug_selector(|| "mcp-history-result-tab".into())
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.mcp_history.tab = 1;
                                    this.sync_mcp_history_detail(cx);
                                    cx.notify();
                                })),
                        )
                        .when(has_error, |tabs| {
                            tabs.child(
                                tab_button("错误", self.mcp_history.tab == 2, self.theme)
                                    .debug_selector(|| "mcp-history-error-tab".into())
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.mcp_history.tab = 2;
                                        this.sync_mcp_history_detail(cx);
                                        cx.notify();
                                    })),
                            )
                        })
                        .when(has_meta, |tabs| {
                            tabs.child(
                                tab_button("元信息", self.mcp_history.tab == 3, self.theme)
                                    .debug_selector(|| "mcp-history-meta-tab".into())
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.mcp_history.tab = 3;
                                        this.sync_mcp_history_detail(cx);
                                        cx.notify();
                                    })),
                            )
                        })
                        .child(div().flex_1())
                        .when_some(
                            (self.mcp_history.tab == 1)
                                .then(|| {
                                    self.mcp_history
                                        .preview
                                        .as_ref()
                                        .and_then(|p| p.copy_text())
                                        .map(ToOwned::to_owned)
                                })
                                .flatten(),
                            |tabs, copy_text| {
                                tabs.child(
                                    Button::new("复制文本")
                                        .icon(Icon::Copy)
                                        .kind(ButtonKind::Plain)
                                        .size(ButtonSize::Mini)
                                        .theme(self.theme)
                                        .render()
                                        .debug_selector(|| "mcp-history-copy-preview-text".into())
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            cx.write_to_clipboard(ClipboardItem::new_string(
                                                copy_text.clone(),
                                            ));
                                            this.notice = "已复制文本内容".into();
                                            cx.notify();
                                        })),
                                )
                            },
                        )
                        .when(
                            self.mcp_history.tab == 1 && self.mcp_history.preview.is_some(),
                            |tabs| {
                                let owner = cx.entity().downgrade();
                                tabs.child(
                                    SegmentedControl::new([
                                        SegmentOption::new("预览"),
                                        SegmentOption::new("JSON"),
                                    ])
                                    .id("mcp-history-result-mode")
                                    .compact()
                                    .selected(if self.mcp_history.preview_mode { 0 } else { 1 })
                                    .theme(self.theme)
                                    .on_change(move |index, _, cx| {
                                        let _ = owner.update(cx, |this, cx| {
                                            this.mcp_history.preview_mode = index == 0;
                                            cx.notify();
                                        });
                                    })
                                    .render(),
                                )
                            },
                        )
                        .child(
                            div()
                                .text_size(px(10.))
                                .text_color(rgb(p.text_muted))
                                .child("密钥字段已隐藏"),
                        ),
                )
                .child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .min_w_0()
                        .px_5()
                        .pb_4()
                        .child(
                            if self.mcp_history.tab == 1
                                && self.mcp_history.preview_mode
                                && let Some(preview) = &self.mcp_history.preview
                            {
                                preview.render(self.theme, cx).into_any_element()
                            } else {
                                self.mcp_history.detail.clone().into_any_element()
                            },
                        ),
                );
        } else {
            body = body.child(
                div()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap_3()
                    .text_color(rgb(p.text_muted))
                    .child(Icon::Workflow.render(30.))
                    .child(div().text_size(px(14.)).text_color(rgb(p.text)).child(
                        if self.mcp_history.total == 0 {
                            "还没有工具调用记录"
                        } else {
                            "选择一条调用查看详情"
                        },
                    ))
                    .child(
                        div()
                            .text_size(px(11.))
                            .child("内置 MCP 调用或配置的外部数据源（如 DevSpace / JSONL）会聚合显示在这里"),
                    ),
            );
        }
        body
    }

    pub(super) fn tool_sources_dialog(&self, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        if !self.mcp_history.show_sources_dialog {
            return None;
        }
        let p = self.theme.palette();
        let editing = self.mcp_history.editing_source_id.is_some();
        let selected_driver = self
            .mcp_history
            .source_driver
            .read(cx)
            .value()
            .map(|v| SourceDriver::parse(v.as_ref()))
            .unwrap_or(SourceDriver::DevSpaceSqlite);

        let mut source_list = div().flex().flex_col().gap_2().child(
            div()
                .px_3()
                .py_2p5()
                .rounded(px(8.))
                .border_1()
                .border_color(rgb(p.border))
                .bg(rgb(p.surface_subtle))
                .flex()
                .items_center()
                .gap_3()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap_0p5()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(
                                    div()
                                        .text_size(px(12.))
                                        .font_weight(FontWeight::MEDIUM)
                                        .child("Glint MCP"),
                                )
                                .child(
                                    div()
                                        .px_1p5()
                                        .py(px(1.))
                                        .rounded(px(4.))
                                        .bg(rgb(p.panel))
                                        .text_size(px(9.))
                                        .text_color(rgb(p.text_muted))
                                        .child("内置"),
                                ),
                        )
                        .child(
                            div()
                                .text_size(px(10.))
                                .text_color(rgb(p.text_muted))
                                .child("Glint API 本地 MCP 服务实时写入当前工作区"),
                        ),
                )
                .child(
                    div()
                        .text_size(px(10.))
                        .text_color(rgb(p.text_muted))
                        .child(if self.mcp_history.server.is_some() {
                            "运行中"
                        } else {
                            "未启动"
                        }),
                ),
        );

        for source in &self.mcp_history.sources {
            let source_clone = source.clone();
            let toggle_id = source.id.clone();
            let sync_id = source.id.clone();
            let delete_id = source.id.clone();
            let owner = cx.entity().downgrade();
            let status_hint = if let Some(err) = &source.last_error {
                format!("同步异常：{err}")
            } else if let Some(ts) = source.last_sync_at_ms {
                let summary = mcp_history::Summary {
                    id: 0,
                    started_at_ms: ts,
                    client: String::new(),
                    rpc_id: String::new(),
                    tool: String::new(),
                    duration_ms: 0,
                    success: true,
                    source_id: String::new(),
                    external_id: String::new(),
                    workspace: String::new(),
                    session_id: String::new(),
                    turn_id: String::new(),
                    arg_preview: String::new(),
                };
                format!(
                    "上次同步 {} · 间隔 {}s",
                    summary.time(),
                    source.config.poll_interval_secs
                )
            } else {
                format!("尚未同步 · 间隔 {}s", source.config.poll_interval_secs)
            };
            let has_err = source.last_error.is_some();
            source_list = source_list.child(
                div()
                    .px_3()
                    .py_2p5()
                    .rounded(px(8.))
                    .border_1()
                    .border_color(rgb(if self.mcp_history.editing_source_id.as_deref()
                        == Some(source.id.as_str())
                    {
                        p.accent
                    } else {
                        p.border
                    }))
                    .bg(rgb(p.surface))
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        div()
                                            .text_size(px(12.))
                                            .font_weight(FontWeight::MEDIUM)
                                            .truncate()
                                            .child(source.name.clone()),
                                    )
                                    .child(
                                        div()
                                            .px_1p5()
                                            .py(px(1.))
                                            .rounded(px(4.))
                                            .bg(rgb(p.surface_subtle))
                                            .text_size(px(9.))
                                            .text_color(rgb(p.text_muted))
                                            .child(format!(
                                                "{} · {}",
                                                source.mode.label(),
                                                source.driver.short_label()
                                            )),
                                    ),
                            )
                            .child(
                                div()
                                    .font_family("Menlo")
                                    .text_size(px(10.))
                                    .text_color(rgb(p.text_muted))
                                    .truncate()
                                    .child(source.config.path.clone()),
                            )
                            .child(
                                div()
                                    .text_size(px(10.))
                                    .text_color(rgb(if has_err {
                                        self.theme.color(0xd9342b)
                                    } else {
                                        p.text_muted
                                    }))
                                    .truncate()
                                    .child(status_hint),
                            ),
                    )
                    .child(
                        Switch::new("")
                            .checked(source.enabled)
                            .theme(self.theme)
                            .on_change(move |enabled, _, cx| {
                                let _ = owner.update(cx, |this, cx| {
                                    this.toggle_tool_source(&toggle_id, enabled, cx);
                                });
                            })
                            .render(),
                    )
                    .child(
                        IconButton::new(Icon::Refresh, "立即同步")
                            .plain()
                            .theme(self.theme)
                            .render()
                            .size(px(24.))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.sync_single_tool_source(&sync_id, cx);
                            })),
                    )
                    .child(
                        IconButton::new(Icon::Pencil, "编辑数据源")
                            .plain()
                            .theme(self.theme)
                            .render()
                            .size(px(24.))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.edit_tool_source(&source_clone, cx);
                            })),
                    )
                    .child(
                        IconButton::new(Icon::Trash, "删除数据源")
                            .plain()
                            .theme(self.theme)
                            .render()
                            .size(px(24.))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.delete_tool_source(&delete_id, cx);
                            })),
                    ),
            );
        }

        let content = div()
            .flex()
            .flex_col()
            .gap_4()
            .debug_selector(|| "tool-sources-dialog".into())
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_0p5()
                            .child(
                                div()
                                    .text_size(px(15.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child("调用历史数据源"),
                            )
                            .child(
                                div()
                                    .text_size(px(11.))
                                    .text_color(rgb(p.text_muted))
                                    .child("配置外部工具的拉取数据源（DevSpace SQLite / JSONL），增量同步并统一脱敏展示"),
                            ),
                    ),
            )
            .child(
                div()
                    .max_h(px(210.))
                    .id("tool-sources-list-scroll")
                    .overflow_y_scroll()
                    .child(source_list),
            )
            .child(
                div()
                    .pt_3()
                    .border_t_1()
                    .border_color(rgb(p.border))
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(if editing {
                                        "编辑数据源"
                                    } else {
                                        "添加拉取数据源"
                                    }),
                            )
                            .when(editing, |row| {
                                row.child(
                                    Button::new("取消编辑")
                                        .kind(ButtonKind::Plain)
                                        .size(ButtonSize::Mini)
                                        .theme(self.theme)
                                        .render()
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.reset_tool_source_form(cx);
                                            cx.notify();
                                        })),
                                )
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_3()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .gap_1()
                                    .child(
                                        div()
                                            .text_size(px(11.))
                                            .text_color(rgb(p.text_muted))
                                            .child("数据源名称"),
                                    )
                                    .child(self.mcp_history.source_name.clone()),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_1()
                                    .child(
                                        div()
                                            .text_size(px(11.))
                                            .text_color(rgb(p.text_muted))
                                            .child("驱动类型（拉取模式）"),
                                    )
                                    .child(self.mcp_history.source_driver.clone()),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .child(
                                        div()
                                            .text_size(px(11.))
                                            .text_color(rgb(p.text_muted))
                                            .child(match selected_driver {
                                                SourceDriver::DevSpaceSqlite => {
                                                    "DevSpace SQLite 文件路径（只读 WAL 访问）"
                                                }
                                                SourceDriver::JsonlFile => "JSONL 日志文件路径",
                                            }),
                                    )
                                    .when(selected_driver == SourceDriver::DevSpaceSqlite, |row| {
                                        row.child(
                                            Button::new("填入默认路径")
                                                .kind(ButtonKind::Plain)
                                                .size(ButtonSize::Mini)
                                                .theme(self.theme)
                                                .render()
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    let default_path =
                                                        tool_sources::default_devspace_db_path();
                                                    if this
                                                        .mcp_history
                                                        .source_name
                                                        .read(cx)
                                                        .value()
                                                        .trim()
                                                        .is_empty()
                                                    {
                                                        this.mcp_history.source_name.update(
                                                            cx,
                                                            |e, cx| e.set_value("DevSpace", cx),
                                                        );
                                                    }
                                                    this.mcp_history.source_path.update(
                                                        cx,
                                                        |e, cx| e.set_value(default_path, cx),
                                                    );
                                                    cx.notify();
                                                })),
                                        )
                                    }),
                            )
                            .child(self.mcp_history.source_path.clone()),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_3()
                            .child(
                                div()
                                    .text_size(px(11.))
                                    .text_color(rgb(p.text_muted))
                                    .child("轮询间隔（秒）"),
                            )
                            .child(div().w(px(80.)).child(self.mcp_history.source_interval.clone()))
                            .child(div().flex_1())
                            .child(
                                Button::new("测试连接")
                                    .kind(ButtonKind::Gray)
                                    .size(ButtonSize::Mini)
                                    .theme(self.theme)
                                    .render()
                                    .debug_selector(|| "tool-source-test".into())
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.test_tool_source_form(cx);
                                    })),
                            )
                            .child(
                                Button::new(if editing { "保存修改" } else { "添加并同步" })
                                    .size(ButtonSize::Mini)
                                    .theme(self.theme)
                                    .render()
                                    .debug_selector(|| "tool-source-save".into())
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.save_tool_source_form(cx);
                                    })),
                            ),
                    )
                    .when_some(self.mcp_history.source_message.clone(), |form, (ok, msg)| {
                        form.child(
                            div()
                                .text_size(px(11.))
                                .text_color(rgb(self.theme.color(if ok {
                                    0x24864c
                                } else {
                                    0xd9342b
                                })))
                                .child(msg),
                        )
                    }),
            );

        Some(
            Dialog::new("tool-sources-dialog", content)
                .focus_handles([
                    self.mcp_history.source_name.read(cx).focus_handle(cx),
                    self.mcp_history.source_path.read(cx).focus_handle(cx),
                    self.mcp_history.source_interval.read(cx).focus_handle(cx),
                ])
                .theme(self.theme)
                .width(560.)
                .on_close(cx.listener(|this, _, window, cx| {
                    this.mcp_history.show_sources_dialog = false;
                    window.focus(&this.focus, cx);
                    cx.notify();
                }))
                .render(),
        )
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

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};
    fn dispatch(
        host: &mut Workbench,
        tool: &str,
        arguments: Value,
        client: &str,
        cx: &mut Context<Workbench>,
    ) -> Result<Value, String> {
        let (reply, receiver) = std::sync::mpsc::channel();
        host.execute_mcp_call(
            mcp::Call {
                name: tool.into(),
                arguments,
                deadline: Instant::now() + std::time::Duration::from_secs(30),
                reply,
                metadata: mcp::CallMetadata {
                    client: client.into(),
                    rpc_id: "42".into(),
                    started_at_ms: chrono::Utc::now().timestamp_millis(),
                    started: Instant::now(),
                },
                rejection: None,
            },
            cx,
        );
        receiver.recv().unwrap()
    }
    #[gpui::test]
    fn mcp_calls_record_success_failure_and_redact_before_persisting(
        cx: &mut gpui::TestAppContext,
    ) {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("workspace.sqlite3");
        let host = cx.new(|cx| Workbench::with_store(storage::Store::open(&path).unwrap(), cx));
        host.update(cx, |host, cx| {
            dispatch(
                host,
                "glint_environment_create",
                json!({"name":"Dev"}),
                "Agent",
                cx,
            )
            .unwrap();
            dispatch(
                host,
                "glint_environment_variable_set",
                json!({"environment":"Dev","name":"api_key","value":"long-secret-value","secret":true}),
                "Agent",
                cx,
            )
            .unwrap();
            let revealed = dispatch(
                host,
                "glint_environment_get",
                json!({"environment":"Dev","include_secrets":true}),
                "Agent",
                cx,
            )
            .unwrap();
            assert_eq!(revealed["variables"][0]["value"], "long-secret-value");
            assert!(
                dispatch(
                    host,
                    "glint_request_get",
                    json!({"request_id":"missing"}),
                    "Agent",
                    cx
                )
                .is_err()
            );
            let page = host
                .workspace
                .storage
                .mcp_call_page("", None, None, 100)
                .unwrap();
            assert_eq!(page.total, 4);
            assert!(!page.rows[0].success);
            assert_eq!(page.rows[0].client, "Agent");
            for row in page.rows {
                let record = host.workspace.storage.mcp_call_record(row.id).unwrap();
                assert!(!record.arguments.to_string().contains("long-secret-value"));
                assert!(!record.result.to_string().contains("long-secret-value"));
            }
        });
        assert_eq!(
            storage::Store::open(&path)
                .unwrap()
                .mcp_call_page("", None, None, 100)
                .unwrap()
                .total,
            4
        );
    }
    #[gpui::test]
    fn rail_opens_grouped_history_details_and_returns_to_requests(cx: &mut gpui::TestAppContext) {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("workspace.sqlite3");
        let (host, window) = cx.add_window_view(|_, cx| {
            let mut host = Workbench::with_store(storage::Store::open(&path).unwrap(), cx);
            for (stamp, tool, success) in [
                ("2026-10-16T12:00:00Z", "glint_request_get", true),
                ("2026-10-17T12:00:00Z", "glint_request_send", false),
            ] {
                let time = chrono::DateTime::parse_from_rfc3339(stamp)
                    .unwrap()
                    .timestamp_millis();
                host.workspace
                    .storage
                    .append_mcp_call(&mcp_history::Record {
                        summary: mcp_history::Summary {
                            id: 0,
                            started_at_ms: time,
                            client: "Agent".into(),
                            rpc_id: "1".into(),
                            tool: tool.into(),
                            duration_ms: 3,
                            success,
                            source_id: mcp_history::BUILTIN_GLINT_MCP_SOURCE_ID.into(),
                            external_id: String::new(),
                            workspace: String::new(),
                            session_id: String::new(),
                            turn_id: String::new(),
                            arg_preview: String::new(),
                        },
                        arguments: json!({"query":"hello"}),
                        result: json!({"error":"test failure"}),
                        error: None,
                        meta: None,
                    })
                    .unwrap();
            }
            host
        });
        let bounds = window.debug_bounds("open-mcp-history").unwrap();
        window.simulate_click(bounds.center(), gpui::Modifiers::default());
        assert!(window.debug_bounds("mcp-history-workspace").is_some());
        assert!(window.debug_bounds("mcp-history-day-2026-10-17").is_some());
        assert!(window.debug_bounds("mcp-history-day-2026-10-16").is_some());
        host.update(window, |host, cx| {
            assert_eq!(host.page, crate::Page::Mcp);
            assert_eq!(host.mcp_history.rows.len(), 2);
            assert!(host.mcp_history.detail.read(cx).content().contains("hello"));
        });
        let bounds = window.debug_bounds("mcp-history-result-tab").unwrap();
        window.simulate_click(bounds.center(), gpui::Modifiers::default());
        host.update(window, |host, cx| {
            assert!(
                host.mcp_history
                    .detail
                    .read(cx)
                    .content()
                    .contains("test failure")
            )
        });
        host.update(window, |host, cx| {
            host.mcp_history
                .search
                .update(cx, |input, cx| input.set_value("request_get", cx))
        });
        window.run_until_parked();
        host.update(window, |host, _| {
            assert_eq!(host.mcp_history.rows.len(), 1);
            assert_eq!(host.mcp_history.rows[0].tool, "glint_request_get");
        });
        let bounds = window.debug_bounds("mcp-history-copy-config").unwrap();
        window.simulate_click(bounds.center(), gpui::Modifiers::default());
        let config: Value =
            serde_json::from_str(&window.read_from_clipboard().unwrap().text().unwrap()).unwrap();
        assert_eq!(config["mcpServers"]["glint-api"]["args"][0], "--mcp");
        host.update(window, |host, cx| {
            host.open_plugin_manager(cx);
            assert!(host.page != crate::Page::Mcp);
            host.open_mcp_history(cx);
            assert_eq!(host.page, crate::Page::Mcp);
            host.mcp_call("glint_ui_set", json!({"section":"requests"}), cx)
                .unwrap();
            assert!(host.page != crate::Page::Mcp);
        });
    }

    #[gpui::test]
    fn external_jsonl_source_syncs_and_filters_in_history_ui(cx: &mut gpui::TestAppContext) {
        use std::io::Write;
        let directory = tempfile::tempdir().unwrap();
        let db_path = directory.path().join("workspace.sqlite3");
        let log_path = directory.path().join("calls.jsonl");
        {
            let mut f = std::fs::File::create(&log_path).unwrap();
            writeln!(
                f,
                r#"{{"id":"ext-1","ts":"2026-12-14T10:00:00Z","tool":"dev_bash","client":"devspace","duration_ms":22,"success":true,"args":{{"command":"cargo check"}},"result":{{"ok":true}}}}"#
            )
            .unwrap();
        }
        let (host, window) = cx.add_window_view(|_, cx| {
            Workbench::with_store(storage::Store::open(&db_path).unwrap(), cx)
        });
        host.update(window, |host, cx| {
            host.workspace
                .storage
                .append_mcp_call(&mcp_history::tests::record(
                    1_765_700_000_000,
                    "glint_request_get",
                    true,
                ))
                .unwrap();
            let source = host
                .workspace
                .storage
                .upsert_tool_call_source(
                    None,
                    "Local JSONL",
                    SourceDriver::JsonlFile,
                    &SourceConfig {
                        path: log_path.to_string_lossy().into_owned(),
                        poll_interval_secs: 5,
                    },
                    true,
                )
                .unwrap();
            host.workspace
                .storage
                .sync_tool_call_source(&source.id)
                .unwrap();
            host.reload_tool_sources(cx);
            host.open_mcp_history(cx);
            assert_eq!(host.mcp_history.total, 2);

            // Filter only the external source.
            host.mcp_history.selected_source = Some(source.id.clone());
            host.reload_mcp_history(cx);
            assert_eq!(host.mcp_history.total, 1);
            assert_eq!(host.mcp_history.rows[0].tool, "dev_bash");
        });
    }

    #[gpui::test]
    fn vault_mcp_tools_are_only_exposed_in_hosted_workbench_and_redact_audit(
        cx: &mut gpui::TestAppContext,
    ) {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("workspace.sqlite3");
        let vault_path = directory.path().join("vault.sqlite3");
        let host = cx.new(|cx| {
            let mut store = storage::Store::open(&path).unwrap();
            let data = store.load().unwrap();
            let vault = cx.new(|cx| {
                glint_vault::VaultPage::new(vault_path, ThemePreset::Moonstone, cx)
            });
            vault.update(cx, |vault, cx| vault.lock(cx));
            Workbench::with_workspace_vault(store, data, Some(vault), cx)
        });
        host.update(cx, |host, cx| {
            assert!(dispatch(host, "glint_vault_list", json!({}), "Agent", cx).is_err());
            assert!(
                dispatch(
                    host,
                    "glint_vault_get",
                    json!({"entry_id":"1","include_secrets":true}),
                    "Agent",
                    cx
                )
                .is_err()
            );

            host.host_shell = Some(std::rc::Rc::new(|_| gpui::div().into_any_element()));
            let list = dispatch(host, "glint_vault_list", json!({}), "Agent", cx).unwrap();
            assert_eq!(list["status"], "locked");
            let get = dispatch(
                host,
                "glint_vault_get",
                json!({"entry_id":"1","include_secrets":true}),
                "Agent",
                cx,
            )
            .unwrap();
            assert_eq!(get["status"], "locked");
        });

        let mut payload = json!({
            "entry": {
                "id": "1",
                "title": "Work",
                "password": "plain-password-123",
                "notes": "secret-notes-456"
            }
        });
        crate::workspace_service::redact(&mut payload);
        assert_eq!(payload["entry"]["password"], "[REDACTED]");
        assert_eq!(payload["entry"]["notes"], "[REDACTED]");
    }
}
