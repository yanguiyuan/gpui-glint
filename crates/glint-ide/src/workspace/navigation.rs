//! Quick navigation overlays for `ProjectFiles`: Recent Files (Ctrl+E) and File Symbol Outline (Ctrl+F12).

use super::*;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum QuickPickerMode {
    RecentFiles,
    DocumentSymbols,
}

#[derive(Clone)]
pub(super) struct QuickPickerItem {
    pub title: String,
    pub subtitle: Option<String>,
    pub badge: Option<&'static str>,
    pub path: String,
    pub line: Option<usize>,
}

pub(super) struct QuickPickerState {
    pub mode: QuickPickerMode,
    pub input: Entity<gpui_glint::components::TextEntry>,
    pub items: Vec<QuickPickerItem>,
    pub selected: usize,
}

impl ProjectFiles {
    pub(super) fn open_recent_files_picker(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.symbol_outline_task = None;
        let items: Vec<QuickPickerItem> = self
            .recent_files
            .iter()
            .map(|path| {
                let name = Path::new(path)
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or(path)
                    .to_owned();
                let rel = gpui_glint::paths::display_relative_path(path, self.root.as_deref());
                QuickPickerItem {
                    title: name,
                    subtitle: Some(rel),
                    badge: None,
                    path: path.clone(),
                    line: None,
                }
            })
            .collect();
        self.show_quick_picker(
            QuickPickerMode::RecentFiles,
            "筛选最近打开的文件…",
            items,
            window,
            cx,
        );
    }

    pub(super) fn active_file_path(&self) -> Option<String> {
        let doc = self.active.and_then(|idx| self.documents.get(idx))?;
        matches!(doc.view, DocumentView::File(_)).then(|| doc.path.clone())
    }

    pub(super) fn show_symbol_outline_panel(&self) -> bool {
        self.active_file_path().is_some()
            && (self.symbol_outline_open
                || self
                    .symbol_outline_closing_until
                    .is_some_and(|until| until > std::time::Instant::now()))
    }

    pub fn toggle_symbol_outline(&mut self, cx: &mut Context<Self>) {
        self.set_symbol_outline_open(!self.symbol_outline_open, cx);
    }

    pub fn set_symbol_outline_open(&mut self, open: bool, cx: &mut Context<Self>) {
        if self.symbol_outline_open == open {
            return;
        }
        self.symbol_outline_open = open;
        if open {
            self.symbol_outline_closing_until = None;
            self.symbol_outline_close_task = None;
            self.sync_active_symbol_outline(cx);
        } else {
            let delay = Duration::from_millis(190);
            self.symbol_outline_closing_until = Some(std::time::Instant::now() + delay);
            self.symbol_outline_close_task = Some(cx.spawn(async move |weak, cx| {
                cx.background_executor().timer(delay).await;
                let _ = weak.update(cx, |this, cx| {
                    this.symbol_outline_closing_until = None;
                    this.symbol_outline_close_task = None;
                    cx.notify();
                });
            }));
        }
        cx.notify();
    }

    pub(super) fn sync_active_symbol_outline(&mut self, cx: &mut Context<Self>) {
        let Some((path, view)) = self
            .active
            .and_then(|idx| self.documents.get(idx))
            .and_then(|doc| match &doc.view {
                DocumentView::File(view) => Some((doc.path.clone(), view.clone())),
                _ => None,
            })
        else {
            if self.symbol_outline_sync_key.take().is_some() {
                self.symbol_outline_debounce = None;
                self.symbol_outline_lsp_task = None;
                self.symbol_outline.update(cx, |v, cx| v.clear(cx));
            }
            return;
        };

        let content = view.read(cx).current_content(cx);
        let offset = view
            .read(cx)
            .cursor_offset(cx)
            .unwrap_or(0)
            .min(content.len());
        let cursor_line = content.as_bytes()[..offset]
            .iter()
            .filter(|&&b| b == b'\n')
            .count()
            + 1;
        self.symbol_outline
            .update(cx, |outline, cx| outline.set_cursor_line(cursor_line, cx));

        let same_content = self
            .symbol_outline_sync_key
            .as_ref()
            .is_some_and(|(cached_path, cached_content)| {
                cached_path == &path
                    && std::ptr::eq(cached_content.as_ptr(), content.as_ptr())
                    && cached_content.len() == content.len()
            });
        if same_content {
            return;
        }

        let path_changed = self
            .symbol_outline_sync_key
            .as_ref()
            .is_none_or(|(cached_path, _)| cached_path != &path);
        self.symbol_outline_sync_key = Some((path.clone(), content.clone()));
        self.symbol_outline_lsp_task = None;

        if path_changed {
            self.symbol_outline_debounce = None;
            let local = crate::lsp::extract_local_symbols(Path::new(&path), content.as_ref());
            let target_path = path.clone();
            self.symbol_outline.update(cx, |outline, cx| {
                outline.set_symbols(Some(target_path), local, false, cx);
            });
            self.request_symbol_outline_lsp_upgrade(path, content, cx);
        } else {
            let target_path = path;
            self.symbol_outline_debounce = Some(cx.spawn(async move |weak, cx| {
                cx.background_executor()
                    .timer(Duration::from_millis(250))
                    .await;
                let _ = weak.update(cx, |this, cx| {
                    let local =
                        crate::lsp::extract_local_symbols(Path::new(&target_path), content.as_ref());
                    let p = target_path.clone();
                    this.symbol_outline.update(cx, |outline, cx| {
                        outline.set_symbols(Some(p), local, false, cx);
                    });
                    this.request_symbol_outline_lsp_upgrade(target_path, content, cx);
                    this.symbol_outline_debounce = None;
                });
            }));
        }
    }

    fn request_symbol_outline_lsp_upgrade(
        &mut self,
        path: String,
        source: SharedString,
        cx: &mut Context<Self>,
    ) {
        if !crate::settings::active_feature_toggles(cx).lsp_enabled
            || !self
                .root()
                .is_some_and(|root| !ssh_project::is_remote(root))
        {
            return;
        }
        let Some(server) = self.tools.server(Path::new(&path)) else {
            return;
        };
        let Ok(session) = self.definitions(server, Path::new(&path)) else {
            return;
        };
        let Ok(job) = session.document_symbols(path.clone(), source) else {
            return;
        };
        self.symbol_outline_lsp_task = Some(cx.spawn(async move |weak, cx| {
            if let Ok(symbols) = job.result().await
                && !symbols.is_empty()
            {
                let _ = weak.update(cx, |this, cx| {
                    if this.active_file_path().as_deref() != Some(path.as_str()) {
                        return;
                    }
                    this.symbol_outline.update(cx, |outline, cx| {
                        outline.set_symbols(Some(path), symbols, true, cx);
                    });
                    this.symbol_outline_lsp_task = None;
                    cx.notify();
                });
            }
        }));
    }

    pub(super) fn open_symbol_outline_picker(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.symbol_outline_task = None;
        let Some(index) = self.active else {
            return;
        };
        let document = &self.documents[index];
        let DocumentView::File(view) = &document.view else {
            return;
        };
        let path = document.path.clone();
        let (is_loading, live) = {
            let preview = view.read(cx);
            (preview.is_loading(), preview.current_content(cx))
        };
        let allow_local_disk_fallback = self
            .root()
            .is_none_or(|root| !ssh_project::is_remote(root));
        let source = resolve_symbol_picker_source(
            is_loading,
            live.as_ref(),
            &path,
            allow_local_disk_fallback,
        );
        let local_items = crate::lsp::extract_local_symbols(Path::new(&path), &source)
            .into_iter()
            .map(|sym| QuickPickerItem {
                title: sym.name,
                subtitle: sym.detail.or_else(|| Some(format!("第 {} 行", sym.line))),
                badge: Some(sym.kind),
                path: path.clone(),
                line: Some(sym.line),
            })
            .collect::<Vec<_>>();
        self.show_quick_picker(
            QuickPickerMode::DocumentSymbols,
            "筛选当前文件符号 (函数 / 类型 / 标题)…",
            local_items,
            window,
            cx,
        );
        // Upgrade asynchronously with LSP document symbols when LSP is enabled and available.
        if crate::settings::active_feature_toggles(cx).lsp_enabled
            && self
                .root()
                .is_some_and(|root| !ssh_project::is_remote(root))
            && let Some(server) = self.tools.server(Path::new(&path))
            && let Ok(session) = self.definitions(server, Path::new(&path))
            && let Ok(job) = session.document_symbols(path.clone(), source.into())
        {
            let target_path = path;
            self.symbol_outline_task = Some(cx.spawn(async move |weak, cx| {
                if let Ok(symbols) = job.result().await
                    && !symbols.is_empty()
                {
                    let _ = weak.update(cx, |this, cx| {
                        let Some(picker) = this.quick_picker.as_mut() else {
                            return;
                        };
                        if picker.mode != QuickPickerMode::DocumentSymbols {
                            return;
                        }
                        picker.items = symbols
                            .into_iter()
                            .map(|sym| QuickPickerItem {
                                title: sym.name,
                                subtitle: sym
                                    .detail
                                    .or_else(|| Some(format!("第 {} 行", sym.line))),
                                badge: Some(sym.kind),
                                path: target_path.clone(),
                                line: Some(sym.line),
                            })
                            .collect();
                        picker.selected = 0;
                        cx.notify();
                    });
                }
            }));
        }
    }

    fn show_quick_picker(
        &mut self,
        mode: QuickPickerMode,
        placeholder: &'static str,
        items: Vec<QuickPickerItem>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let input = cx.new(|cx| {
            gpui_glint::components::TextEntry::new(cx, placeholder, "").font_size(13.)
        });
        cx.observe(&input, |this, _, cx| {
            if let Some(picker) = this.quick_picker.as_mut() {
                picker.selected = 0;
                cx.notify();
            }
        })
        .detach();
        window.focus(&input.focus_handle(cx), cx);
        self.quick_picker = Some(QuickPickerState {
            mode,
            input,
            items,
            selected: 0,
        });
        cx.notify();
    }

    fn filtered_quick_picker_items(&self, cx: &App) -> Vec<QuickPickerItem> {
        let Some(picker) = self.quick_picker.as_ref() else {
            return Vec::new();
        };
        let query = picker.input.read(cx).value().trim().to_ascii_lowercase();
        if query.is_empty() {
            return picker.items.clone();
        }
        picker
            .items
            .iter()
            .filter(|item| {
                item.title.to_ascii_lowercase().contains(&query)
                    || item
                        .subtitle
                        .as_ref()
                        .is_some_and(|s| s.to_ascii_lowercase().contains(&query))
            })
            .cloned()
            .collect()
    }

    fn confirm_quick_picker(&mut self, item: QuickPickerItem, cx: &mut Context<Self>) {
        self.quick_picker = None;
        self.symbol_outline_task = None;
        self.open_at(item.path, item.line, cx);
        cx.notify();
    }

    pub(super) fn render_quick_picker(&self, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        let picker = self.quick_picker.as_ref()?;
        let p = self.theme(cx).palette();
        let filtered = self.filtered_quick_picker_items(cx);
        let selected = picker.selected.min(filtered.len().saturating_sub(1));
        let heading = match picker.mode {
            QuickPickerMode::RecentFiles => "最近文件 (Ctrl+E)",
            QuickPickerMode::DocumentSymbols => "文件符号大纲 (Ctrl+F12)",
        };
        let empty_text = match picker.mode {
            QuickPickerMode::RecentFiles => "暂无最近打开的文件",
            QuickPickerMode::DocumentSymbols => "当前文件未解析到符号",
        };
        let list_items: Vec<gpui::AnyElement> = if filtered.is_empty() {
            vec![
                div()
                    .px_3()
                    .py_4()
                    .text_size(px(12.))
                    .text_color(rgb(p.text_muted))
                    .child(empty_text)
                    .into_any_element(),
            ]
        } else {
            filtered
                .iter()
                .take(40)
                .enumerate()
                .map(|(idx, item)| {
                    let is_sel = idx == selected;
                    let chosen = item.clone();
                    div()
                        .id(SharedString::from(format!("project-quick-picker-row-{idx}")))
                        .px_3()
                        .py_1p5()
                        .rounded(px(6.))
                        .cursor_pointer()
                        .flex()
                        .items_center()
                        .gap_2()
                        .bg(rgb(if is_sel { p.accent_tint } else { p.panel }))
                        .hover(|s| s.bg(rgb(p.surface_subtle)))
                        .when_some(item.badge, |row, badge| {
                            row.child(
                                div()
                                    .px_1p5()
                                    .py(px(1.))
                                    .rounded(px(4.))
                                    .bg(rgb(p.surface_subtle))
                                    .text_size(px(10.))
                                    .font_family("Menlo")
                                    .text_color(rgb(p.accent))
                                    .child(badge),
                            )
                        })
                        .child(
                            div()
                                .text_size(px(12.5))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(rgb(p.text))
                                .child(item.title.clone()),
                        )
                        .when_some(item.subtitle.clone(), |row, sub| {
                            row.child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(px(11.))
                                    .text_color(rgb(p.text_muted))
                                    .child(sub),
                            )
                        })
                        .when_some(item.line, |row, line| {
                            row.child(
                                div()
                                    .flex_shrink_0()
                                    .text_size(px(10.5))
                                    .text_color(rgb(p.text_muted))
                                    .child(format!("L{line}")),
                            )
                        })
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.confirm_quick_picker(chosen.clone(), cx);
                        }))
                        .into_any_element()
                })
                .collect()
        };

        Some(
            div()
                .id("project-quick-picker-backdrop")
                .absolute()
                .inset_0()
                .occlude()
                .bg(gpui::rgba(0x00000033))
                .flex()
                .justify_center()
                .pt(px(56.))
                .on_mouse_down(
                    gpui::MouseButton::Left,
                    cx.listener(|this, _, _, cx| {
                        this.quick_picker = None;
                        this.symbol_outline_task = None;
                        cx.notify();
                    }),
                )
                .child(
                    div()
                        .id("project-quick-picker-modal")
                        .w(px(520.))
                        .max_h(px(420.))
                        .rounded(px(12.))
                        .border_1()
                        .border_color(rgb(p.border))
                        .bg(rgb(p.panel))
                        .shadow_lg()
                        .flex()
                        .flex_col()
                        .overflow_hidden()
                        .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| {
                            cx.stop_propagation();
                        })
                        .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, _, cx| {
                            let key = event.keystroke.key.as_str();
                            if key == "escape" {
                                this.quick_picker = None;
                                this.symbol_outline_task = None;
                                cx.stop_propagation();
                                cx.notify();
                                return;
                            }
                            let filtered = this.filtered_quick_picker_items(cx);
                            if filtered.is_empty() {
                                return;
                            }
                            let Some(picker) = this.quick_picker.as_mut() else {
                                return;
                            };
                            match key {
                                "down" => {
                                    picker.selected = (picker.selected + 1) % filtered.len();
                                    cx.stop_propagation();
                                    cx.notify();
                                }
                                "up" => {
                                    picker.selected = if picker.selected == 0 {
                                        filtered.len() - 1
                                    } else {
                                        picker.selected - 1
                                    };
                                    cx.stop_propagation();
                                    cx.notify();
                                }
                                "enter" => {
                                    let idx = picker.selected.min(filtered.len() - 1);
                                    let chosen = filtered[idx].clone();
                                    this.confirm_quick_picker(chosen, cx);
                                    cx.stop_propagation();
                                }
                                _ => {}
                            }
                        }))
                        .child(
                            div()
                                .px_3()
                                .pt_2p5()
                                .pb_2()
                                .border_b_1()
                                .border_color(rgb(p.border))
                                .flex()
                                .flex_col()
                                .gap_1p5()
                                .child(
                                    div()
                                        .text_size(px(11.))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(rgb(p.text_muted))
                                        .child(heading),
                                )
                                .child(div().h(px(30.)).child(picker.input.clone())),
                        )
                        .child(
                            div()
                                .id("project-quick-picker-list")
                                .flex_1()
                                .min_h_0()
                                .overflow_y_scroll()
                                .p_1p5()
                                .flex()
                                .flex_col()
                                .gap(px(2.))
                                .children(list_items),
                        ),
                )
                .into_any_element(),
        )
    }
}

fn resolve_symbol_picker_source(
    is_loading: bool,
    live_content: &str,
    path: &str,
    allow_local_disk_fallback: bool,
) -> String {
    if is_loading && allow_local_disk_fallback {
        std::fs::read_to_string(path).unwrap_or_default()
    } else {
        live_content.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::resolve_symbol_picker_source;

    #[test]
    fn resolve_symbol_picker_source_respects_loading_state() {
        let unique = format!(
            "glint-ide-nav-symbol-test-{}-{}.rs",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        );
        let path = std::env::temp_dir().join(unique);
        std::fs::write(&path, "fn stale() {}\n").expect("write temp file");
        let path_str = path.to_string_lossy().into_owned();

        // Loaded buffer that the user cleared without saving must stay empty.
        assert_eq!(
            resolve_symbol_picker_source(false, "", &path_str, true),
            ""
        );
        // Still-loading local buffer may fall back to disk.
        assert_eq!(
            resolve_symbol_picker_source(true, "", &path_str, true),
            "fn stale() {}\n"
        );
        // Remote loading buffer must not attempt local disk fallback.
        assert_eq!(
            resolve_symbol_picker_source(true, "", &path_str, false),
            ""
        );

        let _ = std::fs::remove_file(&path);
    }
}
