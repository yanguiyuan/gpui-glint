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
        let DocumentView::File(_) = &document.view else {
            return;
        };
        let path = document.path.clone();
        let source = std::fs::read_to_string(&path).unwrap_or_default();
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
        if crate::workbench_settings::active_feature_toggles(cx).lsp_enabled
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
        let theme = self.theme;
        let input = cx.new(|cx| {
            gpui_glint::components::TextEntry::new(cx, placeholder, "")
                .font_size(13.)
                .theme(theme)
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
        let p = self.theme.palette();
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
