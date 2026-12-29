//! Standalone response panel: body, headers, tests, execution traces, sent-request snapshot,
//! search, HTML WebView preview, and JSONPath interactive picking.

use super::*;
use gpui::{EventEmitter, MouseButton, MouseDownEvent};
use std::rc::Rc;

mod host;
mod views;

#[cfg(test)]
mod tests;

#[derive(Clone, Default)]
pub(crate) struct ResponsePanelHostContext {
    pub(crate) has_response: bool,
    pub(crate) is_json: bool,
    pub(crate) is_html: bool,
    pub(crate) is_event_stream: bool,
    pub(crate) status: Option<u16>,
    pub(crate) bytes: usize,
    pub(crate) elapsed_ms: u128,
    pub(crate) sending: bool,
    pub(crate) error: Option<String>,
    pub(crate) has_sent_curl: bool,
    /// Only populated when `response_tab == 3`.
    pub(crate) traces: Vec<TraceEntry>,
    /// Only populated when `response_tab == 4`.
    pub(crate) sent_request: Option<String>,
    /// Only populated when `response_header_menu.is_some()`.
    pub(crate) header_menu_target: Option<(String, String)>,
    /// Only populated when `response_header_menu.is_some()`.
    pub(crate) header_menu_actions: Vec<plugins::HeaderEntry>,
    /// Only populated when `is_html`.
    pub(crate) html_text: Option<String>,
}

pub(crate) enum ResponsePanelEvent {
    CopyResponseCurl,
    CopyResponse,
    CopyText {
        text: String,
        notice: String,
    },
    RunHeaderAction {
        index: usize,
        entry: plugins::HeaderEntry,
    },
    AssignJsonNode {
        node: json_path::JsonNode,
        target: Option<usize>,
        window: gpui::AnyWindowHandle,
    },
    FormatChanged,
    SyncExtractorCells,
    Notice(String),
    FocusRoot,
}

pub(crate) struct ResponsePanel {
    pub(crate) response_tab: usize,
    pub(crate) request_preview: Entity<CodeCard>,
    pub(crate) response_headers_table: Entity<DataTable>,
    pub(crate) response_headers_scroll: gpui::ScrollHandle,
    pub(crate) response_header_entries: Vec<[Entity<TextEntry>; 2]>,
    pub(crate) response: Entity<CodeCard>,
    pub(crate) response_search: Entity<TextEntry>,
    pub(crate) show_response_search: bool,
    pub(crate) response_search_index: Option<usize>,
    pub(crate) response_search_count: usize,
    pub(crate) json_nodes: Vec<json_path::JsonNode>,
    pub(crate) json_pick: Option<usize>,
    pub(crate) json_hover: Option<usize>,
    pub(crate) json_menu: Option<(json_path::JsonNode, gpui::Point<gpui::Pixels>)>,
    /// Response header context menu: the header row index and the right-click position.
    pub(crate) response_header_menu: Option<(usize, gpui::Point<gpui::Pixels>)>,
    pub(crate) pretty: bool,
    pub(crate) html_preview: bool,
    #[cfg(all(feature = "webview", any(target_os = "macos", target_os = "windows")))]
    pub(crate) html_webview: Option<Entity<gpui_glint::components::WebView>>,
    #[cfg(all(feature = "webview", any(target_os = "macos", target_os = "windows")))]
    pub(crate) html_webview_source: Option<String>,
    #[cfg(all(feature = "webview", any(target_os = "macos", target_os = "windows")))]
    pub(crate) html_window: Option<gpui::WindowId>,
    #[cfg(all(feature = "webview", any(target_os = "macos", target_os = "windows")))]
    pub(crate) html_windows: HashMap<
        gpui::WindowId,
        (
            Option<Entity<gpui_glint::components::WebView>>,
            Option<String>,
        ),
    >,
    pub(super) host: ResponsePanelHostContext,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<ResponsePanelEvent> for ResponsePanel {}

impl ResponsePanel {
    pub(crate) fn new(cx: &mut Context<Self>) -> Self {
        let response = cx.new(|cx| {
            CodeCard::new(cx, "json", "")
                .read_only(true)
                .show_header(false)
                .viewport()
        });
        let request_preview = cx.new(|cx| {
            CodeCard::new(cx, "http", "")
                .read_only(true)
                .show_header(false)
                .viewport()
        });
        let response_headers_table = cx.new(|cx| {
            DataTable::new(
                cx,
                [
                    TableColumn::new("名称", 180.),
                    TableColumn::new("值", 240.).flexible(),
                ],
                [],
            )
            .document()
            .compact()
            .empty_row("暂无响应头。")
        });
        let response_search =
            cx.new(|cx| TextEntry::new(cx, "搜索响应体…", "").font_size(12.));
        let subscriptions = vec![cx.observe(&response_search, |this, _, cx| {
            this.sync_search(false, cx);
        })];
        Self {
            response_tab: 0,
            request_preview,
            response_headers_table,
            response_headers_scroll: gpui::ScrollHandle::new(),
            response_header_entries: vec![],
            response,
            response_search,
            show_response_search: false,
            response_search_index: None,
            response_search_count: 0,
            json_nodes: vec![],
            json_pick: None,
            json_hover: None,
            json_menu: None,
            response_header_menu: None,
            pretty: true,
            html_preview: false,
            #[cfg(all(feature = "webview", any(target_os = "macos", target_os = "windows")))]
            html_webview: None,
            #[cfg(all(feature = "webview", any(target_os = "macos", target_os = "windows")))]
            html_webview_source: None,
            #[cfg(all(feature = "webview", any(target_os = "macos", target_os = "windows")))]
            html_window: None,
            #[cfg(all(feature = "webview", any(target_os = "macos", target_os = "windows")))]
            html_windows: HashMap::new(),
            host: ResponsePanelHostContext::default(),
            _subscriptions: subscriptions,
        }
    }

    pub(crate) fn sync_host_context(&mut self, host: ResponsePanelHostContext) {
        self.host = host;
    }

    pub(crate) fn set_tab(&mut self, tab: usize, cx: &mut Context<Self>) {
        self.response_tab = tab;
        self.response_header_menu = None;
        cx.notify();
    }

    pub(crate) fn set_request_preview(&mut self, content: String, cx: &mut Context<Self>) {
        self.request_preview
            .update(cx, |editor, cx| editor.set_content(content, cx));
    }

    pub(crate) fn clear_for_send(&mut self, cx: &mut Context<Self>) {
        self.host.is_json = false;
        self.cancel_json_pick(cx);
        self.json_menu = None;
        self.response_header_menu = None;
        self.json_nodes.clear();
        cx.notify();
    }

    pub(crate) fn apply_response(
        &mut self,
        headers: &[(String, String)],
        content: String,
        language: &'static str,
        is_json: bool,
        cx: &mut Context<Self>,
    ) {
        self.host.is_json = is_json;
        self.cancel_json_pick(cx);
        self.json_menu = None;
        self.response_header_menu = None;
        self.response_header_entries = headers
            .iter()
            .map(|(key, value)| {
                [key, value].map(|text| {
                    cx.new(|cx| {
                        TextEntry::new(cx, "", text.clone())
                            .read_only(true)
                            .fit_content()
                            .font_size(11.)
                    })
                })
            })
            .collect();
        let rows = self
            .response_header_entries
            .iter()
            .enumerate()
            .map(|(index, entries)| {
                // One listener per header row; the cell factory rebuilds the element each render.
                let open_menu: Rc<dyn Fn(&MouseDownEvent, &mut Window, &mut App)> =
                    Rc::new(cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                        this.open_header_menu(index, event.position, cx);
                    }));
                TableRow::new(
                    format!("response-header-{index}"),
                    entries.iter().enumerate().map(|(column, entry)| {
                        let entry = entry.clone();
                        let open_menu = open_menu.clone();
                        TableCell::custom(move || {
                            let open_menu = open_menu.clone();
                            div()
                                .id(("response-header-cell", index * 2 + column))
                                .debug_selector(move || {
                                    format!("response-header-{index}-{column}").into()
                                })
                                .w_full()
                                .min_w_0()
                                .h(px(26.))
                                .overflow_x_scroll()
                                .font_family("Menlo")
                                .text_size(px(11.))
                                .on_mouse_down(MouseButton::Right, move |event, window, cx| {
                                    open_menu(event, window, cx)
                                })
                                .child(entry.clone())
                        })
                    }),
                )
            })
            .collect::<Vec<_>>();
        self.response_headers_table
            .update(cx, |table, cx| table.set_rows(rows, cx));
        self.response_headers_scroll
            .set_offset(point(px(0.), px(0.)));
        self.json_nodes = if is_json {
            json_path::index(&content)
        } else {
            vec![]
        };
        self.html_preview = false;
        let folding = self.pretty && is_json;
        self.response.update(cx, |editor, cx| {
            editor.set_json_folding(folding, cx);
            editor.set_language(language, cx);
            editor.set_content(content, cx);
        });
        cx.emit(ResponsePanelEvent::SyncExtractorCells);
        self.sync_search(true, cx);
    }

    /// Updates only the streamed response body without rebuilding header row entities.
    pub(crate) fn update_stream_content(&mut self, content: String, cx: &mut Context<Self>) {
        self.response
            .update(cx, |editor, cx| editor.set_content(content, cx));
        self.sync_search(true, cx);
    }

    pub(crate) fn sync_search(&mut self, force: bool, cx: &mut Context<Self>) {
        let query = if self.show_response_search {
            self.response_search.read(cx).value().to_owned()
        } else {
            String::new()
        };
        if !force && self.response.read(cx).search_query() == query {
            return;
        }
        self.response_search_count = self.response.update(cx, |editor, cx| {
            editor.set_search_query(query, cx);
            let count = editor.search_match_count();
            if count > 0 {
                editor.reveal_search_match(0, cx);
            }
            count
        });
        self.response_search_index = (self.response_search_count > 0).then_some(0);
        cx.notify();
    }

    pub(crate) fn step_search(&mut self, previous: bool, cx: &mut Context<Self>) {
        let count = self.response_search_count;
        if count == 0 {
            return;
        }
        let current = self.response_search_index.unwrap_or(0);
        let index = if previous {
            (current + count - 1) % count
        } else {
            (current + 1) % count
        };
        self.response_search_index = Some(index);
        self.response.update(cx, |editor, cx| {
            editor.reveal_search_match(index, cx);
        });
        cx.notify();
    }

    pub(crate) fn toggle_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.cancel_json_pick(cx);
        self.show_response_search = !self.show_response_search;
        if self.show_response_search {
            self.html_preview = false;
            window.focus(&self.response_search.focus_handle(cx), cx);
        } else {
            cx.emit(ResponsePanelEvent::FocusRoot);
        }
        cx.emit(ResponsePanelEvent::SyncExtractorCells);
        self.sync_search(true, cx);
    }

    pub(crate) fn open_or_focus_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.response_tab = 0;
        if !self.show_response_search {
            self.toggle_search(window, cx);
        } else {
            window.focus(&self.response_search.focus_handle(cx), cx);
            cx.notify();
        }
    }

    pub(crate) fn cancel_json_pick(&mut self, cx: &mut Context<Self>) {
        self.json_pick = None;
        self.json_hover = None;
        let folding = self.pretty && self.host.is_json;
        self.response.update(cx, |editor, cx| {
            editor.set_source_highlight(None, cx);
            editor.set_json_folding(folding, cx);
        });
    }

    pub(crate) fn begin_json_pick(&mut self, row: usize, cx: &mut Context<Self>) -> bool {
        if self.json_nodes.is_empty() {
            return false;
        }
        self.response
            .update(cx, |editor, cx| editor.set_json_folding(false, cx));
        self.json_pick = Some(row);
        cx.notify();
        true
    }

    pub(crate) fn dismiss_escape(&mut self, cx: &mut Context<Self>) -> bool {
        if self.json_pick.is_none()
            && self.json_menu.is_none()
            && self.response_header_menu.is_none()
        {
            return false;
        }
        self.cancel_json_pick(cx);
        self.json_menu = None;
        self.response_header_menu = None;
        cx.notify();
        true
    }

    /// Right-click on a response header row opens its context menu at the pointer.
    pub(crate) fn open_header_menu(
        &mut self,
        index: usize,
        position: gpui::Point<gpui::Pixels>,
        cx: &mut Context<Self>,
    ) {
        if index >= self.response_header_entries.len() {
            return;
        }
        self.response_header_menu = Some((index, position));
        cx.stop_propagation();
        cx.notify();
    }

    pub(super) fn json_node_at(&self, position: gpui::Point<gpui::Pixels>, cx: &App) -> Option<usize> {
        let offset = self.response.read(cx).source_offset_at(position)?;
        self.json_nodes
            .iter()
            .enumerate()
            .filter(|(_, node)| node.range.contains(&offset))
            .min_by_key(|(_, node)| node.range.len())
            .map(|(index, _)| index)
    }

    #[cfg(all(feature = "webview", any(target_os = "macos", target_os = "windows")))]
    pub(crate) fn activate_html_window(&mut self, window: &Window, cx: &App) {
        let id = window.window_handle().window_id();
        let Some(previous) = self.html_window.replace(id) else {
            return;
        };
        if previous == id {
            return;
        }
        let open = cx
            .windows()
            .into_iter()
            .map(|window| window.window_id())
            .collect::<HashSet<_>>();
        self.html_windows.retain(|id, _| open.contains(id));
        let mut native = self.html_windows.remove(&id).unwrap_or_default();
        std::mem::swap(&mut self.html_webview, &mut native.0);
        std::mem::swap(&mut self.html_webview_source, &mut native.1);
        if open.contains(&previous) {
            self.html_windows.insert(previous, native);
        }
    }

    #[cfg(all(feature = "webview", any(target_os = "macos", target_os = "windows")))]
    pub(crate) fn sync_webview(
        &mut self,
        html_text: Option<&str>,
        visible_base: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<String> {
        self.activate_html_window(window, cx);
        if self.html_preview
            && let Some(text) = html_text
            && self.html_webview_source.as_deref() != Some(text)
        {
            self.preview_html_text(Some(text.to_owned()), window, cx);
        }
        if let Some(view) = &self.html_webview {
            let visible = self.html_preview && visible_base && self.response_tab == 0;
            if let Err(error) = view.update(cx, |view, cx| view.set_visible(visible, cx)) {
                return Some(format!("WebView 显隐失败：{error}"));
            }
        }
        None
    }

    #[cfg(all(feature = "webview", any(target_os = "macos", target_os = "windows")))]
    pub(crate) fn hide_webview(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.activate_html_window(window, cx);
        if let Some(view) = &self.html_webview {
            let _ = view.update(cx, |view, cx| view.set_visible(false, cx));
        }
    }

    pub(crate) fn preview_html(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let html_text = self.host.html_text.clone();
        self.preview_html_text(html_text, window, cx);
    }

    fn preview_html_text(
        &mut self,
        html_text: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        #[cfg(all(feature = "webview", any(target_os = "macos", target_os = "windows")))]
        {
            self.activate_html_window(window, cx);
            let Some(text) = html_text else {
                return;
            };
            if self.html_webview_source.as_deref() == Some(text.as_str())
                && self.html_webview.is_some()
            {
                self.html_preview = true;
                self.show_response_search = false;
                cx.emit(ResponsePanelEvent::SyncExtractorCells);
                self.sync_search(true, cx);
                cx.notify();
                return;
            }
            self.html_webview_source = Some(text.clone());
            let builder = gpui_glint::components::wry::WebViewBuilder::new()
                .with_html(&text)
                .with_incognito(true)
                .with_javascript_disabled()
                .with_navigation_handler(|url| url == "about:blank")
                .with_new_window_req_handler(|_, _| {
                    gpui_glint::components::wry::NewWindowResponse::Deny
                })
                .with_download_started_handler(|_, _| false);
            use gpui_glint::components::wry::raw_window_handle::HasWindowHandle;
            let result = window
                .window_handle()
                .map_err(|e| e.to_string())
                .and_then(|handle| {
                    builder
                        .with_visible(false)
                        .build_as_child(&handle)
                        .map_err(|e| e.to_string())
                });
            match result {
                Ok(native) => {
                    self.html_webview_source = Some(text);
                    self.html_webview =
                        Some(cx.new(|cx| gpui_glint::components::WebView::from_native(native, cx)));
                    self.html_preview = true;
                }
                Err(error) => cx.emit(ResponsePanelEvent::Notice(format!(
                    "无法打开 HTML 预览：{error}"
                ))),
            }
        }
        #[cfg(not(all(feature = "webview", any(target_os = "macos", target_os = "windows"))))]
        {
            let _ = (html_text, window);
            cx.emit(ResponsePanelEvent::Notice(
                "HTML 预览需运行 cargo run -p glint-api --features webview（macOS / Windows）"
                    .into(),
            ));
        }
        if self.html_preview {
            self.show_response_search = false;
            cx.emit(ResponsePanelEvent::SyncExtractorCells);
            self.sync_search(true, cx);
        }
        cx.notify();
    }
}
