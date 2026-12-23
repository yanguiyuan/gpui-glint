use super::*;

impl AgentWorkspace {
    pub fn markdown_text(
        &self,
        key: String,
        text: &str,
        cx: &mut Context<Self>,
    ) -> Entity<gpui_glint::components::DocumentEditor> {
        let scrollable = key.ends_with(":thinking");
        self.markdown_preview(key, text, scrollable, cx)
    }

    /// Thinking text that is still streaming: keep the newest line in view while
    /// older lines scroll up.
    pub fn streaming_markdown_text(
        &self,
        key: String,
        text: &str,
        cx: &mut Context<Self>,
    ) -> Entity<gpui_glint::components::DocumentEditor> {
        self.markdown_preview_with(key, text, true, true, cx)
    }

    pub fn scrollable_markdown_text(
        &self,
        key: String,
        text: &str,
        cx: &mut Context<Self>,
    ) -> Entity<gpui_glint::components::DocumentEditor> {
        self.markdown_preview(key, text, true, cx)
    }

    pub(super) fn markdown_preview(
        &self,
        key: String,
        text: &str,
        scrollable: bool,
        cx: &mut Context<Self>,
    ) -> Entity<gpui_glint::components::DocumentEditor> {
        self.markdown_preview_with(key, text, scrollable, false, cx)
    }

    fn markdown_preview_with(
        &self,
        key: String,
        text: &str,
        scrollable: bool,
        follow_tail: bool,
        cx: &mut Context<Self>,
    ) -> Entity<gpui_glint::components::DocumentEditor> {
        let mut cache = self.markdown_views.borrow_mut();
        let root = self.history.active().project.clone();
        if cache.get(&key).is_some_and(|view| view.root != root) {
            cache.remove(&key);
        }
        let fallback_roots = self.link_fallback_roots_for(root.as_deref());
        let theme = self.theme;
        let prev_len = cache.get(&key).map(|v| v.source.len());
        let is_new = prev_len.is_none();
        let prev_bytes = prev_len.unwrap_or(0);
        const PRUNE_GROWTH_STEP: usize = 64 * 1024;
        let view = cache.entry(key.clone()).or_insert_with(|| {
            let composer = self.composer.clone();
            let editor = cx.new(|cx| {
                let editor = gpui_glint::components::DocumentEditor::new(cx, text)
                    .theme(theme)
                    .link_root(root.clone())
                    .link_fallback_roots(fallback_roots.clone())
                    .activate_preview_links(true)
                    .on_card_action(move |action, cx| {
                        use gpui_glint::components::DocumentCardAction;
                        match action {
                            DocumentCardAction::SubmitMessage(msg) => {
                                composer.update(cx, |c, cx| c.set_value(msg.to_string(), cx));
                            }
                            DocumentCardAction::RunCommand(cmd) => {
                                let text = format!("请运行命令：\n```sh\n{cmd}\n```");
                                composer.update(cx, |c, cx| c.set_value(text, cx));
                            }
                            DocumentCardAction::OpenHttpRequest { method, url, body } => {
                                let mut text = format!("请在 API 工作台调试：`{method} {url}`");
                                if let Some(body) = body {
                                    text.push_str(&format!("\n```json\n{body}\n```"));
                                }
                                composer.update(cx, |c, cx| c.set_value(text, cx));
                            }
                            DocumentCardAction::InsertMarkdown(md) => {
                                cx.write_to_clipboard(gpui::ClipboardItem::new_string(
                                    md.to_string(),
                                ));
                            }
                        }
                    });
                if scrollable {
                    editor
                        .scrollable_preview()
                        .content_width(gpui_glint::components::DocumentContentWidth::Full)
                } else {
                    editor
                        .embedded_preview()
                        .content_width(gpui_glint::components::DocumentContentWidth::Full)
                }
            });
            let origin = root.clone();
            let subscription = cx.subscribe(
                &editor,
                move |this, _, event: &gpui_glint::components::DocumentEvent, cx| {
                    if let gpui_glint::components::DocumentEvent::LinkActivated(link) = event {
                        this.preview_link(link, &origin, cx);
                    }
                },
            );
            let source = SharedString::from(text.to_owned());
            MarkdownView {
                source,
                theme,
                editor,
                root: root.clone(),
                fallback_roots: fallback_roots.clone(),
                last_used: std::time::Instant::now(),
                follow_tail: false,
                _link_subscription: subscription,
            }
        });
        view.last_used = std::time::Instant::now();
        if view.follow_tail != follow_tail {
            view.follow_tail = follow_tail;
            view.editor.update(cx, |editor, cx| {
                editor.set_follow_preview_tail(follow_tail, cx)
            });
        }
        if view.fallback_roots != fallback_roots {
            let next = fallback_roots.clone();
            view.editor.update(cx, |editor, cx| {
                editor.set_link_fallback_roots(next, cx);
            });
            view.fallback_roots = fallback_roots;
        }
        if view.source.as_ref() != text || view.theme != theme {
            let changed = view.source.as_ref() != text;
            view.editor.update(cx, |editor, cx| {
                editor.set_theme(theme, cx);
                if changed {
                    editor.sync_preview_markdown(text, cx);
                }
            });
            if changed {
                view.source = SharedString::from(text.to_owned());
            }
            view.theme = theme;
        }
        let editor = view.editor.clone();
        let should_prune = if is_new {
            cache.len() > 256 || text.len() >= PRUNE_GROWTH_STEP
        } else {
            text.len() / PRUNE_GROWTH_STEP > prev_bytes / PRUNE_GROWTH_STEP
        };
        if should_prune {
            let mut bytes: usize = cache.values().map(|v| v.source.len()).sum();
            while cache.len() > 256 || bytes > 16 * 1024 * 1024 && cache.len() > 1 {
                let oldest = cache
                    .iter()
                    .filter(|(k, _)| *k != &key)
                    .min_by_key(|(_, v)| v.last_used)
                    .map(|(k, _)| k.clone());
                let Some(oldest) = oldest else {
                    break;
                };
                if let Some(old) = cache.remove(&oldest) {
                    bytes = bytes.saturating_sub(old.source.len());
                }
            }
        }
        editor
    }

    pub fn transcript_view(
        &self,
        key: &str,
        blocks: &[generation::ContentBlock],
        thinking_ms: &std::collections::BTreeMap<usize, u64>,
        complete: bool,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        div()
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .gap_2()
            .children(self.transcript_rows(
                key,
                blocks,
                thinking_ms,
                complete,
                if complete {
                    &[]
                } else {
                    self.active_run().segment_tools()
                },
                cx,
            ))
    }

    pub fn transcript_rows(
        &self,
        key: &str,
        blocks: &[generation::ContentBlock],
        thinking_ms: &std::collections::BTreeMap<usize, u64>,
        complete: bool,
        activity: &[tools::ToolRecord],
        cx: &mut Context<Self>,
    ) -> Vec<gpui::AnyView> {
        use generation::ContentBlock;
        let completed: std::collections::HashSet<&str> = blocks
            .iter()
            .filter_map(|block| match block {
                ContentBlock::ToolResult(record) => Some(record.call.id.as_str()),
                _ => None,
            })
            .collect();

        let initial_todo = self.initial_active_todo_for_key(key, complete);
        let Some(segments) =
            group_process_by_todo(blocks, complete, initial_todo.as_deref())
        else {
            let all_indices: Vec<usize> = (0..blocks.len()).collect();
            return self.transcript_rows_for_indices(
                key,
                blocks,
                &all_indices,
                &completed,
                thinking_ms,
                complete,
                activity,
                cx,
            );
        };

        let mut rows = Vec::with_capacity(segments.len());
        let mut group_idx = 0usize;
        for segment in segments {
            match segment {
                TodoProcessSegment::Ungrouped(indices) => {
                    rows.extend(self.transcript_rows_for_indices(
                        key,
                        blocks,
                        &indices,
                        &completed,
                        thinking_ms,
                        complete,
                        activity,
                        cx,
                    ));
                }
                TodoProcessSegment::Group(group) => {
                    let panel = self.todo_group_panel(
                        key,
                        group_idx,
                        &group,
                        blocks,
                        thinking_ms,
                        complete,
                        activity,
                        cx,
                    );
                    rows.push(panel.into());
                    group_idx += 1;
                }
            }
        }
        rows
    }

    fn initial_active_todo_for_key(&self, key: &str, complete: bool) -> Option<String> {
        let session = self.history.active();
        if !complete {
            if let Some(item) = session
                .todos
                .iter()
                .find(|item| item.status == crate::todo::Status::InProgress)
            {
                let content = item.content.trim();
                if !content.is_empty() {
                    return Some(content.to_owned());
                }
            }
            if let Ok(live) = self.active_run().todo_live.lock()
                && let Some(item) = live
                    .iter()
                    .find(|item| item.status == crate::todo::Status::InProgress)
            {
                let content = item.content.trim();
                if !content.is_empty() {
                    return Some(content.to_owned());
                }
            }
        }
        let msg_index = key
            .rsplit(':')
            .next()
            .and_then(|part| part.parse::<usize>().ok())
            .unwrap_or(session.messages.len())
            .min(session.messages.len());
        for message in session.messages[..msg_index].iter().rev() {
            for block in message.blocks.iter().rev() {
                if let Some(items) = extract_todo_items(block) {
                    return items
                        .into_iter()
                        .find(|item| item.status == crate::todo::Status::InProgress)
                        .map(|item| item.content.trim().to_owned())
                        .filter(|s| !s.is_empty());
                }
            }
        }
        None
    }

    #[allow(clippy::too_many_arguments)]
    fn todo_group_panel(
        &self,
        key: &str,
        group_idx: usize,
        group: &TodoProcessGroup,
        blocks: &[generation::ContentBlock],
        thinking_ms: &std::collections::BTreeMap<usize, u64>,
        complete: bool,
        activity: &[tools::ToolRecord],
        cx: &mut Context<Self>,
    ) -> Entity<gpui_glint::components::CollapsePanel> {
        use gpui_glint::components::CollapsePanel;
        let theme = self.theme;
        let p = theme.palette();
        let panel_key = format!("{key}:todo_group:{group_idx}");
        let meta = format_todo_group_meta(group, complete);
        let signature = format!(
            "{}:{:?}:{}:{}:{}:{:?}",
            group.title,
            group.status,
            group.active,
            group.tool_count,
            group.elapsed_ms,
            group.indices,
        );

        let mut cache = self.tool_panels.borrow_mut();
        let inserted = !cache.contains_key(&panel_key);
        let entry = cache.entry(panel_key.clone()).or_insert_with(|| ToolPanel {
            active: group.active,
            task_panel: None,
            output_panel: None,
            cmd_scroll: ScrollHandle::new(),
            output_scroll: ScrollHandle::new(),
            output_scrollbar: Default::default(),
            diff_scroll: ScrollHandle::new(),
            signature: String::new(),
            theme,
            last_used: std::time::Instant::now(),
            panel: cx.new(|_| {
                CollapsePanel::new("")
                    .compact()
                    .expanded(group.active)
                    .theme(theme)
            }),
        });
        entry.last_used = std::time::Instant::now();
        let panel = entry.panel.clone();
        let active_changed = entry.active != group.active;
        let needs_update = entry.signature != signature || entry.theme != theme || active_changed;
        if needs_update {
            entry.signature = signature;
            entry.theme = theme;
            entry.active = group.active;
        }
        if inserted {
            self.prune_tool_panels(&mut cache, &panel_key);
        }
        drop(cache);

        if needs_update {
            let status = group.status;
            let title: SharedString = group.title.clone().into();
            let meta_text: SharedString = meta.into();
            let is_active = group.active;
            let weak = cx.entity().downgrade();
            let content_key = key.to_owned();
            let indices = group.indices.clone();
            let all_blocks = blocks.to_vec();
            let thinking_ms = thinking_ms.clone();
            let activity = activity.to_vec();
            let text_color = p.text;
            let muted_color = p.text_muted;
            let icon_color = match status {
                crate::todo::Status::Completed => theme.diff_colors().added_marker,
                crate::todo::Status::InProgress => p.accent,
                crate::todo::Status::Pending => p.text_muted,
            };
            let icon = match status {
                crate::todo::Status::Completed => Icon::CheckCircle,
                crate::todo::Status::InProgress => Icon::Pulse,
                crate::todo::Status::Pending => Icon::Clock,
            };

            panel.update(cx, |panel, cx| {
                panel.set_theme(theme, cx);
                if active_changed {
                    panel.set_expanded(is_active, cx);
                }
                panel.set_summary_content(
                    move |_, _| {
                        div()
                            .w_full()
                            .min_w_0()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .items_center()
                                    .gap_1p5()
                                    .child(
                                        icon.render(13.)
                                            .flex_shrink_0()
                                            .text_color(rgb(icon_color)),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .truncate()
                                            .text_size(px(12.5))
                                            .font_weight(gpui::FontWeight::MEDIUM)
                                            .text_color(rgb(text_color))
                                            .child(title.clone()),
                                    ),
                            )
                            .when(!meta_text.is_empty(), |row| {
                                row.child(
                                    div()
                                        .flex_shrink_0()
                                        .text_size(px(11.5))
                                        .text_color(rgb(muted_color))
                                        .child(meta_text.clone()),
                                )
                            })
                            .into_any_element()
                    },
                    cx,
                );
                panel.set_content(
                    move |_, cx| {
                        let children = weak
                            .update(cx, |this, cx| {
                                let completed: std::collections::HashSet<&str> = all_blocks
                                    .iter()
                                    .filter_map(|block| match block {
                                        generation::ContentBlock::ToolResult(record) => {
                                            Some(record.call.id.as_str())
                                        }
                                        _ => None,
                                    })
                                    .collect();
                                this.transcript_rows_for_indices(
                                    &content_key,
                                    &all_blocks,
                                    &indices,
                                    &completed,
                                    &thinking_ms,
                                    complete,
                                    &activity,
                                    cx,
                                )
                            })
                            .unwrap_or_default();
                        div()
                            .w_full()
                            .min_w_0()
                            .py_1()
                            .flex()
                            .flex_col()
                            .gap_1p5()
                            .children(children)
                            .into_any_element()
                    },
                    cx,
                );
            });
        }
        panel
    }

    #[allow(clippy::too_many_arguments)]
    fn transcript_rows_for_indices(
        &self,
        key: &str,
        blocks: &[generation::ContentBlock],
        indices: &[usize],
        completed: &std::collections::HashSet<&str>,
        thinking_ms: &std::collections::BTreeMap<usize, u64>,
        complete: bool,
        activity: &[tools::ToolRecord],
        cx: &mut Context<Self>,
    ) -> Vec<gpui::AnyView> {
        use generation::ContentBlock;
        use gpui_glint::components::CollapsePanel;
        let theme = self.theme;
        let mut rows = Vec::with_capacity(indices.len());
        for &index in indices {
            let block = &blocks[index];
            match block {
                ContentBlock::Text(text) => {
                    rows.push(
                        self.markdown_text(format!("{key}:{index}"), text, cx)
                            .into(),
                    );
                }
                ContentBlock::Thinking(text) if text.trim().is_empty() => {}
                ContentBlock::Thinking(text) => {
                    let active = !complete && index + 1 == blocks.len();
                    let summary = thinking_summary(text, active, thinking_ms.get(&index).copied());
                    let signature = format!("{active}:{summary}:{text}");
                    let thinking_key = format!("{key}:{index}:thinking");
                    let mut cache = self.tool_panels.borrow_mut();
                    let inserted = !cache.contains_key(&thinking_key);
                    let entry = cache
                        .entry(thinking_key.clone())
                        .or_insert_with(|| ToolPanel {
                            active: false,
                            task_panel: None,
                            output_panel: None,
                            cmd_scroll: ScrollHandle::new(),
                            output_scroll: ScrollHandle::new(),
                            output_scrollbar: Default::default(),
                            diff_scroll: ScrollHandle::new(),
                            signature: String::new(),
                            theme,
                            last_used: std::time::Instant::now(),
                            panel: cx
                                .new(|_| CollapsePanel::new("思考").icon(Icon::Pulse).theme(theme)),
                        });
                    entry.last_used = std::time::Instant::now();
                    if entry.signature != signature || entry.theme != theme {
                        // A collapsed thinking row needs only its summary. Do not
                        // parse its Markdown or allocate editors until expanded.
                        let weak = cx.entity().downgrade();
                        let editor_key = format!("{key}:{index}:thinking");
                        let source: SharedString = text.clone().into();
                        let height =
                            ((text.lines().count() + text.len() / 100).clamp(2, 15) as f32 * 24.
                                + 16.)
                                .min(376.);
                        // Only the streaming action follows its newest line; a
                        // reopened history panel keeps its own scroll position.
                        let streaming = active;
                        entry.panel.update(cx, |panel, cx| {
                            panel.set_theme(theme, cx);
                            if active {
                                panel.set_streaming_summary(summary, cx);
                            } else {
                                panel.set_summary(summary, cx);
                            }
                            panel.set_content(
                                move |_, cx| {
                                    weak.update(cx, |this, cx| {
                                        let editor = if streaming {
                                            this.streaming_markdown_text(
                                                editor_key.clone(),
                                                &source,
                                                cx,
                                            )
                                        } else {
                                            this.markdown_text(editor_key.clone(), &source, cx)
                                        };
                                        div().w_full().min_w_0().h(px(height)).child(editor)
                                    })
                                    .unwrap_or_else(|_| div())
                                    .into_any_element()
                                },
                                cx,
                            );
                        });
                        entry.signature = signature;
                        entry.theme = theme;
                    }
                    let panel = entry.panel.clone();
                    if inserted {
                        self.prune_tool_panels(&mut cache, &thinking_key);
                    }
                    rows.push(panel.into());
                }
                ContentBlock::ToolCall(call) => {
                    // Completed calls use their result row and the same panel
                    // identity, so streaming never leaves a duplicate call row.
                    if !completed.contains(call.id.as_str()) {
                        let running = unresolved_tool_record(call, complete);
                        let running = if !complete {
                            activity
                                .iter()
                                .find(|record| record.call.id == call.id)
                                .unwrap_or(&running)
                        } else {
                            &running
                        };
                        if let Some(trace) = self.trace_for_record(running) {
                            rows.push(self.subagent_summary(&trace, cx));
                        } else {
                            rows.push(self.tool_panel(key, running, cx).into());
                        }
                    }
                }
                ContentBlock::ToolResult(record) => {
                    if let Some(trace) = self.trace_for_record(record) {
                        rows.push(self.subagent_summary(&trace, cx));
                    } else {
                        rows.push(self.tool_panel(key, record, cx).into());
                    }
                }
            }
            let panel_key = match block {
                ContentBlock::Thinking(_) => Some(format!("{key}:{index}:thinking")),
                ContentBlock::ToolCall(call) if !completed.contains(call.id.as_str()) => {
                    Some(format!("{key}:tool:{}", call.id))
                }
                ContentBlock::ToolResult(record) => Some(format!("{key}:tool:{}", record.call.id)),
                _ => None,
            };
            if let Some(panel_key) = panel_key
                && let Some(entry) = self.tool_panels.borrow_mut().get_mut(&panel_key)
            {
                let active = !complete && index + 1 == blocks.len();
                // Change the default only on action boundaries. Streaming deltas
                // must never override a user's manual expansion/collapse.
                if entry.active != active {
                    entry.active = active;
                    entry
                        .panel
                        .update(cx, |panel, cx| panel.set_expanded(active, cx));
                }
            }
        }
        rows
    }

    pub fn response_view(
        &self,
        key: &str,
        blocks: &[generation::ContentBlock],
        stats: Option<&generation::GenerationStats>,
        thinking_ms: &std::collections::BTreeMap<usize, u64>,
        complete: bool,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        // Stored replies are immutable. Only live generation needs to scan and
        // hash tool payloads again; theme/subagent updates still invalidate UI.
        let cached_source = if complete {
            self.process_panels
                .borrow()
                .get(key)
                .and_then(|entry| entry.completed_source)
        } else {
            None
        };
        let split = cached_source
            .map(|(split, _)| split)
            .unwrap_or_else(|| process_prefix_len(blocks, complete));
        if split == 0 {
            return self.transcript_view(key, blocks, thinking_ms, complete, cx);
        }
        let theme = self.theme;
        let mut cache = self.process_panels.borrow_mut();
        let summary = if !complete {
            self.active_run()
                .live_process_pending_status()
                .unwrap_or_else(|| {
                    latest_working_action_label(blocks, self.active_run().segment_tools())
                })
        } else if let Some(stats) = stats {
            let seconds = stats.elapsed_ms / 1000;
            if seconds >= 60 {
                format!("已工作 {} 分 {} 秒", seconds / 60, seconds % 60)
            } else {
                format!("已工作 {seconds} 秒")
            }
        } else {
            "工作过程".into()
        };
        let source_signature = cached_source
            .map(|(_, signature)| signature)
            .unwrap_or_else(|| {
                process_signature(
                    &blocks[..split],
                    thinking_ms,
                    &summary,
                    if complete {
                        &[]
                    } else {
                        self.active_run().segment_tools()
                    },
                )
            });
        let signature = source_signature ^ self.subagent_revision();
        let inserted = !cache.contains_key(key);
        let entry = cache.entry(key.into()).or_insert_with(|| ProcessPanel {
            review: Default::default(),
            rows: Default::default(),
            signature: 0,
            completed_source: None,
            theme,
            complete,
            last_used: std::time::Instant::now(),
            panel: {
                let panel = cx.new(|_| {
                    gpui_glint::components::CollapsePanel::new("")
                        .compact()
                        .expanded(!complete)
                        .theme(theme)
                });
                cx.subscribe(
                    &panel,
                    |_, _, _: &gpui_glint::components::CollapsePanelEvent, cx| cx.notify(),
                )
                .detach();
                panel
            },
        });
        entry.last_used = std::time::Instant::now();
        entry.completed_source = complete.then_some((split, source_signature));
        if entry.signature != signature || entry.theme != theme || entry.complete != complete {
            // Build child entities once on expansion, then reuse them while the
            // source is unchanged. Scrolling must not hash every tool result or
            // repeat Markdown/cache lookups; collapsed history stays lazy.
            // Keep the ancestor entity stable across deltas: replacing it also
            // replaces GPUI's element paths and loses in-flight mouse clicks.
            let rows = entry.rows.clone();
            let refreshed = std::cell::Cell::new(false);
            let weak = cx.entity().downgrade();
            let process = blocks[..split].to_vec();
            let thinking_ms = thinking_ms.clone();
            let activity = if complete {
                Vec::new()
            } else {
                self.active_run().segment_tools().to_vec()
            };
            let content_key = key.to_owned();
            let shimmer_id = SharedString::from(format!("process-working:{key}"));
            entry.panel.update(cx, |panel, cx| {
                panel.set_theme(theme, cx);
                if complete {
                    panel.set_summary(summary, cx);
                } else {
                    let shimmer_label: SharedString = summary.into();
                    panel.set_summary_content(
                        move |_, _| {
                            div()
                                .min_w_0()
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .child(
                                    gpui_glint::components::ShimmerText::new(
                                        shimmer_id.clone(),
                                        shimmer_label.clone(),
                                    )
                                    .theme(theme),
                                )
                                .into_any_element()
                        },
                        cx,
                    );
                }
                if complete && !entry.complete {
                    panel.set_expanded(false, cx);
                }
                panel.set_content(
                    move |_, cx| {
                        let scroll = weak
                            .update(cx, |this, _| this.layout.scroll.clone())
                            .unwrap_or_default();
                        let mut rows = rows.borrow_mut();
                        if !refreshed.replace(true) {
                            let children = weak
                                .update(cx, |this, cx| {
                                    this.transcript_rows(
                                        &content_key,
                                        &process,
                                        &thinking_ms,
                                        complete,
                                        &activity,
                                        cx,
                                    )
                                })
                                .unwrap_or_default();
                            if let Some(rows) = rows.as_ref() {
                                rows.update(cx, |rows, cx| rows.set_rows(children, cx));
                            } else {
                                *rows = Some(cx.new(|_| {
                                    crate::history_rows::HistoryRows::new(children, scroll.clone())
                                }));
                            }
                        }
                        let rows = rows.as_ref().unwrap();
                        rows.update(cx, |rows, _| rows.set_scroll(scroll));
                        div()
                            .w_full()
                            .min_w_0()
                            .flex_shrink_0()
                            .child(rows.clone())
                            .into_any_element()
                    },
                    cx,
                );
            });
            entry.signature = signature;
            entry.theme = theme;
            entry.complete = complete;
        }
        let panel_view = entry.panel.clone();
        if inserted {
            self.prune_process_panels(&mut cache, key);
        }
        let collapsed_live = !complete && !panel_view.read(cx).is_expanded();
        let text_start = if collapsed_live {
            process_prefix_len(blocks, true)
        } else {
            split
        };
        let trailing_text: Vec<_> = blocks
            .iter()
            .enumerate()
            .skip(text_start)
            .filter_map(|(index, block)| match block {
                generation::ContentBlock::Text(text) => Some((index, text)),
                _ => None,
            })
            .collect();
        let show_divider = panel_view.read(cx).is_expanded() || !trailing_text.is_empty();
        let mut body = div()
            .w_full()
            .min_w_0()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .w_full()
                    .flex_shrink_0()
                    .when(show_divider, |wrap| {
                        wrap.pb_2()
                            .border_b_1()
                            .border_color(rgb(theme.palette().border))
                    })
                    .child(panel_view.clone()),
            );
        for (index, text) in trailing_text {
            let editor = self.markdown_text(format!("{key}:{index}"), text, cx);
            body = if collapsed_live {
                body.child(
                    div()
                        .debug_selector(move || format!("collapsed-live-answer-{index}"))
                        .w_full()
                        .min_w_0()
                        .flex_shrink_0()
                        .child(editor),
                )
            } else {
                body.child(
                    div()
                        .w_full()
                        .min_w_0()
                        .flex_shrink_0()
                        .child(editor),
                )
            };
        }
        body
    }
}
