use super::*;

impl Render for FilePreview {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        #[cfg(all(feature = "webview", any(target_os = "macos", target_os = "windows")))]
        {
            if self.markdown_preview
                && self.browser.is_none()
                && let Some(html) = &self.html
            {
                self.browser = Some(crate::components::WebView::interactive_html_entity(html, window, cx));
            }
            self.set_active(true, cx);
        }
        let _ = window;
        self.sync_breadcrumb_path(cx);
        let theme = crate::theme::resolve_theme(self.theme, cx);
        let p = theme.palette();
        let mut body = div().flex_1().min_h_0().min_w_0().w_full();
        body = match &self.page {
            #[cfg(target_os = "macos")]
            Page::Photo(view) => body.flex().child(view.clone()),
            #[cfg(target_os = "macos")]
            Page::Pdf(view) => body.flex().child(view.clone()),
            Page::Image(image) => body.flex().p_4().child(
                gpui::img(image.clone())
                    .size_full()
                    .object_fit(gpui::ObjectFit::Contain),
            ),
            #[cfg(feature = "markdown")]
            Page::File(_) if self.markdown_preview && self.markdown.is_some() => {
                body.flex().child(self.markdown.as_ref().unwrap().clone())
            }
            Page::File(Some(editor)) if !self.markdown_preview || !self.markdown_available => {
                body.flex().child(editor.clone())
            }
            Page::Loading | Page::File(_) => body.child(
                div()
                    .p_4()
                    .debug_selector(|| "file-preview-loading-skeleton".into())
                    .child(
                        Skeleton::new("file-preview-loading")
                            .lines(12)
                            .height(12.)
                            .gap(14.)
                            .theme(theme),
                    ),
            ),
            Page::Fallback(view) => body.flex().child(view.clone()),
            Page::Error(message) => body.child(
                div()
                    .p_4()
                    .text_color(rgb(p.text_muted))
                    .child(message.clone()),
            ),
            Page::Directory(entries) => {
                let list = if self.expanded {
                    self.navigation_tree(entries, cx)
                } else {
                    self.directory_list(entries, &self.scroll, cx)
                };
                body.child(list)
            }
        };
        #[cfg(all(feature = "webview", any(target_os = "macos", target_os = "windows")))]
        if self.markdown_preview
            && let Some(browser) = &self.browser
        {
            body = match browser {
                Ok(browser) => div().flex_1().min_h_0().min_w_0().child(browser.clone()),
                Err(error) => div()
                    .flex_1()
                    .p_4()
                    .child(format!("HTML 预览失败：{error}")),
            };
        }
        if self.loading_path.is_some() {
            body = body.relative().child(div().absolute().inset_0().occlude());
        }
        div()
            .relative()
            .size_full()
            .min_w_0()
            .min_h_0()
            .flex()
            .flex_col()
            .bg(rgb(p.panel))
            .text_color(rgb(p.text))
            .when(!self.content_only, |root| {
                root.child(
                    div()
                        .debug_selector(|| "file-preview-header".into())
                        .flex()
                        .items_center()
                        .gap_2()
                        .px_3()
                        .py_2()
                        .border_b_1()
                        .border_color(rgb(p.border))
                        .when(!self.standalone, |row| {
                            row.child(self.breadcrumb.clone())
                        })
                        .when(self.standalone, |row| {
                            row.child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_ellipsis()
                                    .text_size(px(12.))
                                    .child(if matches!(self.page, Page::Directory(_)) {
                                        "项目文件".to_owned()
                                    } else {
                                        let path =
                                            self.loading_path.as_deref().unwrap_or(&self.path);
                                        std::path::Path::new(path)
                                            .file_name()
                                            .map(|name| name.to_string_lossy().into_owned())
                                            .unwrap_or_default()
                                    }),
                            )
                        })
                        .children(self.header_accessory.clone())
                        .child(self.document_controls(cx))
                        .when(!self.standalone, |row| {
                            row.child(
                                IconButton::new(
                                    if self.expanded {
                                        Icon::Collapse
                                    } else {
                                        Icon::Expand
                                    },
                                    if self.expanded {
                                        "恢复侧栏预览"
                                    } else {
                                        "展开预览"
                                    },
                                )
                                .plain()
                                .theme(theme)
                                .render()
                                .debug_selector(|| "file-preview-expand".into())
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        cx.emit(FilePreviewEvent::ExpandedChanged(!this.expanded));
                                    },
                                )),
                            )
                        })
                        .when(!self.standalone, |row| {
                            row.child(
                                IconButton::new(Icon::Close, "关闭预览")
                                    .plain()
                                    .theme(theme)
                                    .render()
                                    .on_click(cx.listener(|_, _, _, cx| {
                                        cx.emit(FilePreviewEvent::CloseRequested)
                                    })),
                            )
                        }),
                )
            })
            .child({
                let mut content = div().flex_1().min_h_0().min_w_0().flex();
                if self.expanded && !self.content_only && !matches!(self.page, Page::Directory(_)) {
                    if let Some((path, entries)) = &self.navigation {
                        content = content.child(
                            div()
                                .id("file-preview-navigation")
                                .debug_selector(|| "file-preview-navigation".into())
                                .w(px(260.))
                                .max_w(gpui::relative(0.4))
                                .h_full()
                                .flex_shrink_0()
                                .min_h_0()
                                .flex()
                                .flex_col()
                                .border_r_1()
                                .border_color(rgb(p.border))
                                .child(div().px_4().py_2().text_size(px(12.)).truncate().child(
                                    if self.standalone {
                                        "项目文件".to_owned()
                                    } else {
                                        display_path(path)
                                    },
                                ))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_h_0()
                                        .child(self.navigation_tree(entries, cx)),
                                ),
                        );
                    }
                }
                content.child(
                    div()
                        .flex_1()
                        .w(px(0.))
                        .min_w_0()
                        .min_h_0()
                        .flex()
                        .child(body),
                )
            })
            .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, window, cx| {
                let primary =
                    event.keystroke.modifiers.platform || event.keystroke.modifiers.control;
                if this.editable
                    && primary
                    && event.keystroke.key.eq_ignore_ascii_case("s")
                {
                    this.request_save(cx);
                    cx.stop_propagation();
                } else if primary
                    && !event.keystroke.modifiers.shift
                    && !event.keystroke.modifiers.alt
                    && event.keystroke.key.eq_ignore_ascii_case("f")
                {
                    this.open_search_and_replace(false, window, cx);
                    cx.stop_propagation();
                } else if this.editable
                    && primary
                    && !event.keystroke.modifiers.shift
                    && !event.keystroke.modifiers.alt
                    && event.keystroke.key.eq_ignore_ascii_case("h")
                {
                    this.open_search_and_replace(true, window, cx);
                    cx.stop_propagation();
                }
            }))
            .children(self.tree_context_menu(window, cx))
            .when(
                self.content_only
                    && (self.search_open || self.search_closing)
                    && !self.markdown_preview
                    && matches!(self.page, Page::File(_)),
                |root| {
                    use gpui::AnimationExt as _;
                    let leaving = !self.search_open && self.search_closing;
                    let show_replace = self.editable
                        && if leaving {
                            self.search_closing_had_replace
                        } else {
                            self.replace_open || self.replace_closing
                        };
                    let replace_leaving = !self.replace_open && self.replace_closing;
                    let replace_anim_rev = self.replace_anim_rev;
                    let search_anim_rev = self.search_anim_rev;
                    let capsule = div()
                        .absolute()
                        .top(px(8.))
                        .right(px(12.))
                        .when(!leaving, |el| {
                            el.debug_selector(|| "file-preview-search-capsule".into())
                                .occlude()
                        })
                        .when(leaving, |el| {
                            el.debug_selector(|| "file-preview-search-capsule-closing".into())
                        })
                        .flex()
                        .flex_col()
                        .px_3()
                        .py_1()
                        .rounded(px(12.))
                        .border_1()
                        .border_color(rgb(p.border))
                        .bg(rgb(p.panel))
                        .shadow_md()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_1()
                                .child(self.search_controls(cx))
                                .child(
                                    IconButton::new(Icon::Close, "关闭搜索")
                                        .plain()
                                        .theme(theme)
                                        .render()
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.close_search(Some(window), cx);
                                        })),
                                ),
                        )
                        .when(show_replace && leaving, |capsule| {
                            capsule.child(div().pt_1().child(self.replace_controls(cx)))
                        })
                        .when(show_replace && !leaving, |capsule| {
                            let row = div()
                                .overflow_hidden()
                                .child(div().pt_1().child(self.replace_controls(cx)))
                                .with_animation(
                                    (
                                        if replace_leaving {
                                            "file-preview-replace-leave"
                                        } else {
                                            "file-preview-replace-enter"
                                        },
                                        replace_anim_rev,
                                    ),
                                    gpui::Animation::new(if replace_leaving {
                                        Self::REPLACE_LEAVE_DURATION
                                    } else {
                                        Self::REPLACE_ENTER_DURATION
                                    })
                                    .with_easing(gpui::ease_out_quint()),
                                    move |el, t| {
                                        let factor = if replace_leaving { 1. - t } else { t };
                                        el.h(px(Self::REPLACE_ROW_HEIGHT * factor)).opacity(factor)
                                    },
                                );
                            capsule.child(row)
                        })
                        .with_animation(
                            (
                                if leaving {
                                    "file-preview-search-capsule-leave"
                                } else {
                                    "file-preview-search-capsule-enter"
                                },
                                search_anim_rev,
                            ),
                            gpui::Animation::new(if leaving {
                                Self::SEARCH_LEAVE_DURATION
                            } else {
                                Self::SEARCH_ENTER_DURATION
                            })
                            .with_easing(gpui::ease_out_quint()),
                            move |el, t| {
                                let factor = if leaving { 1. - t } else { t };
                                el.top(px(8. - 10. * (1. - factor))).opacity(factor)
                            },
                        );
                    root.child(capsule)
                },
            )
    }
}
