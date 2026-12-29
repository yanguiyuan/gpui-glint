//! Rendering helpers for [`CommitTabView`].

use super::*;

impl CommitTabView {
    pub(super) fn render_header(&self, cx: &mut Context<Self>) -> gpui::Div {
        let t = gpui_glint::theme::active_theme(cx).tokens();
        let short_hash = self.short_hash();
        let full_hash = self.commit.clone();
        let copied = self.copied_hash;
        let subject = self
            .subject()
            .map(str::to_owned)
            .unwrap_or_else(|| format!("正在加载提交 {short_hash}…"));
        let author_meta = self
            .details
            .as_ref()
            .map(|d| format!("{} · {}", d.author, format_commit_date(&d.authored_at)));
        let total_files = self.files.len();
        let total_adds: usize = self.files.iter().filter_map(|f| f.additions).sum();
        let total_dels: usize = self.files.iter().filter_map(|f| f.deletions).sum();
        let all_collapsed = !self.files.is_empty() && self.files.iter().all(|f| f.collapsed);
        let soft_wrap = self.soft_wrap;
        let is_split = self.diff_style != DiffStyle::Classic;

        div()
            .debug_selector(|| "project-commit-tab-header".into())
            .min_h(px(38.))
            .flex_shrink_0()
            .px_3()
            .py_1p5()
            .flex()
            .items_center()
            .gap_2()
            .bg(rgb(t.panel))
            .border_b_1()
            .border_color(rgb(t.border))
            .child(
                Tooltip::new(
                    div()
                        .id("commit-tab-copy-hash")
                        .px_1p5()
                        .py(px(2.))
                        .rounded(px(4.))
                        .flex()
                        .items_center()
                        .gap_1()
                        .flex_shrink_0()
                        .cursor_pointer()
                        .bg(rgb(t.accent_tint))
                        .text_color(rgb(t.accent))
                        .font_family(gpui_glint::code_font::family())
                        .text_size(px(11.))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.write_to_clipboard(gpui::ClipboardItem::new_string(
                                full_hash.clone(),
                            ));
                            this.copied_hash = true;
                            cx.notify();
                        }))
                        .child(if copied {
                            Icon::CheckCircle.render(11.).text_color(rgb(t.accent))
                        } else {
                            Icon::GitBranch.render(11.).text_color(rgb(t.accent))
                        })
                        .child(short_hash),
                    if copied {
                        "已复制完整提交哈希"
                    } else {
                        "点击复制完整提交哈希"
                    },
                )
                .theme(gpui_glint::theme::active_theme(cx))
                .render(cx),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_size(px(12.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(t.text))
                            .child(subject),
                    )
                    .when_some(author_meta, |row, meta| {
                        row.child(
                            div()
                                .flex_shrink_0()
                                .text_size(px(11.))
                                .text_color(rgb(t.text_muted))
                                .child(meta),
                        )
                    }),
            )
            .when(self.details.is_some(), |bar| {
                bar.child(
                    div()
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .gap_1p5()
                        .text_size(px(11.))
                        .font_family(gpui_glint::code_font::family())
                        .child(
                            div()
                                .text_color(rgb(t.text_muted))
                                .child(format!("{total_files} 个文件")),
                        )
                        .when(total_adds > 0, |s| {
                            s.child(div().text_color(rgb(t.success)).child(format!("+{total_adds}")))
                        })
                        .when(total_dels > 0, |s| {
                            s.child(div().text_color(rgb(t.danger)).child(format!("−{total_dels}")))
                        }),
                )
            })
            .child(
                div()
                    .id("commit-tab-style-toggle")
                    .h(px(22.))
                    .px(px(8.))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .rounded(px(11.))
                    .border_1()
                    .border_color(rgb(t.border))
                    .text_size(px(11.))
                    .text_color(rgb(t.text_muted))
                    .cursor_pointer()
                    .hover(|s| s.text_color(rgb(t.accent)).border_color(rgb(t.accent)))
                    .child(if is_split { "分栏" } else { "单栏" })
                    .on_click(cx.listener(|this, _, _, cx| {
                        let next = if this.diff_style == DiffStyle::Classic {
                            DiffStyle::Bridge
                        } else {
                            DiffStyle::Classic
                        };
                        this.set_diff_style(next, cx);
                        cx.emit(CommitTabEvent::DiffStyleChanged(next));
                    })),
            )
            .child(
                div()
                    .id("commit-tab-wrap-toggle")
                    .h(px(22.))
                    .px(px(8.))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .rounded(px(11.))
                    .border_1()
                    .border_color(rgb(if soft_wrap { t.accent } else { t.border }))
                    .text_size(px(11.))
                    .text_color(rgb(if soft_wrap { t.accent } else { t.text_muted }))
                    .cursor_pointer()
                    .hover(|s| s.text_color(rgb(t.accent)))
                    .child("折行")
                    .on_click(cx.listener(|this, _, _, cx| {
                        let next = !this.soft_wrap;
                        this.set_soft_wrap(next, cx);
                        cx.emit(CommitTabEvent::SoftWrapChanged(next));
                    })),
            )
            .when(!self.files.is_empty(), |bar| {
                bar.child(
                    div()
                        .id("commit-tab-toggle-all")
                        .debug_selector(|| "commit-tab-toggle-all".into())
                        .h(px(22.))
                        .px(px(8.))
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .rounded(px(5.))
                        .cursor_pointer()
                        .text_size(px(11.))
                        .text_color(rgb(t.text_muted))
                        .hover(|s| s.bg(rgb(t.surface_subtle)).text_color(rgb(t.text)))
                        .child(if all_collapsed {
                            "全部展开"
                        } else {
                            "全部折叠"
                        })
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.set_all_collapsed(!all_collapsed, cx);
                        })),
                )
            })
    }

    fn render_file_card(
        &self,
        file_idx: usize,
        item: &CommitFileItem,
        cx: &mut Context<Self>,
    ) -> RoundedCard {
        let t = gpui_glint::theme::active_theme(cx).tokens();
        let collapsed = item.collapsed;
        let file_name = Path::new(&item.path)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(&item.path);
        let file_icon = Icon::for_file_name(file_name);
        let status_color = item.status.map(|s| s.color(gpui_glint::theme::active_theme(cx)));
        let file_color = status_color.or_else(|| Icon::color_for_file_name(file_name));
        let open_diff_commit = self.commit.clone();
        let open_diff_path = item.path.clone();
        let open_source_path = item.path.clone();
        let binary = item.additions.is_none() && item.deletions.is_none();

        let file_header = div()
            .id(("commit-tab-file-header", file_idx))
            .debug_selector(move || format!("commit-tab-file-header-{file_idx}"))
            .h(px(34.))
            .px_3()
            .flex()
            .items_center()
            .gap_2()
            .cursor_pointer()
            .bg(rgb(t.panel))
            .when(!collapsed, |h| {
                h.border_b_1().border_color(rgb(t.border_subtle))
            })
            .hover(|s| s.bg(rgb(t.surface_subtle)))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.toggle_file(file_idx, cx);
            }))
            .child(
                if collapsed {
                    Icon::ChevronRight.render(13.)
                } else {
                    Icon::ChevronDown.render(13.)
                }
                .text_color(rgb(t.text_muted)),
            )
            .child(
                file_icon
                    .render(13.5)
                    .text_color(rgb(file_color.unwrap_or(t.text_muted))),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .font_family(gpui_glint::code_font::family())
                    .text_size(px(11.5))
                    .text_color(rgb(status_color.unwrap_or(t.text)))
                    .child(item.path.clone()),
            )
            .when_some(item.status, |row, status| {
                row.child(
                    div()
                        .flex_shrink_0()
                        .w(px(12.))
                        .text_align(gpui::TextAlign::Center)
                        .font_family(gpui_glint::code_font::family())
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_size(px(10.5))
                        .text_color(rgb(status.color(gpui_glint::theme::active_theme(cx))))
                        .child(status.short_label()),
                )
            })
            .child(
                div()
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .gap_1()
                    .font_family(gpui_glint::code_font::family())
                    .text_size(px(11.))
                    .when(binary, |s| {
                        s.child(div().text_color(rgb(t.text_muted)).child("二进制"))
                    })
                    .when_some(item.additions.filter(|&n| n > 0), |s, adds| {
                        s.child(div().text_color(rgb(t.success)).child(format!("+{adds}")))
                    })
                    .when_some(item.deletions.filter(|&n| n > 0), |s, dels| {
                        s.child(div().text_color(rgb(t.danger)).child(format!("−{dels}")))
                    }),
            )
            .child(
                div()
                    .id(("commit-tab-open-single-diff", file_idx))
                    .px_1p5()
                    .py(px(2.))
                    .rounded(px(4.))
                    .flex_shrink_0()
                    .cursor_pointer()
                    .text_size(px(10.5))
                    .text_color(rgb(t.text_muted))
                    .hover(|s| s.bg(rgb(t.surface_hover)).text_color(rgb(t.accent)))
                    .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| {
                        cx.stop_propagation();
                    })
                    .on_click(cx.listener(move |_, _, _, cx| {
                        cx.stop_propagation();
                        cx.emit(CommitTabEvent::OpenSingleFileDiff {
                            commit: open_diff_commit.clone(),
                            path: open_diff_path.clone(),
                        });
                    }))
                    .child("独立对比"),
            )
            .child(
                div()
                    .id(("commit-tab-open-source", file_idx))
                    .px_1p5()
                    .py(px(2.))
                    .rounded(px(4.))
                    .flex_shrink_0()
                    .cursor_pointer()
                    .text_size(px(10.5))
                    .text_color(rgb(t.text_muted))
                    .hover(|s| s.bg(rgb(t.surface_hover)).text_color(rgb(t.accent)))
                    .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| {
                        cx.stop_propagation();
                    })
                    .on_click(cx.listener(move |_, _, _, cx| {
                        cx.stop_propagation();
                        cx.emit(CommitTabEvent::OpenSourceFile {
                            path: open_source_path.clone(),
                        });
                    }))
                    .child("打开文件"),
            );

        let mut card = RoundedCard::new()
            .theme(gpui_glint::theme::active_theme(cx))
            .radius(8.)
            .bg(t.surface)
            .outer_bg(t.surface)
            .border_color(t.border)
            .child(file_header);

        if !collapsed {
            if let Some(diff_card) = item.diff.card.clone() {
                card = card.child(diff_card);
            } else if let Some(fallback) = item.diff.fallback.clone() {
                card = card.child(fallback);
            } else if let Some(error) = item.diff.error.clone() {
                card = card.child(
                    div()
                        .p_3()
                        .text_size(px(12.))
                        .text_color(rgb(t.danger))
                        .child(error),
                );
            } else {
                card = card.child(
                    div().p_3().child(
                        Skeleton::new(("commit-tab-file-loading", file_idx))
                            .lines(4)
                            .height(11.)
                            .gap(10.)
                            .theme(gpui_glint::theme::active_theme(cx)),
                    ),
                );
            }
        }

        card
    }

    pub(super) fn render_body(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let t = gpui_glint::theme::active_theme(cx).tokens();
        if let Some(err) = &self.error {
            return div()
                .flex_1()
                .min_h_0()
                .p_4()
                .text_size(px(12.))
                .text_color(rgb(t.danger))
                .child(err.clone())
                .into_any_element();
        }
        if self.details.is_none() {
            return div()
                .flex_1()
                .min_h_0()
                .p_4()
                .child(
                    Skeleton::new("project-commit-tab-loading")
                        .lines(10)
                        .height(12.)
                        .gap(14.)
                        .theme(gpui_glint::theme::active_theme(cx)),
                )
                .into_any_element();
        }

        let commit_body = self.body();
        let is_merge = self.details.as_ref().is_some_and(|d| d.parents.len() > 1);
        let mut list = div()
            .id("project-commit-tab-scroll")
            .debug_selector(|| "project-commit-tab-scroll".into())
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .p_3()
            .flex()
            .flex_col()
            .gap_3();

        if let Some(body_text) = commit_body {
            let full_message = self
                .details
                .as_ref()
                .map(|d| d.message.clone())
                .unwrap_or(body_text.clone());
            let copied_message = self.copied_message;
            let body_content: gpui::AnyElement = if let Some(editor) = &self.body_editor {
                editor.clone().into_any_element()
            } else {
                div().child(body_text).into_any_element()
            };
            list = list.child(
                div()
                    .flex_shrink_0()
                    .px_3()
                    .py_2()
                    .rounded(px(8.))
                    .bg(rgb(t.panel))
                    .border_1()
                    .border_color(rgb(t.border_subtle))
                    .flex()
                    .items_start()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(px(12.))
                            .text_color(rgb(t.text_muted))
                            .child(body_content),
                    )
                    .child(
                        IconButton::new(
                            if copied_message {
                                Icon::CheckCircle
                            } else {
                                Icon::Copy
                            },
                            if copied_message {
                                "已复制提交信息"
                            } else {
                                "复制完整提交信息"
                            },
                        )
                        .theme(gpui_glint::theme::active_theme(cx))
                        .render()
                        .id("commit-tab-copy-message")
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.write_to_clipboard(gpui::ClipboardItem::new_string(
                                full_message.clone(),
                            ));
                            this.copied_message = true;
                            cx.notify();
                        })),
                    ),
            );
        }

        if is_merge {
            list = list.child(
                div()
                    .flex_shrink_0()
                    .text_size(px(11.))
                    .text_color(rgb(t.text_muted))
                    .child("合并提交：以下变更相对第一父提交"),
            );
        }

        if self.files.is_empty() {
            list = list.child(
                div()
                    .flex_shrink_0()
                    .p_4()
                    .text_size(px(12.))
                    .text_color(rgb(t.text_muted))
                    .child("该提交没有文件变更"),
            );
        }

        for (file_idx, item) in self.files.iter().enumerate() {
            list = list.child(self.render_file_card(file_idx, item, cx));
        }

        list.into_any_element()
    }
}

