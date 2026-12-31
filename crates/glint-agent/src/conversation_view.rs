//! Conversation stream rendering: messages, outline, image previews, welcome & starter suggestions.
use super::*;

impl AgentWorkspace {
    /// One outline entry per user turn: the message index (which matches the
    /// scroll container's child index), the question preview, and the agent's
    /// reply preview shown on hover.
    pub(crate) fn outline_entries_if_changed(&self, cx: &App) -> (usize, Option<Vec<(usize, String, String)>>) {
        use std::hash::{Hash, Hasher};
        let session = self.history.active();
        let mut hasher = std::hash::DefaultHasher::new();
        for message in &session.messages {
            std::mem::discriminant(&message.role).hash(&mut hasher);
            message.text.len().hash(&mut hasher);
            if let Some(head) = message.text.as_bytes().get(..32) {
                head.hash(&mut hasher);
            }
            if let Some(tail) = message
                .text
                .as_bytes()
                .get(message.text.len().saturating_sub(32)..)
            {
                tail.hash(&mut hasher);
            }
        }
        let key = (session.id, session.messages.len(), hasher.finish());
        if let Some((cached_key, cached_len, cached_theme)) = self.outline_cache.borrow().as_ref()
            && *cached_key == key
            && *cached_theme == self.theme(cx)
        {
            return (*cached_len, None);
        }
        let mut entries = Vec::new();
        for (index, message) in session.messages.iter().enumerate() {
            if message.role != Role::User {
                continue;
            }
            let mut question = preview_line(&message.text, 40);
            if question.is_empty() {
                question = "[图片]".to_string();
            }
            let reply = session.messages[index + 1..]
                .iter()
                .find(|message| message.role == Role::Agent)
                .map(|message| preview_line(&message.text, 90))
                .unwrap_or_default();
            entries.push((index, question, reply));
        }
        let len = entries.len();
        *self.outline_cache.borrow_mut() = Some((key, len, self.theme(cx)));
        (len, Some(entries))
    }

    /// Decodes a persisted message image once, then serves the cached bitmap
    /// for subsequent frames.
    pub(crate) fn user_image(
        &self,
        key: String,
        image: &model::MessageImage,
        cx: &mut Context<Self>,
    ) -> Option<std::sync::Arc<Image>> {
        if let Some(found) = self.image_views.borrow_mut().get(&key) {
            return Some(found);
        }
        if self.image_failed.borrow().contains(&key) {
            return None;
        }
        #[cfg(test)]
        {
            let Some(format) = ImageFormat::from_mime_type(&image.media_type) else {
                self.image_failed.borrow_mut().insert(key);
                return None;
            };
            let Ok(bytes) = images::decode(image) else {
                self.image_failed.borrow_mut().insert(key);
                return None;
            };
            let decoded = std::sync::Arc::new(Image::from_bytes(format, bytes));
            images::release_previews(
                self.image_views.borrow_mut().insert(key, decoded.clone()),
                cx,
            );
            Some(decoded)
        }
        #[cfg(not(test))]
        {
            let Some(format) = ImageFormat::from_mime_type(&image.media_type) else {
                self.image_failed.borrow_mut().insert(key);
                return None;
            };
            if self.image_loading.borrow_mut().insert(key.clone()) {
                let image_copy = image.clone();
                let key_copy = key.clone();
                cx.spawn(async move |weak, cx| {
                    let decoded = cx
                        .background_executor()
                        .spawn(async move {
                            images::decode(&image_copy)
                                .ok()
                                .map(|bytes| std::sync::Arc::new(Image::from_bytes(format, bytes)))
                        })
                        .await;
                    let _ = weak.update(cx, |this, cx| {
                        this.image_loading.borrow_mut().remove(&key_copy);
                        if let Some(decoded) = decoded {
                            images::release_previews(
                                this.image_views.borrow_mut().insert(key_copy, decoded),
                                cx,
                            );
                        } else {
                            this.image_failed.borrow_mut().insert(key_copy);
                        }
                        cx.notify();
                    });
                })
                .detach();
            }
            None
        }
    }

    pub(crate) fn open_image_preview(
        &mut self,
        images: Vec<std::sync::Arc<Image>>,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.image_preview
            .update(cx, |lb, cx| lb.open(images, index, window, cx));
        cx.notify();
    }

    pub(crate) fn save_lightbox_image(
        &mut self,
        image: std::sync::Arc<Image>,
        index: usize,
        cx: &mut Context<Self>,
    ) {
        let ext = gpui_glint::components::image_format_ext(image.format);
        let default_name = format!("image-{}.{ext}", index + 1);
        let directory = self
            .history
            .active()
            .project
            .clone()
            .filter(|p| !ssh_project::is_remote(p) && p.is_dir())
            .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));
        let picker = cx.prompt_for_new_path(&directory, Some(&default_name));
        let toasts = self.git_ui.toasts.clone();
        cx.spawn(async move |_, cx| {
            let Ok(Ok(Some(dest))) = picker.await else {
                return;
            };
            let write_res = cx
                .background_executor()
                .spawn(async move { std::fs::write(&dest, &image.bytes) })
                .await;
            let _ = cx.update(|cx| {
                toasts.update(cx, |toasts, cx| {
                    let toast = match write_res {
                        Ok(()) => gpui_glint::components::Toast::new("已保存图片"),
                        Err(err) => gpui_glint::components::Toast::new("保存图片失败")
                            .description(err.to_string()),
                    };
                    toasts.push(toast, cx);
                });
            });
        })
        .detach();
    }

    pub(crate) fn welcome(&self, cx: &App) -> gpui::Div {
        let p = self.theme(cx).palette();
        div()
            .w_full()
            .flex()
            .flex_col()
            .items_center()
            .gap_2()
            .text_center()
            .child(
                div()
                    .text_size(px(28.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("一起完成下一件事。"),
            )
            .child(
                div()
                    .text_size(px(13.))
                    .text_color(rgb(p.text_muted))
                    .child("从一个问题、一项改动，或一个想法开始。"),
            )
    }

    pub(crate) fn starter_suggestions(&self, cx: &mut Context<Self>) -> gpui::Div {
        let p = self.theme(cx).palette();
        let mut welcome = div().w_full().flex().flex_wrap().justify_center().gap_3();
        for (index, (icon, title, prompt)) in [
            (
                Icon::Compass,
                "了解这个项目",
                "梳理这个项目的目录结构，说明各模块的职责。",
            ),
            (
                Icon::Code,
                "实现一个功能",
                "参考现有组件，为应用实现一个新的功能。",
            ),
            (
                Icon::Search,
                "检查代码问题",
                "检查最近的代码改动，找出潜在问题并提出修复建议。",
            ),
        ]
        .into_iter()
        .enumerate()
        {
            welcome = welcome.child(
                div()
                    .id(("suggestion", index))
                    .flex()
                    .items_center()
                    .gap_2()
                    .px_3()
                    .py_2()
                    .rounded(px(9.))
                    .border_1()
                    .border_color(rgb(p.border))
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(p.surface_subtle)))
                    .child(icon.render(17.).text_color(rgb(p.text_muted)))
                    .child(title)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.composer
                            .update(cx, |editor, cx| editor.set_value(prompt, cx));
                        this.history.active_mut().draft = prompt.into();
                        this.save(cx);
                        window.focus(&this.composer.focus_handle(cx), cx);
                        cx.notify();
                    })),
            );
        }
        welcome
    }

    pub(crate) fn content(&self, cx: &mut Context<Self>) -> gpui::Div {
        if let Some(trace) = self.selected_subagent() {
            return self.subagent_page(&trace, cx);
        }
        self.sync_context_usage(cx);
        let p = self.theme(cx).palette();
        let active_provider_enabled =
            self.session_model_enabled(self.history.active, &self.provider);
        let right_sidebar_open = self.file_preview.open
            || self.edits_ui.open
            || self.git_ui.open
            || (self.terminal_ui.open && !self.terminal_ui.bottom)
            || (self.page == crate::Page::Projects && self.layout.project_agent_open);
        let content_px: f32 = if right_sidebar_open { 20. } else { 40. };
        let content_max_w = self.history.content_width.max_width();
        let session = self.history.active();
        let conversation = if self.trajectory.open {
            self.trajectory_page(cx)
        } else {
            let viewport = self.layout.scroll.bounds();
            let (outline_len, outline_entries) = self.outline_entries_if_changed(cx);
            let show_outline = outline_len >= 2
                && (viewport.size.width == px(0.) || viewport.size.width >= px(680.));
            let top_item = self.layout.scroll.top_item();
            if let Some(outline_entries) = outline_entries {
                self.outline.update(cx, |outline, cx| {
                    outline.set(session.id, outline_entries, top_item, self.theme(cx), cx)
                });
            } else {
                self.outline
                    .update(cx, |outline, cx| outline.set_top(top_item, cx));
            }
            let running = self.session_busy(session.id);
            // Older sessions only saved the summary boundary.
            let legacy_compaction_boundary = session
                .compaction
                .as_ref()
                .filter(|_| {
                    session
                        .messages
                        .iter()
                        .rev()
                        .all(|message| message.compacted_at.is_none())
                })
                .map(|summary| summary.through);
            let layout_context = (session.id, self.theme(cx), session.messages.len());
            let offset = self.layout.scroll.offset();
            let resizing_sidebar = self.layout.right_sidebar_resize.is_some();
            let same_session_theme = self
                .layout
                .message_layout
                .context
                .is_some_and(|(id, theme, _)| id == session.id && theme == self.theme(cx));
            let can_clip = same_session_theme
                && (self.layout.message_layout.width == viewport.size.width || resizing_sidebar)
                && self.layout.message_layout.measure_passes == 0
                && viewport.size.height > px(0.);
            let mounted_messages = std::rc::Rc::new(std::cell::RefCell::new(Vec::with_capacity(
                session.messages.len(),
            )));
            let mounted_for_prepaint = mounted_messages.clone();
            let workspace = cx.entity().downgrade();
            let mut messages = div()
                .on_children_prepainted(move |_, _, cx| {
                    let _ = workspace.update(cx, |this, cx| {
                        let width = this.layout.scroll.bounds().size.width;
                        let layout = &mut this.layout.message_layout;
                        let same_session_theme = layout.context.is_some_and(|(id, theme, _)| {
                            id == layout_context.0 && theme == layout_context.1
                        });
                        if !same_session_theme
                            || (layout.width != width && this.layout.right_sidebar_resize.is_none())
                        {
                            layout.context = Some(layout_context);
                            layout.width = width;
                            layout.measure_passes = 2;
                        } else if layout.context != Some(layout_context) {
                            layout.context = Some(layout_context);
                        }
                        // A conversation opened from the list must land on its
                        // newest message. The handle only knows its extent once
                        // the rows measured, so the pin waits for the settled
                        // layout and retries until it reports the end.
                        let mut pinned = false;
                        if let Some(pin) = &mut layout.pin {
                            let extent = this.layout.scroll.max_offset().y;
                            let offset = this.layout.scroll.offset().y;
                            if pin.session != layout_context.0
                                || layout.measure_passes > 0
                                || this.layout.scroll.bounds().size.height <= px(0.)
                            {
                                // Another page is on screen, or the rows are still
                                // settling; the next pass decides.
                            } else if extent != pin.extent {
                                // The transcript reflowed (window or new rows): keep
                                // the newest message in view.
                                this.layout.scroll.scroll_to_bottom();
                                pin.extent = extent;
                                pin.target = -extent;
                                pin.settle = 2;
                                pinned = true;
                            } else if offset != pin.target {
                                if pin.settle > 0 {
                                    // The scroll container has not applied the target
                                    // we asked for yet.
                                    pin.settle -= 1;
                                } else {
                                    // Same extent, different offset: the reader
                                    // scrolled the transcript themselves.
                                    layout.pin = None;
                                }
                            }
                        }
                        let mut needs_scroll_refresh = false;
                        if this.layout.scroll.offset() != offset {
                            if !can_clip {
                                needs_scroll_refresh = true;
                            } else {
                                let cur_viewport = this.layout.scroll.bounds();
                                let cur_offset = this.layout.scroll.offset();
                                let flags = mounted_for_prepaint.borrow();
                                for (index, &was_mounted) in flags.iter().enumerate() {
                                    if index + 1 < flags.len()
                                        && let Some(bounds) =
                                            this.layout.scroll.bounds_for_item(index)
                                    {
                                        let now_nearby = bounds.bottom() + cur_offset.y
                                            >= cur_viewport.top() - px(600.)
                                            && bounds.top() + cur_offset.y
                                                <= cur_viewport.bottom() + px(600.);
                                        if now_nearby != was_mounted {
                                            needs_scroll_refresh = true;
                                            break;
                                        }
                                    }
                                }
                            }
                        }
                        if layout.measure_passes > 0 || pinned || needs_scroll_refresh {
                            layout.measure_passes = layout.measure_passes.saturating_sub(1);
                            let id = cx.entity_id();
                            cx.defer(move |cx| cx.notify(id));
                        }
                    });
                })
                .id("conversation")
                .debug_selector(|| "agent-chat-conversation".into())
                .track_scroll(&self.layout.scroll)
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .flex()
                .flex_col()
                .items_center()
                .pl(px(
                    if show_outline && viewport.size.width > px(0.) && viewport.size.width < px(900.) {
                        content_px.max(54.)
                    } else {
                        content_px
                    },
                ))
                .pr(px(content_px))
                .pt_6()
                // Keep enough scrollable breathing room below the newest block so it
                // sits comfortably centered above the composer rather than hugging it,
                // and leaves space for the floating todo panel when present.
                .pb(px({
                    let viewport_h = f32::from(viewport.size.height);
                    if !session.todos.is_empty() {
                        (viewport_h * 0.35).max(300.)
                    } else if self
                        .active_run()
                        .questions
                        .iter()
                        .any(|question| !question.request.respond.is_closed())
                    {
                        16.
                    } else if viewport_h > 0. {
                        (viewport_h * 0.35).clamp(160., 360.)
                    } else {
                        220.
                    }
                }))
                .gap_6()
                .on_scroll_wheel(cx.listener(|this, _, _, cx| {
                    // Reader intent wins over the pending jump to the newest
                    // message of a freshly opened conversation.
                    this.layout.message_layout.pin = None;
                    // Keep the outline's active tick tracking the scroll position.
                    this.outline.update(cx, |outline, cx| {
                        outline.set_top(this.layout.scroll.top_item(), cx)
                    });
                }));
            if session.messages.is_empty() {
                // The empty state places the composer in the centered stack below.
            } else {
                let tail_start = session.messages.len().saturating_sub(8);
                for (index, message) in session.messages.iter().enumerate() {
                    if can_clip && index + 1 < session.messages.len() {
                        if let Some(bounds) = self.layout.scroll.bounds_for_item(index) {
                            let nearby = bounds.bottom() + offset.y >= viewport.top() - px(600.)
                                && bounds.top() + offset.y <= viewport.bottom() + px(600.);
                            if !nearby {
                                mounted_messages.borrow_mut().push(false);
                                messages = messages.child(
                                    div()
                                        .id(("message", index))
                                        .debug_selector(move || {
                                            format!("message-spacer-{index}").into()
                                        })
                                        .w_full()
                                        .when_some(content_max_w, |el, w| el.max_w(px(w)))
                                        .h(bounds.size.height)
                                        .flex_shrink_0(),
                                );
                                continue;
                            }
                        }
                    } else if !can_clip
                        && self.layout.message_layout.context.is_none()
                        && self.layout.message_layout.pin.is_some()
                        && index < tail_start
                    {
                        // Cold session switch: keep older off-screen messages as
                        // lightweight estimated spacers so only the newest tail mounts.
                        let est_height = self
                            .layout
                            .scroll
                            .bounds_for_item(index)
                            .map(|b| b.size.height)
                            .unwrap_or_else(|| px(estimated_message_height(message)));
                        mounted_messages.borrow_mut().push(false);
                        messages = messages.child(
                            div()
                                .id(("message", index))
                                .debug_selector(move || format!("message-spacer-{index}").into())
                                .w_full()
                                .when_some(content_max_w, |el, w| el.max_w(px(w)))
                                .h(est_height)
                                .flex_shrink_0(),
                        );
                        continue;
                    }
                    mounted_messages.borrow_mut().push(true);
                    let user = message.role == Role::User;
                    let events = self.system_events(
                        index + 1,
                        legacy_compaction_boundary == Some(index + 1),
                        cx,
                    );
                    let time_label = message.time.format("%H:%M").to_string();
                    let bubble_bg = if self.theme(cx).is_dark() {
                        p.surface
                    } else {
                        p.surface_subtle
                    };

                    if user {
                        let user_display = message.display_markdown(self.history.active, index);
                        let has_rich_markdown = user_display.contains(['`', '[', '*', '#', '\n'])
                            || user_display.contains("http");
                        let has_text = !user_display.trim().is_empty();
                        messages = messages.child(
                            div()
                                .id(("message", index))
                                .w_full()
                                .flex_shrink_0()
                                .flex()
                                .justify_center()
                                .child(
                                    div()
                                        .group(SharedString::from(format!(
                                            "message-actions-{index}"
                                        )))
                                        .flex_1()
                                        .min_w_0()
                                        .when_some(content_max_w, |el, w| el.max_w(px(w)))
                                        .flex()
                                        .flex_col()
                                        .items_end()
                                        .gap_2()
                                .when(index == 0, |col| col.children(self.system_events(0, false, cx)))
                                .when(
                                    !self.is_editing_message(index) && !message.images.is_empty(),
                                    |col| {
                                        let slots: Vec<Option<std::sync::Arc<Image>>> = message
                                            .images
                                            .iter()
                                            .enumerate()
                                            .map(|(i, img)| {
                                                let key = format!(
                                                    "{}:{index}:img{i}",
                                                    self.history.active
                                                );
                                                self.user_image(key, img, cx)
                                            })
                                            .collect();
                                        let gallery: Vec<std::sync::Arc<Image>> =
                                            slots.iter().flatten().cloned().collect();
                                        let mut gallery_cursor = 0usize;
                                        col.child(
                                            div()
                                                .flex()
                                                .flex_wrap()
                                                .justify_end()
                                                .gap_2()
                                                .children(slots.into_iter().enumerate().map(
                                                    |(image_index, source)| {
                                                        let selector = format!(
                                                            "message-image:{index}:{image_index}"
                                                        );
                                                        let card = div()
                                                            .id((
                                                                "message-image",
                                                                index * 16 + image_index,
                                                            ))
                                                            .debug_selector(move || {
                                                                selector.clone()
                                                            })
                                                            .w(px(160.))
                                                            .h(px(120.))
                                                            .flex_shrink_0()
                                                            .overflow_hidden()
                                                            .rounded(px(12.))
                                                            .border_1()
                                                            .border_color(rgb(p.border));
                                                        if let Some(source) = source {
                                                            let gallery = gallery.clone();
                                                            let gallery_index = gallery_cursor;
                                                            gallery_cursor += 1;
                                                            card.cursor_pointer()
                                                                .hover(|style| {
                                                                    style
                                                                        .border_color(rgb(p.accent))
                                                                })
                                                                .child(
                                                                    img(source)
                                                                        .size_full()
                                                                        .object_fit(
                                                                            ObjectFit::Cover,
                                                                        ),
                                                                )
                                                                .on_click(cx.listener(
                                                                    move |this, _, window, cx| {
                                                                        this.open_image_preview(
                                                                            gallery.clone(),
                                                                            gallery_index,
                                                                            window,
                                                                            cx,
                                                                        );
                                                                    },
                                                                ))
                                                        } else {
                                                            let key = format!(
                                                                "{}:{index}:img{image_index}",
                                                                self.history.active
                                                            );
                                                            let loading = self
                                                                .image_loading
                                                                .borrow()
                                                                .contains(&key);
                                                            card.bg(rgb(bubble_bg))
                                                                .flex()
                                                                .items_center()
                                                                .justify_center()
                                                                .px_3()
                                                                .text_size(px(12.))
                                                                .text_color(rgb(p.text_muted))
                                                                .child(if loading {
                                                                    "加载图片…"
                                                                } else {
                                                                    "图片无法显示"
                                                                })
                                                        }
                                                    },
                                                )),
                                        )
                                    },
                                )
                                .when_some(self.message_retry_editor(index, cx), |col, editor| {
                                    col.child(div().w_full().max_w(px(620.)).child(editor))
                                })
                                .when(!self.is_editing_message(index) && has_text, |col| {
                                    let needs_full_width =
                                        !message.blocks.is_empty() || has_rich_markdown;
                                    col.child(
                                        div()
                                            .debug_selector(move || {
                                                format!("user-message-bubble:{index}").into()
                                            })
                                            .when(needs_full_width, |bubble| bubble.w_full())
                                            .flex_shrink_0()
                                            .min_w_0()
                                            .max_w(px(620.))
                                            .rounded(px(18.))
                                            .border_1()
                                            .border_color(rgb(p.border))
                                            .bg(rgb(bubble_bg))
                                            .px_4()
                                            .py(px(10.))
                                            .text_size(px(14.))
                                            .line_height(px(22.))
                                            .text_color(rgb(p.text))
                                            .child(if !message.blocks.is_empty() {
                                                self.response_view(
                                                    &format!("{}:{index}", self.history.active),
                                                    &message.blocks,
                                                    message.stats.as_ref(),
                                                    &message.thinking_ms,
                                                    true,
                                                    cx,
                                                )
                                                .into_any_element()
                                            } else if has_rich_markdown {
                                                self.markdown_text(
                                                    format!(
                                                        "{}:{index}:legacy",
                                                        self.history.active
                                                    ),
                                                    &user_display,
                                                    cx,
                                                )
                                                .into_any_element()
                                            } else {
                                                div()
                                                    .child(user_display.into_owned())
                                                    .into_any_element()
                                            }),
                                    )
                                })
                                .child(
                                    div()
                                        .flex_shrink_0()
                                        .flex()
                                        .items_center()
                                        .justify_end()
                                        .gap_2()
                                        .text_size(px(11.))
                                        .text_color(rgb(p.text_muted))
                                        .child(time_label)
                                        .children(self.message_retry_action(index, cx))
                                        .children(self.message_fork_action(index, cx))
                                        .children(self.message_rollback_action(index, cx))
                                        .children(self.message_copy_action(index, cx)),
                                )
                                .children(events),
                                ),
                        );
                    } else {
                        let live_steering =
                            running && self.active_run().is_live_steering_message(index);
                        messages = messages.child(
                            div()
                                .id(("message", index))
                                .w_full()
                                .flex_shrink_0()
                                .flex()
                                .justify_center()
                                .child(
                                    div()
                                        .group(SharedString::from(format!(
                                            "message-actions-{index}"
                                        )))
                                        .flex_1()
                                        .min_w_0()
                                        .when_some(content_max_w, |el, w| el.max_w(px(w)))
                                        .flex()
                                        .flex_col()
                                        .items_start()
                                        .gap_2()
                                    .when(index == 0, |col| col.children(self.system_events(0, false, cx)))
                                    .children(self.message_retry_editor(index, cx))
                                    .when(!self.is_editing_message(index), |body| {
                                        if !message.tools.is_empty() {
                                            crate::web_search_tool_ui::seed_host_icons_from_tools(
                                                &message.tools,
                                            );
                                        }
                                        let notice = message.role == Role::Notice;
                                        let notice_text = notice.then(|| {
                                            if message.blocks.is_empty() {
                                                message
                                                    .display_markdown(self.history.active, index)
                                                    .into_owned()
                                            } else {
                                                message.text.clone()
                                            }
                                        });
                                        body.child(if message.blocks.is_empty() {
                                            div()
                                                .w_full()
                                                .min_w_0()
                                                .flex()
                                                .flex_col()
                                                .flex_shrink_0()
                                                .gap_2()
                                                .child(if let Some(text) = notice_text.as_deref() {
                                                    self.notice_card(index, text, cx)
                                                        .into_any_element()
                                                } else {
                                                    self.markdown_text(
                                                        format!(
                                                            "{}:{index}:legacy",
                                                            self.history.active
                                                        ),
                                                        &message.display_markdown(
                                                            self.history.active,
                                                            index,
                                                        ),
                                                        cx,
                                                    )
                                                    .into_any_element()
                                                })
                                                .when(!message.tools.is_empty(), |body| {
                                                    body.child(self.tool_records(
                                                        &format!("{}:{index}", self.history.active),
                                                        &message.tools,
                                                        cx,
                                                    ))
                                                })
                                        } else {
                                            div()
                                                .w_full()
                                                .min_w_0()
                                                .flex()
                                                .flex_col()
                                                .flex_shrink_0()
                                                .gap_2()
                                                .child(self.response_view(
                                                    &format!("{}:{index}", self.history.active),
                                                    &message.blocks,
                                                    message.stats.as_ref(),
                                                    &message.thinking_ms,
                                                    !live_steering,
                                                    cx,
                                                ))
                                                .when_some(
                                                    notice_text.as_deref(),
                                                    |body, text| {
                                                        body.child(self.notice_card(index, text, cx))
                                                    },
                                                )
                                        })
                                    })
                                    .when(message.role == Role::Notice, |body| {
                                        body.children(self.turn_review_action(index, cx))
                                    })
                                    .when_some(message.memory_recall.as_ref(), |body, recall| {
                                        body.child(
                                            div()
                                                .text_size(px(10.))
                                                .text_color(rgb(p.text_muted))
                                                .child(format!(
                                                    "自动回忆 {} 条：{}",
                                                    recall.matches.len(),
                                                    recall
                                                        .matches
                                                        .iter()
                                                        .map(|memory| memory.title.as_str())
                                                        .collect::<Vec<_>>()
                                                        .join("、")
                                                )),
                                        )
                                    })
                                    .when(!live_steering && !message.tools.is_empty(), |body| {
                                        body.child(self.edits_summary(
                                            &format!("{}:{index}:edits", self.history.active),
                                            &message.tools,
                                            cx,
                                        ))
                                    })
                                    .when(!live_steering && message.role != Role::Notice, |body| {
                                        body.child(
                                            div()
                                                .flex_shrink_0()
                                                .flex()
                                                .items_center()
                                                .gap_3()
                                                .text_size(px(11.))
                                                .text_color(rgb(p.text_muted))
                                                .flex_wrap()
                                                .child(time_label)
                                                .when_some(message.stats.as_ref(), |row, stats| {
                                                    row.child(self.turn_usage(index, stats, cx))
                                                })
                                                .children(self.turn_review_action(index, cx))
                                                .children(self.message_retry_action(index, cx))
                                                .children(self.message_fork_action(index, cx))
                                                .children(self.message_rollback_action(index, cx))
                                                .children(self.message_copy_action(index, cx)),
                                        )
                                    })
                                    .when(
                                        self.history.quick_replies_enabled
                                            && message.role == Role::Agent
                                            && index + 1 == session.messages.len()
                                            && !self.session_busy(self.history.active)
                                            && !message.quick_replies.is_empty(),
                                        |body| {
                                            body.child(self.quick_reply_bubbles(
                                                index,
                                                &message.quick_replies,
                                                cx,
                                            ))
                                        },
                                    )
                                    .children(events)
                                    .children(self.recovery_actions(index, cx)),
                                ),
                            );
                    }
                }
            }
            if running && !self.active_run().visible_transcript().is_empty() {
                let key = format!(
                    "{}:{}",
                    self.history.active,
                    self.history
                        .sessions
                        .iter()
                        .find(|session| session.id == self.history.active)
                        .map(|session| session.messages.len())
                        .unwrap_or(0)
                );
                // Wrap in a full-width flex row so Taffy resolves the 800px cap on the
                // row's main axis before measuring wrapped text/command-card height.
                messages = messages.child(
                    div()
                        .w_full()
                        .flex_shrink_0()
                        .flex()
                        .justify_center()
                        .child(
                            div()
                                .debug_selector(|| "live-response".into())
                                .flex_1()
                                .min_w_0()
                                .when_some(content_max_w, |el, w| el.max_w(px(w)))
                                .flex()
                                .flex_col()
                                .child(self.response_view(
                                    &key,
                                    self.active_run().visible_transcript(),
                                    None,
                                    &self.active_run().segment_timings(),
                                    false,
                                    cx,
                                )),
                        ),
                );
            }
            messages = messages.children(self.current_system_errors(cx));
            // Questions belong to the scrollable conversation so their intrinsic
            // height cannot push the fixed composer outside the viewport.
            let run = self.active_run();
            let awaiting_answer = run.waiting_for_answer();
            if awaiting_answer {
                messages = messages.child(self.question_panel(cx));
            }
            if running && !awaiting_answer {
                messages = messages.child(
                    div()
                        .w_full()
                        .flex_shrink_0()
                        .flex()
                        .justify_center()
                        .child(
                            div()
                                .id("reply-pending")
                                .debug_selector(|| "reply-pending".into())
                                .flex_1()
                                .min_w_0()
                                .when_some(content_max_w, |el, w| el.max_w(px(w)))
                                .flex()
                                .items_center()
                                .gap_2()
                                .mt_1()
                                .px_2()
                                .py_2()
                                .child(
                                    Icon::Spinner
                                        .render(15.)
                                        .text_color(rgb(p.accent))
                                        .with_animation(
                                            "agent-reply-pending",
                                            gpui::Animation::new(
                                                std::time::Duration::from_millis(900),
                                            )
                                            .repeat(),
                                            |spinner, delta| {
                                                spinner.with_transformation(
                                                    gpui::Transformation::rotate(gpui::radians(
                                                        std::f32::consts::TAU * delta,
                                                    )),
                                                )
                                            },
                                        ),
                                )
                                .child(
                                    div()
                                        .text_size(px(12.))
                                        .text_color(rgb(self.theme(cx).tokens().text_secondary))
                                        .child(run.activity_label()),
                                ),
                        ),
                );
            }
            div()
                .flex_1()
                .min_h_0()
                .relative()
                .flex()
                .flex_col()
                .child(messages)
                .when(show_outline, |wrap| wrap.child(self.outline.clone()))
        };
        let composer = div()
            .w_full()
            .when_some(content_max_w, |el, w| el.max_w(px(w)))
            .flex()
            .flex_col()
            .gap_2()
            .when(
                session.messages.is_empty() && self.session_busy(session.id),
                |panel| {
                    panel.child(
                        div()
                            .text_size(px(12.))
                            .text_color(rgb(p.text_muted))
                            .child(self.active_run().activity_label()),
                    )
                },
            )
            .when(session.messages.is_empty() || self.trajectory.open, |panel| {
                panel
                    .when(session.messages.is_empty(), |panel| {
                        panel.children(self.system_events(0, false, cx))
                    })
                    .children(self.current_system_errors(cx))
            })
            .children(self.side_chat_panel(cx))
            .when_some(session.pending_handoff.clone(), |panel, handoff| {
                let (turns, files, active_todos) =
                    external_agent::driver::HandoffContext::from_session(
                        session.messages.clone(),
                        session.todos.clone(),
                        session.project.clone(),
                        Some(handoff.from_label.clone()),
                        Some(handoff.to_label.clone()),
                    )
                    .summary_counts();
                panel.child(
                    div()
                        .debug_selector(|| "handoff-banner".into())
                        .w_full()
                        .px_3()
                        .py_2()
                        .rounded(px(10.))
                        .border_1()
                        .border_color(rgb(p.accent))
                        .bg(rgb(p.accent_tint))
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_size(px(12.))
                                .text_color(rgb(p.text))
                                .truncate()
                                .child(format!(
                                    "会话接力就绪：{} → {}（下条消息自动携带 {} 条历史 · {} 个改动文件 · {} 项待办）",
                                    handoff.from_label, handoff.to_label, turns, files, active_todos
                                )),
                        )
                        .child(
                            div()
                                .id("handoff-banner-dismiss")
                                .px_2()
                                .py(px(2.))
                                .rounded(px(6.))
                                .cursor_pointer()
                                .text_size(px(11.))
                                .text_color(rgb(p.text_muted))
                                .hover(|s| s.bg(rgb(p.surface_subtle)))
                                .child("取消接力")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.history.active_mut().pending_handoff = None;
                                    this.save(cx);
                                    cx.notify();
                                })),
                        ),
                )
            })
            .when(self.active_run().approval.is_some(), |panel| {
                panel.child(self.approval_panel(cx))
            })
            .child(if session.messages.is_empty() {
                div()
                    .rounded(px(14.))
                    .bg(rgb(p.surface_subtle))
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .px_3()
                            .py_2()
                            .gap_2()
                            .child(self.project_selector(cx))
                            .children(self.git_branch_selector(cx)),
                    )
                    .child(self.composer.clone())
                    .into_any_element()
            } else {
                self.composer.clone().into_any_element()
            });
        if session.messages.is_empty() && !self.trajectory.open {
            return div()
                .size_full()
                .flex()
                .flex_col()
                .child(new_session_layout(
                    self.welcome(cx),
                    composer,
                    self.starter_suggestions(cx),
                ));
        }
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .h(px(44.))
                    .flex_shrink_0()
                    .px_4()
                    .border_b_1()
                    .border_color(rgb(p.border))
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(self.session_view_tabs(cx))
                    .child(div().flex_1().min_w_0())
                    .children(self.subagent_selector(cx))
                    .child(self.edits_button(cx))
                    .child(
                        div()
                            .pr_1()
                            .text_size(px(11.5))
                            .text_color(rgb(p.text_muted))
                            .child(self.save.status().map(str::to_owned).unwrap_or_else(|| {
                                format!("{} 条消息", session.messages.len())
                            })),
                    ),
            )
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .flex()
                    .flex_col()
                    .child(conversation)
                    .child(
                        gpui_glint::components::ScrollFade::new(p.workspace)
                            .from_scroll(&self.layout.scroll)
                            .height(22.)
                            .render(),
                    ),
            )
            .when(!self.trajectory.open, |root| {
                root.child(
                    div()
                        .debug_selector(|| "agent-composer-panel".into())
                        .flex_shrink_0()
                        .w_full()
                        .px(px(content_px))
                        .pb_3()
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap_2()
                        .child(composer)
                        .when(!active_provider_enabled, |panel| {
                            panel.child(
                                div()
                                    .text_size(px(10.))
                                    .text_color(rgb(p.text_muted))
                                    .child("请先在设置中连接 Provider"),
                            )
                        }),
                )
            })
    }
}

pub(crate) fn new_session_layout(
    welcome: gpui::Div,
    composer: gpui::Div,
    suggestions: gpui::Div,
) -> gpui::Div {
    div()
        .flex_1()
        .min_h_0()
        .size_full()
        .px(px(40.))
        .py(px(32.))
        .flex()
        .flex_col()
        .justify_center()
        .items_center()
        .child(
            div()
                .w_full()
                .max_w(px(800.))
                .flex_shrink_0()
                .flex()
                .flex_col()
                .gap(px(24.))
                .child(welcome)
                .child(
                    div()
                        .id("new-session-composer")
                        .debug_selector(|| "new-session-composer".into())
                        .w_full()
                        .child(composer),
                )
                .child(
                    div()
                        .id("new-session-suggestions")
                        .debug_selector(|| "new-session-suggestions".into())
                        .child(suggestions),
                ),
        )
}
