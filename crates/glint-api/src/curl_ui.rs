use crate::curl;
use crate::model::Draft;
use gpui::{
    Context, Empty, Entity, EventEmitter, Focusable, IntoElement, Render, Window, div, prelude::*,
    px, rgb,
};
use gpui_glint::{
    components::{CodeCard, FormDialog},
    theme::ThemePreset,
};

pub(crate) enum CurlImportEvent {
    Imported(Draft),
    Closed,
}

pub(crate) struct CurlImportDialog {
    pub(crate) input: Entity<CodeCard>,
    theme: ThemePreset,
    open: bool,
    needs_focus: bool,
    destination: String,
    pub(crate) error: Option<String>,
}

impl EventEmitter<CurlImportEvent> for CurlImportDialog {}

impl CurlImportDialog {
    pub(crate) fn new(theme: ThemePreset, cx: &mut Context<Self>) -> Self {
        Self {
            input: cx.new(|cx| CodeCard::new(cx, "bash", "").show_header(false)),
            theme,
            open: false,
            needs_focus: false,
            destination: String::new(),
            error: None,
        }
    }

    pub(crate) fn is_open(&self) -> bool {
        self.open
    }

    pub(crate) fn open(&mut self, destination: String, cx: &mut Context<Self>) {
        self.destination = destination;
        self.error = None;
        self.open = true;
        self.needs_focus = true;
        cx.notify();
    }

    pub(crate) fn close(&mut self, cx: &mut Context<Self>) {
        self.open = false;
        self.needs_focus = false;
        cx.notify();
    }

    pub(crate) fn set_theme(&mut self, theme: ThemePreset, cx: &mut Context<Self>) {
        self.theme = theme;
        self.input
            .update(cx, |editor, cx| editor.set_theme(theme, cx));
        cx.notify();
    }

    fn submit(&mut self, cx: &mut Context<Self>) {
        match curl::parse(self.input.read(cx).content()) {
            Ok(draft) => {
                self.open = false;
                self.needs_focus = false;
                self.error = None;
                self.input.update(cx, |e, cx| e.set_content("", cx));
                cx.emit(CurlImportEvent::Imported(draft));
                cx.notify();
            }
            Err(error) => {
                self.error = Some(error);
                cx.notify();
            }
        }
    }
}

impl Render for CurlImportDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.open {
            return Empty.into_any_element();
        }
        if self.needs_focus {
            window.focus(&self.input.read(cx).focus_handle(cx), cx);
            self.needs_focus = false;
        }
        let p = self.theme.palette();
        let weak_cancel = cx.entity().downgrade();
        let weak_submit = cx.entity().downgrade();
        FormDialog::new("curl_ui-modal", "从 cURL 导入请求")
            .subtitle(format!("导入到 {}", self.destination))
            .content_debug_selector("curl-import-dialog")
            .width(680.)
            .priority(110)
            .theme(self.theme)
            .focus_handles([self.input.read(cx).focus_handle(cx)])
            .submit_label("导入请求")
            .cancel_debug_selector("cancel-curl-import")
            .submit_debug_selector("submit-curl-import")
            .error(self.error.clone())
            .child(
                div()
                    .text_size(px(11.))
                    .text_color(rgb(p.text_muted))
                    .child("粘贴 Bash / POSIX 格式的 cURL 命令，支持多行、请求头、鉴权、Cookie 和正文。不支持的参数会自动忽略。导入后可编辑，不会自动发送。"),
            )
            .child(div().h(px(280.)).min_h_0().child(self.input.clone()))
            .on_cancel(move |_, cx| {
                let _ = weak_cancel.update(cx, |this, cx| {
                    this.open = false;
                    this.needs_focus = false;
                    cx.emit(CurlImportEvent::Closed);
                    cx.notify();
                });
            })
            .on_submit(move |_, cx| {
                let _ = weak_submit.update(cx, |this, cx| this.submit(cx));
            })
            .render()
    }
}

#[cfg(test)]
mod tests {
    use crate::*;

    fn click(window: &mut gpui::VisualTestContext, selector: &'static str) {
        let rect = window.debug_bounds(selector).unwrap();
        window.simulate_click(rect.center(), gpui::Modifiers::default());
    }

    #[gpui::test]
    fn import_menu_palette_and_response_export_preserve_snapshots(cx: &mut gpui::TestAppContext) {
        cx.update(bind_text_entry_keys);
        cx.update(bind_code_card_keys);
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("workspace.sqlite3");
        let (host, window) = cx.add_window_view(|_, cx| {
            Workbench::with_store(storage::Store::open(&path).unwrap(), cx)
        });
        assert!(window.debug_bounds("open-curl-import").is_none());
        click(window, "collection-more");
        click(window, "open-curl-import");
        assert!(window.debug_bounds("curl-import-dialog").is_some());
        host.update(window, |h, cx| {
            let input = h.curl.read(cx).input.clone();
            input.update(cx, |e, cx| {
                e.set_content("curl https://example.test -X", cx)
            })
        });
        click(window, "submit-curl-import");
        host.update(window, |h, cx| {
            let dialog = h.curl.read(cx);
            assert!(dialog.is_open());
            assert!(dialog.error.is_some());
            assert!(h.workspace.is_empty() && h.workspace.collections.is_empty());
        });
        let source = "curl 'https://example.test/v1?q=two%20words' -H 'Authorization: Bearer synthetic' --json '{\"name\":\"导入\"}'";
        let pasted = format!("{source} --proxy http://127.0.0.1:7890 --location");
        window.update(|_, cx| {
            cx.write_to_clipboard(ClipboardItem::new_string(pasted.clone()));
        });
        window.simulate_keystrokes("ctrl-a ctrl-v");
        host.update(window, |h, cx| {
            assert_eq!(h.curl.read(cx).input.read(cx).content(), pasted);
        });
        click(window, "submit-curl-import");
        host.update(window, |h, cx| {
            assert!(!h.curl.read(cx).is_open());
            assert_eq!(h.workspace.len(), 1);
            assert_eq!(h.workspace.collections.len(), 1);
            assert_eq!(h.snapshot(cx), curl::parse(source).unwrap());
            assert_eq!(
                h.workspace.entries[0].request.versions[0].draft,
                h.snapshot(cx)
            );
            assert!(h.sending.is_none());
            assert!(h.workspace.entries[0].sent_curl.is_none());
            h.workspace.collections[0].add_child("", "Folder").unwrap();
            h.workspace.collections[0].defaults.insert(
                "Folder".into(),
                model::DirectoryDefaults {
                    auth_profiles: vec![],
                    sections: [model::DefaultSection::Auth].into_iter().collect(),
                    draft: Draft {
                        auth: true,
                        token: "{{inherited_token}}".into(),
                        ..Draft::default()
                    },
                },
            );
            h.current_directory = "Folder".into();
        });
        // Discover and execute the importer through the actual command palette.
        window.update(|window, cx| host.update(cx, |h, cx| h.open_commands(window, cx)));
        host.update(window, |h, cx| {
            h.commands
                .update(cx, |palette, cx| palette.set_query("curl", cx))
        });
        window.simulate_keystrokes("enter");
        assert!(window.debug_bounds("curl-import-dialog").is_some());
        window.simulate_keystrokes("escape");
        host.update(window, |h, cx| assert!(!h.curl.read(cx).is_open()));
        window.update(|window, cx| host.update(cx, |h, cx| h.open_commands(window, cx)));
        host.update(window, |h, cx| {
            h.commands
                .update(cx, |palette, cx| palette.set_query("导入", cx))
        });
        window.simulate_keystrokes("enter");
        let second = "curl https://example.test/token --data-urlencode 'name=张 三' --data-urlencode 'name=a+b'";
        host.update(window, |h, cx| {
            let input = h.curl.read(cx).input.clone();
            input.update(cx, |e, cx| e.set_content(second, cx))
        });
        click(window, "submit-curl-import");
        let (old, new) = host.update(window, |h, cx| {
            assert_eq!(h.workspace.entries[1].request.group, "Folder");
            assert_eq!(h.snapshot(cx), curl::parse(second).unwrap());
            assert!(!h.snapshot(cx).auth);
            assert_eq!(h.config, 3);
            assert_eq!(h.selected_environment(cx), 0);
            let mut old_request =
                PreparedRequest::new(&h.snapshot(cx), &EnvironmentVariables::default().values())
                    .unwrap();
            old_request
                .apply_plugin_headers(
                    &serde_json::json!({"setHeaders":{"X-Signature":"signature-before-edit"}}),
                    &std::collections::BTreeSet::from(["request.header.x-signature".into()]),
                )
                .unwrap();
            let old = old_request.to_curl().unwrap();
            let new = PreparedRequest::new(
                &Draft {
                    url: "https://example.test/newer".into(),
                    ..Draft::default()
                },
                &EnvironmentVariables::default().values(),
            )
            .unwrap()
            .to_curl()
            .unwrap();
            for (i, curl) in [new.clone(), old.clone()].into_iter().enumerate() {
                let mut record = h.workspace.entries[1].request.versions[0].clone();
                record.id = model::new_id();
                record.label = "200 OK".into();
                record.exchange = Some(model::Exchange {
                    websocket_connected: false,
                    websocket_events: vec![],
                    curl: Some(curl),
                    response: Some(HttpResponse {
                        status: 200,
                        text: format!("response-{i}"),
                        bytes: 10,
                        headers: vec![],
                        json: None,
                    }),
                    error: None,
                    preview: Some(format!("request-{i}")),
                    traces: vec![],
                });
                h.workspace.entries[1].request.history.push(record);
            }
            h.workspace.entries[1].sent_curl = Some(new.clone());
            h.activity = 1;
            h.show_activity = true;
            h.workspace.storage_dirty = true;
            cx.notify();
            (old, new)
        });
        click(window, "export-response-curl");
        assert_eq!(window.read_from_clipboard().unwrap().text().unwrap(), new);
        click(window, "history-record-1");
        host.update(window, |h, cx| {
            h.endpoint.update(cx, |field, cx| {
                field.set_text("https://example.test/edited-after-send", cx)
            })
        });
        click(window, "export-response-curl");
        assert_eq!(window.read_from_clipboard().unwrap().text().unwrap(), old);
        host.update(window, |h, cx| h.persist(cx));
        let stored = storage::Store::open(&path).unwrap().load().unwrap();
        assert_eq!(stored.curls[1].as_deref(), Some(old.as_str()));
        assert_eq!(
            stored.requests[1].history[1]
                .exchange
                .as_ref()
                .unwrap()
                .curl
                .as_deref(),
            Some(old.as_str())
        );
        assert_eq!(stored.requests[0].draft, curl::parse(source).unwrap());
        assert_eq!(
            stored.requests[1].draft.url,
            "https://example.test/edited-after-send"
        );
        host.update(window, |h, cx| h.choose(0, cx));
        host.update(window, |h, _| {
            assert!(h.workspace.entries[0].sent_curl.is_none())
        });
        host.update(window, |h, cx| h.choose(1, cx));
        click(window, "export-response-curl");
        assert_eq!(window.read_from_clipboard().unwrap().text().unwrap(), old);
    }
}
