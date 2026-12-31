use super::{FilePreview, Page};
use crate::components::{Icon, IconButton, SegmentOption, SegmentedControl};
use gpui::{Context, Window, div, prelude::*, px, rgb};

impl FilePreview {
    pub(super) fn step_search(&mut self, previous: bool, cx: &mut Context<Self>) {
        let (Page::File(Some(editor)), Some((current, count))) = (&self.page, self.search_match)
        else {
            return;
        };
        let next = if previous {
            (current + count - 1) % count
        } else {
            (current + 1) % count
        };
        editor.update(cx, |editor, cx| editor.reveal_search_match(next, cx));
        self.search_match = Some((next, count));
        cx.notify();
    }

    /// Import a project text-search query, including when the file is still loading.
    pub fn set_document_search(
        &mut self,
        query: String,
        line: Option<usize>,
        cx: &mut Context<Self>,
    ) {
        if !query.is_empty() {
            if !self.search_open {
                self.search_open = true;
                self.search_closing = false;
                self.search_closing_had_replace = false;
                self.search_close_task = None;
                self.search_anim_rev = self.search_anim_rev.wrapping_add(1);
            }
        } else {
            self.close_search(None, cx);
        }
        self.search
            .update(cx, |search, cx| search.set_value(query.clone(), cx));
        if self.loading_path.is_some() {
            self.pending_search = Some((query, line));
            return;
        }
        if matches!(self.page, Page::File(_)) {
            self.set_rendered_preview(false, cx);
        }
        if let Page::File(Some(editor)) = &self.page {
            self.search_match = editor.update(cx, |editor, cx| {
                editor.set_search_query(query, cx);
                let count = editor.search_match_count();
                let active = editor.reveal_search_at_line(line.unwrap_or(1), cx);
                active.map(|index| (index, count))
            });
        } else {
            self.pending_search = Some((query, line));
        }
        cx.notify();
    }

    /// Controls that a document host can place beside its file tabs.
    pub fn document_controls(&self, cx: &mut Context<Self>) -> gpui::Div {
        div()
            .flex()
            .items_center()
            .gap_2()
            .when(
                self.expanded && !self.markdown_preview && matches!(self.page, Page::File(_)),
                |row| {
                    if self.content_only {
                        row.child(
                            IconButton::new(Icon::Search, "搜索文件内容")
                                .plain()
                                .theme(crate::theme::resolve_theme(self.theme, cx))
                                .render()
                                .debug_selector(|| "file-preview-search-trigger".into())
                                .on_click(cx.listener(|this, _, window, cx| {
                                    if this.search_open {
                                        this.close_search(Some(window), cx);
                                    } else {
                                        this.open_search_and_replace(false, window, cx);
                                    }
                                })),
                        )
                    } else {
                        row.child(self.search_controls(cx))
                    }
                },
            )
            .when(self.has_rendered_preview(), |row| {
                let entity = cx.entity();
                row.child(
                    SegmentedControl::new([SegmentOption::new("源码"), SegmentOption::new("预览")])
                        .selected(usize::from(self.markdown_preview))
                        .theme(crate::theme::resolve_theme(self.theme, cx))
                        .on_change(move |index, _, cx| {
                            entity.update(cx, |this, cx| {
                                this.set_rendered_preview(index == 1, cx);
                            });
                        })
                        .render(),
                )
            })
    }

    pub(super) fn replace_current(&mut self, cx: &mut Context<Self>) {
        if !self.editable {
            return;
        }
        let Page::File(Some(editor)) = &self.page else {
            return;
        };
        let replacement = self.replace.read(cx).value().to_owned();
        let replaced = editor.update(cx, |editor, cx| {
            let ok = editor.replace_active_search_match(&replacement, cx);
            let count = editor.search_match_count();
            let active = (count > 0).then_some((0, count));
            (ok, active)
        });
        if replaced.0 {
            self.search_match = replaced.1;
            cx.notify();
        }
    }

    pub(super) fn replace_all(&mut self, cx: &mut Context<Self>) {
        if !self.editable {
            return;
        }
        let Page::File(Some(editor)) = &self.page else {
            return;
        };
        let replacement = self.replace.read(cx).value().to_owned();
        let count = editor.update(cx, |editor, cx| {
            editor.replace_all_search_matches(&replacement, cx)
        });
        if count > 0 {
            self.search_match = None;
            cx.notify();
        }
    }

    pub(super) const SEARCH_ENTER_DURATION: std::time::Duration =
        std::time::Duration::from_millis(160);
    pub(super) const SEARCH_LEAVE_DURATION: std::time::Duration =
        std::time::Duration::from_millis(130);
    pub(super) const REPLACE_ENTER_DURATION: std::time::Duration =
        std::time::Duration::from_millis(150);
    pub(super) const REPLACE_LEAVE_DURATION: std::time::Duration =
        std::time::Duration::from_millis(120);
    pub(super) const REPLACE_ROW_HEIGHT: f32 = 32.;

    pub(super) fn close_search(&mut self, window: Option<&mut Window>, cx: &mut Context<Self>) {
        if !self.search_open {
            return;
        }
        let had_replace = self.editable && self.replace_open;
        self.search_open = false;
        self.replace_open = false;
        self.replace_closing = false;
        self.replace_close_task = None;
        if self.content_only {
            self.search_closing = true;
            self.search_closing_had_replace = had_replace;
            self.search_close_task = Some(cx.spawn(async move |weak, cx| {
                cx.background_executor()
                    .timer(Self::SEARCH_LEAVE_DURATION)
                    .await;
                let _ = weak.update(cx, |this, cx| {
                    this.search_closing = false;
                    this.search_closing_had_replace = false;
                    this.search_close_task = None;
                    cx.notify();
                });
            }));
        }
        if let Some(window) = window {
            window.blur();
        }
        cx.notify();
    }

    pub(super) fn set_replace_open(&mut self, open: bool, cx: &mut Context<Self>) {
        if open {
            if !self.replace_open {
                self.replace_open = true;
                self.replace_closing = false;
                self.replace_close_task = None;
                self.replace_anim_rev = self.replace_anim_rev.wrapping_add(1);
            }
        } else if self.replace_open {
            self.replace_open = false;
            if self.content_only && self.search_open {
                self.replace_closing = true;
                self.replace_close_task = Some(cx.spawn(async move |weak, cx| {
                    cx.background_executor()
                        .timer(Self::REPLACE_LEAVE_DURATION)
                        .await;
                    let _ = weak.update(cx, |this, cx| {
                        this.replace_closing = false;
                        this.replace_close_task = None;
                        cx.notify();
                    });
                }));
            }
        }
    }

    /// Open the in-file search bar (and optionally the replace row when editable).
    pub fn open_search_and_replace(
        &mut self,
        with_replace: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.markdown_preview || !matches!(self.page, Page::File(_)) {
            return;
        }
        use gpui::Focusable;
        let search_focused = self.search.focus_handle(cx).is_focused(window)
            || self.replace.focus_handle(cx).is_focused(window);
        if !search_focused
            && let Page::File(Some(editor)) = &self.page
        {
            let selected = {
                let editor = editor.read(cx);
                let range = editor.selection_range();
                let content = editor.content();
                if !range.is_empty()
                    && range.end <= content.len()
                    && content.is_char_boundary(range.start)
                    && content.is_char_boundary(range.end)
                {
                    let text = &content[range.clone()];
                    (!text.is_empty() && !text.contains('\n') && !text.contains('\r'))
                        .then(|| (text.to_owned(), range.start))
                } else {
                    None
                }
            };
            if let Some((query, offset)) = selected {
                self.search_match = editor.update(cx, |editor, cx| {
                    editor.set_search_query(query.clone(), cx);
                    let count = editor.search_match_count();
                    editor
                        .reveal_search_at_offset(offset, cx)
                        .map(|index| (index, count))
                });
                self.search
                    .update(cx, |search, cx| search.set_value(query, cx));
            }
        }
        if !self.search_open {
            self.search_open = true;
            self.search_closing = false;
            self.search_closing_had_replace = false;
            self.search_close_task = None;
            self.search_anim_rev = self.search_anim_rev.wrapping_add(1);
        }
        if with_replace && self.editable {
            self.set_replace_open(true, cx);
        }
        if with_replace && self.editable && !self.search.read(cx).value().is_empty() {
            window.focus(&self.replace.focus_handle(cx), cx);
        } else {
            window.focus(&self.search.focus_handle(cx), cx);
        }
        cx.notify();
    }

    pub(super) fn search_controls(&self, cx: &mut Context<Self>) -> gpui::Div {
        let theme = crate::theme::resolve_theme(self.theme, cx);
        let p = theme.palette();
        let status = self.search_match.map_or_else(
            || "无匹配".to_owned(),
            |(index, count)| format!("{} / {count}", index + 1),
        );
        div()
            .debug_selector(|| "file-preview-search".into())
            .flex()
            .items_center()
            .gap_1()
            .child(
                div()
                    .id("file-preview-search-input")
                    .w(px(180.))
                    .h(px(28.))
                    .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, window, cx| {
                        if event.keystroke.key == "escape" && this.content_only {
                            this.close_search(Some(window), cx);
                            cx.stop_propagation();
                        } else if event.keystroke.key == "enter" {
                            this.step_search(event.keystroke.modifiers.shift, cx);
                            cx.stop_propagation();
                        }
                    }))
                    .child(self.search.clone()),
            )
            .when(!self.search.read(cx).value().is_empty(), |row| {
                row.child(
                    div()
                        .text_size(px(10.))
                        .text_color(rgb(p.text_muted))
                        .child(status),
                )
            })
            .when(self.search_match.is_some(), |row| {
                row.children(
                    [
                        (Icon::ChevronUp, "上一个匹配", true),
                        (Icon::ChevronDown, "下一个匹配", false),
                    ]
                    .map(|(icon, label, previous)| {
                        IconButton::new(icon, label)
                            .plain()
                            .theme(theme)
                            .render()
                            .on_click(
                                cx.listener(move |this, _, _, cx| this.step_search(previous, cx)),
                            )
                    }),
                )
            })
            .when(self.editable, |row| {
                row.child(
                    div()
                        .id("file-preview-toggle-replace")
                        .px_2()
                        .py(px(3.))
                        .rounded(px(6.))
                        .cursor_pointer()
                        .text_size(px(11.))
                        .text_color(rgb(if self.replace_open { p.accent } else { p.text_muted }))
                        .hover(|s| s.bg(rgb(p.surface_subtle)))
                        .on_click(cx.listener(|this, _, window, cx| {
                            let next = !this.replace_open;
                            this.set_replace_open(next, cx);
                            if next {
                                use gpui::Focusable;
                                window.focus(&this.replace.focus_handle(cx), cx);
                            }
                            cx.notify();
                        }))
                        .child("替换"),
                )
            })
    }

    pub(super) fn replace_controls(&self, cx: &mut Context<Self>) -> gpui::Div {
        let theme = crate::theme::resolve_theme(self.theme, cx);
        let p = theme.palette();
        let has_match = self.search_match.is_some();
        div()
            .debug_selector(|| "file-preview-replace".into())
            .flex()
            .items_center()
            .gap_1()
            .child(
                div()
                    .id("file-preview-replace-input")
                    .w(px(180.))
                    .h(px(28.))
                    .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, window, cx| {
                        if event.keystroke.key == "escape" && this.content_only {
                            this.close_search(Some(window), cx);
                            cx.stop_propagation();
                        } else if event.keystroke.key == "enter" {
                            if event.keystroke.modifiers.control || event.keystroke.modifiers.platform
                            {
                                this.replace_all(cx);
                            } else {
                                this.replace_current(cx);
                            }
                            cx.stop_propagation();
                        }
                    }))
                    .child(self.replace.clone()),
            )
            .child(
                div()
                    .id("file-preview-replace-one")
                    .px_2()
                    .py(px(3.))
                    .rounded(px(6.))
                    .border_1()
                    .border_color(rgb(p.border))
                    .text_size(px(11.))
                    .text_color(rgb(if has_match { p.text } else { p.text_muted }))
                    .when(has_match, |btn| {
                        btn.cursor_pointer()
                            .hover(|s| s.bg(rgb(p.surface_subtle)))
                            .on_click(cx.listener(|this, _, _, cx| this.replace_current(cx)))
                    })
                    .child("替换"),
            )
            .child(
                div()
                    .id("file-preview-replace-all")
                    .px_2()
                    .py(px(3.))
                    .rounded(px(6.))
                    .border_1()
                    .border_color(rgb(p.border))
                    .text_size(px(11.))
                    .text_color(rgb(if has_match { p.text } else { p.text_muted }))
                    .when(has_match, |btn| {
                        btn.cursor_pointer()
                            .hover(|s| s.bg(rgb(p.surface_subtle)))
                            .on_click(cx.listener(|this, _, _, cx| this.replace_all(cx)))
                    })
                    .child("全部替换"),
            )
    }
}
