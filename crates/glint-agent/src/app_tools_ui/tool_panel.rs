use super::*;

impl AgentWorkspace {
    pub(super) fn tool_panel(
        &self,
        key: &str,
        record: &tools::ToolRecord,
        cx: &mut Context<Self>,
    ) -> Entity<gpui_glint::components::CollapsePanel> {
        use gpui_glint::components::CollapsePanel;
        let theme = self.theme(cx);
        let p = theme.palette();
        let mut cache = self.tool_panels.borrow_mut();
        let mut pending_favicons = None;
        let signature = tool_signature(record);
        let is_edit = matches!(record.call.name.as_str(), "write_file" | "replace_in_file")
            || record.change.is_some();
        let is_read = record.call.name == "read_file";
        let is_file_op = is_edit || is_read;
        let panel_key = format!("{key}:tool:{}", record.call.id);
        let inserted = !cache.contains_key(&panel_key);
        let entry = cache
            .entry(panel_key.clone())
            .or_insert_with(|| {
                let mut panel = CollapsePanel::new("").expandable(!is_file_op).theme(theme);
                if !is_file_op {
                    panel = panel.icon(tool_presentation(record).icon);
                }
                let panel = cx.new(|_| panel);
                // A tool toggle also changes the layout of the surrounding conversation.
                cx.subscribe(
                    &panel,
                    |_, _, _: &gpui_glint::components::CollapsePanelEvent, cx| cx.notify(),
                )
                .detach();
                ToolPanel {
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
                    panel,
                }
            });
        entry.last_used = std::time::Instant::now();
        if entry.signature != signature || entry.theme != theme {
            let presentation = tool_presentation(record);
            let result: SharedString = presentation.body.into();
            let command_output = matches!(
                record.call.name.as_str(),
                "run_command" | "command_poll" | "command_stop"
            )
            .then(|| crate::command_output::Output::parse(&result, theme));
            let cmd_scroll = entry.cmd_scroll.clone();
            let result_scroll = entry.output_scroll.clone();
            let output_scrollbar = entry.output_scrollbar.clone();
            let diff_scroll = entry.diff_scroll.clone();
            if record.result == "执行中…" {
                scroll_follow::follow_if_at_bottom(&result_scroll);
            }
            let change = record.change.clone();
            let nested = record.nested_tools.clone();
            let db_record = (record.call.name.starts_with("glint_db_") && tool_succeeded(record))
                .then(|| record.clone());
            let schedule_memory_record = ((record.call.name.starts_with("schedule_")
                || record.call.name.starts_with("memory_"))
                && tool_succeeded(record))
            .then(|| record.clone());
            let skill_record = (matches!(record.call.name.as_str(), "skill_list" | "skill_read")
                && tool_succeeded(record))
            .then(|| record.clone());
            let session_record = (matches!(
                record.call.name.as_str(),
                "session_search" | "session_read" | "session_changes" | "session_trajectory"
            ) && tool_succeeded(record))
            .then(|| record.clone());
            let api_record = (record.call.name.starts_with("glint_")
                && !record.call.name.starts_with("glint_db_")
                && !record.call.name.starts_with("glint_review_")
                && tool_succeeded(record))
            .then(|| record.clone());
            let web_search_record = (record.call.name == "web_search" && tool_succeeded(record))
                .then(|| record.clone());
            let web_search_parsed = web_search_record
                .as_ref()
                .and_then(crate::web_search_tool_ui::parse_web_search);
            if let Some(parsed) = &web_search_parsed {
                let urls = crate::web_search_tool_ui::favicon_urls(parsed);
                if !urls.is_empty() {
                    pending_favicons = Some((urls, entry.panel.downgrade()));
                }
            }
            // A running call with nothing to show yet renders a skeleton where
            // the "waiting for the tool" placeholder sentence used to sit.
            let pending_body = record.result == "执行中…"
                && record
                    .live_output
                    .as_ref()
                    .is_none_or(|output| output.trim().is_empty());
            let pending_id = format!("tool-pending:{}", record.call.id);
            let script = if record.call.name == "code_mode" {
                record.call.arguments["code"].as_str().map(|source| {
                    let text: SharedString = source.to_owned().into();
                    cx.new(|cx| {
                        gpui_glint::components::CodeCard::new(cx, "javascript", text)
                            .show_header(false)
                            .read_only(true)
                            .viewport()
                            .soft_wrap(true)
                    })
                })
            } else {
                None
            };
            let output_cards = (record.call.name == "code_mode" && !pending_body).then(|| {
                code_mode_output_sections(&record.result)
                    .into_iter()
                    .map(|(label, text, language)| {
                        let height =
                            (text.lines().take(10).count().max(1) as f32 * 21. + 16.).min(226.);
                        let card = (!text.is_empty()).then(|| {
                            cx.new(|cx| {
                                gpui_glint::components::CodeCard::new(cx, language, text)
                                    .show_header(false)
                                    .read_only(true)
                                    .viewport()
                                    .soft_wrap(true)
                            })
                        });
                        (label, card, height)
                    })
                    .collect::<Vec<_>>()
            });
            let output_panel = output_cards.map(|cards| {
                let output_scroll = entry.output_scroll.clone();
                let output = entry
                    .output_panel
                    .get_or_insert_with(|| cx.new(|_| CollapsePanel::new("返回值").compact()));
                output.update(cx, |panel, cx| {
                    panel.set_content(
                        move |_, _| {
                            code_mode_result_view(&cards, theme, &output_scroll).into_any_element()
                        },
                        cx,
                    );
                });
                output.clone()
            });
            let source_height = record.call.arguments["code"]
                .as_str()
                .map(|code| (code.lines().take(10).count().max(1) as f32 * 21. + 16.).min(240.))
                .unwrap_or(64.);
            let task_panel = (record.call.name == "code_mode").then(|| {
                let task_script = script.clone();
                let task_output_panel = output_panel.clone();
                let task_pending_id = pending_id.clone();
                let task_result = result.clone();
                let task = entry.task_panel.get_or_insert_with(|| {
                    let panel = cx.new(|cx| {
                        let mut panel = CollapsePanel::new("编排任务")
                            .icon(Icon::Code)
                            .compact();
                        panel.set_expanded(true, cx);
                        panel
                    });
                    cx.subscribe(
                        &panel,
                        |_, _, _: &gpui_glint::components::CollapsePanelEvent, cx| cx.notify(),
                    )
                    .detach();
                    panel
                });
                task.update(cx, |panel, cx| {
                    panel.set_content(
                        move |_, _| {
                            div()
                                .w_full()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap_3()
                                .when_some(task_script.clone(), |body, card| {
                                    body.child(
                                        div()
                                            .id("code-mode-source")
                                            .debug_selector(|| "code-mode-source".into())
                                            .h(px(source_height))
                                            .flex_shrink_0()
                                            .overflow_hidden()
                                            .rounded(px(8.))
                                            .child(card),
                                    )
                                })
                                .child(if let Some(output_panel) = &task_output_panel {
                                    div()
                                        .debug_selector(|| "code-mode-result-toggle".into())
                                        .child(output_panel.clone())
                                        .into_any_element()
                                } else if pending_body {
                                    div()
                                        .w_full()
                                        .py_1()
                                        .child(pending_skeleton(task_pending_id.clone(), theme))
                                        .into_any_element()
                                } else {
                                    div()
                                        .text_size(px(12.))
                                        .child(task_result.clone())
                                        .into_any_element()
                                })
                                .into_any_element()
                        },
                        cx,
                    );
                });
                task.clone()
            });
            let weak = cx.entity().downgrade();
            let scope = format!("{key}:tool:{}", record.call.id);
            let preview_root = self.history.active().project.clone();
            let preview_workspace = cx.entity().downgrade();
            let is_run_command = record.call.name == "run_command";
            let raw_cmd = command_text(&record.call);
            let cmd_prompt = format_command_prompt(&record.call, preview_root.as_deref());
            let operation_title = match record.call.name.as_str() {
                "run_command" | "command_poll" | "command_stop" => "Shell",
                "code_mode" => "JavaScript",
                name => name,
            }
            .to_owned();
            let status_animation_id = SharedString::from(format!("tool-status:{}", record.call.id));
            use gpui_glint::components::StatusTone;
            let (status_icon, status_label, status_tone) = if record.result == "执行中…" {
                (Icon::Spinner, "执行中", StatusTone::Accent)
            } else if record.result == "正在生成参数…" {
                (Icon::Clock, "准备中", StatusTone::Accent)
            } else if record.result.starts_with("未执行：") {
                (Icon::Pause, "未执行", StatusTone::Warning)
            } else if record.result.starts_with("调用已中断：") {
                (Icon::Pause, "已中断", StatusTone::Warning)
            } else if tool_succeeded(record) {
                (Icon::CheckCircle, "成功", StatusTone::Success)
            } else {
                (Icon::Close, "失败", StatusTone::Danger)
            };
            let is_code_mode = record.call.name == "code_mode";
            entry.panel.update(cx, |panel, cx| {
                panel.set_expandable(!is_file_op, cx);
                panel.set_icon(if is_file_op { None } else { Some(presentation.icon) }, cx);
                panel.set_summary(presentation.summary.clone(), cx);
                if is_edit {
                    let path_str = record.call.arguments["path"]
                        .as_str()
                        .or_else(|| record.call.arguments["file"].as_str())
                        .or_else(|| record.change.as_ref().map(|c| c.label.as_str()))
                        .unwrap_or("")
                        .to_owned();
                    let path_buf = record
                        .change
                        .as_ref()
                        .map(|c| c.path.clone())
                        .unwrap_or_else(|| PathBuf::from(&path_str));
                    let file_display_name = std::path::Path::new(&path_str)
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or(&path_str)
                        .to_owned();
                    let file_icon = gpui_glint::components::Icon::for_file_name(&path_str);
                    let icon_color = file_icon_color(&path_str);
                    let root = preview_root.clone();
                    let workspace = preview_workspace.clone();

                    let status_label = if record.result == "执行中…" {
                        "正在编辑"
                    } else if !tool_succeeded(record) {
                        "编辑失败"
                    } else {
                        "已编辑"
                    };

                    let diff_stats = record.change.as_ref().map(|change| {
                        (change.added, change.removed)
                    });
                    let record_change = record.change.clone();

                    let diff_colors = gpui_glint::components::DiffColors::for_theme(theme);

                    panel.set_summary_content(
                        move |_, _| {
                            let path_buf = path_buf.clone();
                            let root = root.clone();
                            let workspace = workspace.clone();
                            let record_change = record_change.clone();
                            div()
                                .w_full()
                                .min_w_0()
                                .flex()
                                .items_center()
                                .gap(px(8.))
                                .child(
                                    div()
                                        .flex_shrink_0()
                                        .text_size(px(13.))
                                        .text_color(rgb(p.text_muted))
                                        .child(status_label),
                                )
                                .child(
                                    div()
                                        .id("tool-file-preview-link")
                                        .debug_selector(|| "tool-file-preview-link".into())
                                        .flex()
                                        .items_center()
                                        .gap(px(5.))
                                        .min_w_0()
                                        .px(px(6.))
                                        .py(px(2.))
                                        .rounded(px(6.))
                                        .cursor_pointer()
                                        .hover(move |style| style.bg(rgb(p.surface_subtle)))
                                        .child(
                                            div()
                                                .flex_shrink_0()
                                                .when_some(icon_color, |d, c| d.text_color(rgb(c)))
                                                .child(file_icon.render(14.)),
                                        )
                                        .child(
                                            div()
                                                .min_w_0()
                                                .truncate()
                                                .text_color(rgb(p.text_muted))
                                                .child(file_display_name.clone()),
                                        )
                                        .on_click({
                                            let path = path_buf.clone();
                                            let root = root.clone();
                                            let workspace = workspace.clone();
                                            move |_, _, cx| {
                                                cx.stop_propagation();
                                                let _ = workspace.update(cx, |this, cx| {
                                                    this.preview_changed_file(
                                                        &path,
                                                        root.clone(),
                                                        cx,
                                                    )
                                                });
                                            }
                                        }),
                                )
                                .when_some(diff_stats, |row, (adds, dels)| {
                                    row.child(
                                        div()
                                            .id("tool-file-diff-link")
                                            .debug_selector(|| "tool-file-diff-link".into())
                                            .flex()
                                            .items_center()
                                            .gap(px(4.))
                                            .flex_shrink_0()
                                            .cursor_pointer()
                                            .hover(|style| style.opacity(0.75))
                                            .when(adds > 0 || dels == 0, |r| {
                                                r.child(
                                                    div()
                                                        .text_size(px(13.))
                                                        .font_weight(gpui::FontWeight::MEDIUM)
                                                        .text_color(rgb(diff_colors.added_marker))
                                                        .child(format!("+{adds}")),
                                                )
                                            })
                                            .when(dels > 0, |r| {
                                                r.child(
                                                    div()
                                                        .text_size(px(13.))
                                                        .font_weight(gpui::FontWeight::MEDIUM)
                                                        .text_color(rgb(diff_colors.deleted_marker))
                                                        .child(format!("-{dels}")),
                                                )
                                            })
                                            .on_click(move |_, _, cx| {
                                                cx.stop_propagation();
                                                let _ = workspace.update(cx, |this, cx| {
                                                    if let Some(change) = record_change.clone() {
                                                        this.open_single_edit(change, cx);
                                                    } else {
                                                        this.open_edits(Some(path_buf.clone()), cx);
                                                    }
                                                });
                                            }),
                                    )
                                })
                                .into_any_element()
                        },
                        cx,
                    );
                } else if is_read {
                    let path_str = record.call.arguments["path"]
                        .as_str()
                        .or_else(|| record.call.arguments["file"].as_str())
                        .unwrap_or("")
                        .to_owned();
                    let file_display_name = std::path::Path::new(&path_str)
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or(&path_str)
                        .to_owned();
                    let file_icon = gpui_glint::components::Icon::for_file_name(&path_str);
                    let icon_color = file_icon_color(&path_str);
                    let root = preview_root.clone();
                    let workspace = preview_workspace.clone();

                    let status_label = if record.result == "执行中…" {
                        "正在分析"
                    } else if !tool_succeeded(record) {
                        "分析失败"
                    } else {
                        "已分析"
                    };

                    let line_range = read_file_line_range(record);
                    let (target_str, line_label) = if let Some((start, end)) = line_range {
                        let label = if start == end {
                            format!("#L{start}")
                        } else {
                            format!("#L{start}-{end}")
                        };
                        (format!("{path_str}{label}"), Some(label))
                    } else {
                        (path_str.clone(), None)
                    };

                    panel.set_summary_content(
                        move |_, _| {
                            let target_str = target_str.clone();
                            let root = root.clone();
                            let workspace = workspace.clone();
                            div()
                                .w_full()
                                .min_w_0()
                                .flex()
                                .items_center()
                                .gap(px(8.))
                                .child(
                                    div()
                                        .flex_shrink_0()
                                        .text_size(px(13.))
                                        .text_color(rgb(p.text_muted))
                                        .child(status_label),
                                )
                                .child(
                                    div()
                                        .id("tool-file-read-link")
                                        .debug_selector(|| "tool-file-read-link".into())
                                        .flex()
                                        .items_center()
                                        .gap(px(5.))
                                        .min_w_0()
                                        .px(px(6.))
                                        .py(px(2.))
                                        .rounded(px(6.))
                                        .cursor_pointer()
                                        .hover(move |style| style.bg(rgb(p.surface_subtle)))
                                        .child(
                                            div()
                                                .flex_shrink_0()
                                                .when_some(icon_color, |d, c| d.text_color(rgb(c)))
                                                .child(file_icon.render(14.)),
                                        )
                                        .child(
                                            div()
                                                .min_w_0()
                                                .truncate()
                                                .text_color(rgb(p.text_muted))
                                                .child(file_display_name.clone()),
                                        )
                                        .when_some(line_label.clone(), |row, label| {
                                            row.child(
                                                div()
                                                    .flex_shrink_0()
                                                    .text_color(rgb(p.text_muted))
                                                    .child(label),
                                            )
                                        })
                                        .on_click(move |_, _, cx| {
                                            cx.stop_propagation();
                                            let _ = workspace.update(cx, |this, cx| {
                                                this.preview_file_target(
                                                    &target_str,
                                                    root.clone(),
                                                    cx,
                                                );
                                            });
                                        }),
                                )
                                .into_any_element()
                        },
                        cx,
                    );
                } else if record.call.name == "run_command" && record.result == "执行中…" {
                    let anchor = self.memory_runtime.repository.anchor.clone();
                    let session = self.history.active;
                    let call_id = record.call.id.clone();
                    let summary = presentation.summary.clone();
                    let host = weak.clone();
                    panel.set_summary_content(
                        move |_, _| {
                            let cancelling =
                                crate::command_runner::call_cancelling(&anchor, session, &call_id);
                            let anchor = anchor.clone();
                            let call_id = call_id.clone();
                            let host = host.clone();
                            div()
                                .w_full()
                                .min_w_0()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(div().flex_1().min_w_0().truncate().child(summary.clone()))
                                .child(
                                    div()
                                        .id("stop-running-command")
                                        .debug_selector(|| "stop-running-command".into())
                                        .flex_shrink_0()
                                        .px_2()
                                        .py_1()
                                        .rounded(px(5.))
                                        .cursor_pointer()
                                        .text_size(px(11.))
                                        .text_color(rgb(p.text_muted))
                                        .child(if cancelling {
                                            "正在终止…"
                                        } else {
                                            "终止"
                                        })
                                        .on_click(move |_, _, cx| {
                                            cx.stop_propagation();
                                            let accepted = crate::command_runner::cancel_call(
                                                &anchor, session, &call_id,
                                            );
                                            let _ = host.update(cx, |this, cx| {
                                                if !accepted {
                                                    this.git_ui.toasts.update(cx, |toasts, cx| {
                                                        toasts.push(
                                                            gpui_glint::components::Toast::new(
                                                                "命令尚未启动或已经结束",
                                                            )
                                                            .description(
                                                                "若命令刚开始，请稍后重试。",
                                                            ),
                                                            cx,
                                                        );
                                                    });
                                                }
                                                cx.notify();
                                            });
                                        }),
                                )
                                .into_any_element()
                        },
                        cx,
                    );
                } else if let Some(parsed) = web_search_parsed.clone() {
                    let summary = presentation.summary.clone();
                    panel.set_summary_content(
                        move |_, _| {
                            div()
                                .w_full()
                                .min_w_0()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(div().flex_1().min_w_0().truncate().child(summary.clone()))
                                .when_some(
                                    crate::web_search_tool_ui::render_site_avatar_group(
                                        &parsed.items,
                                        20.,
                                        6,
                                        p.canvas,
                                        theme,
                                    ),
                                    |row, group| row.child(group),
                                )
                                .into_any_element()
                        },
                        cx,
                    );
                }
                panel.set_content(
                    move |_, cx| {
                        if is_run_command {
                            let styled_cmd =
                                highlight_command_line(&cmd_prompt, &raw_cmd, theme);
                            let cmd_to_copy = raw_cmd.clone();
                            let host = weak.clone();
                            let (header_bg, body_bg) = if theme.is_dark() {
                                (p.panel, p.canvas)
                            } else {
                                (p.panel, p.surface)
                            };
                            return div()
                                .id("command-card")
                                .debug_selector(|| "command-card".into())
                                .w_full()
                                .min_w_0()
                                .flex_shrink_0()
                                .flex()
                                .flex_col()
                                .rounded(px(8.))
                                .border_1()
                                .border_color(rgb(p.border))
                                .bg(rgb(body_bg))
                                .overflow_hidden()
                                .child(
                                    div()
                                        .id("command-card-header")
                                        .debug_selector(|| "command-card-header".into())
                                        .w_full()
                                        .min_w_0()
                                        .flex_shrink_0()
                                        .flex()
                                        .items_start()
                                        .justify_between()
                                        .gap(px(8.))
                                        .px_3()
                                        .py(px(8.))
                                        .border_b_1()
                                        .border_color(rgb(p.border))
                                        .bg(rgb(header_bg))
                                        .child(
                                            div()
                                                .id("command-card-cmd-scroll")
                                                .relative()
                                                .flex_1()
                                                .min_w_0()
                                                .max_h(px(140.))
                                                .overflow_y_scroll()
                                                .track_scroll(&cmd_scroll)
                                                .chain_scroll_y(&cmd_scroll)
                                                .font_family(gpui_glint::code_font::family())
                                                .text_size(px(12.))
                                                .line_height(px(19.))
                                                .child(
                                                    div()
                                                        .w_full()
                                                        .min_w_0()
                                                        .child(styled_cmd),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .id("command-card-copy-btn")
                                                .debug_selector(|| {
                                                    "command-card-copy-btn".into()
                                                })
                                                .flex_shrink_0()
                                                .p(px(3.))
                                                .rounded(px(4.))
                                                .cursor_pointer()
                                                .text_color(rgb(p.text_muted))
                                                .hover(|s| {
                                                    s.text_color(rgb(p.text))
                                                        .bg(rgb(p.surface_subtle))
                                                })
                                                .child(Icon::Copy.render(13.))
                                                .on_click(move |_, _, cx| {
                                                    cx.stop_propagation();
                                                    cx.write_to_clipboard(
                                                        gpui::ClipboardItem::new_string(
                                                            cmd_to_copy.clone(),
                                                        ),
                                                    );
                                                    let _ = host.update(cx, |this, cx| {
                                                        this.git_ui.toasts.update(
                                                            cx,
                                                            |toasts, cx| {
                                                                toasts.push(
                                                                    gpui_glint::components::Toast::new(
                                                                        "已复制命令",
                                                                    ),
                                                                    cx,
                                                                );
                                                            },
                                                        );
                                                    });
                                                }),
                                        ),
                                )
                                .child(
                                    div()
                                        .relative()
                                        .w_full()
                                        .min_w_0()
                                        .flex_shrink_0()
                                        .child(
                                            div()
                                                .id("tool-output")
                                                .debug_selector(|| "tool-output".into())
                                                .w_full()
                                                .min_w_0()
                                                .max_h(px(320.))
                                                .relative()
                                                .overflow_y_scroll()
                                                .track_scroll(&result_scroll)
                                                .text_size(px(12.))
                                                .line_height(px(20.))
                                                .font_family(gpui_glint::code_font::family())
                                                .text_color(rgb(p.text_muted))
                                                .child(
                                                    div()
                                                        .w_full()
                                                        .min_w_0()
                                                        .pl_3()
                                                        .pr(px(16.))
                                                        .py(px(10.))
                                                        .child(
                                                            if pending_body {
                                                                div()
                                                                    .py_1()
                                                                    .child(pending_skeleton(
                                                                        pending_id.clone(),
                                                                        theme,
                                                                    ))
                                                                    .into_any_element()
                                                            } else if let Some(output) =
                                                                &command_output
                                                            {
                                                                output.render().into_any_element()
                                                            } else {
                                                                div()
                                                                    .child(result.clone())
                                                                    .into_any_element()
                                                            },
                                                        ),
                                                )
                                                .child(crate::command_output::scroll_guard(
                                                    &result_scroll,
                                                    20.,
                                                )),
                                        )
                                        .child(
                                            gpui_glint::components::ScrollFade::new(p.surface)
                                                .from_scroll(&result_scroll)
                                                .height(16.)
                                                .render(),
                                        )
                                        .child(tool_output_scrollbar(
                                            &result_scroll,
                                            &output_scrollbar,
                                            theme,
                                        )),
                                )
                                .into_any_element();
                        }
                        let body = (|| {
                            if task_panel.is_some() || !nested.is_empty() {
                                return weak
                                    .update(cx, |this, cx| {
                                        div()
                                            .w_full()
                                            .min_w_0()
                                            .flex()
                                            .flex_col()
                                            .gap_1()
                                            .when_some(task_panel.clone(), |body, task| {
                                                body.child(
                                                    div()
                                                        .debug_selector(|| {
                                                            "code-mode-task-item".into()
                                                        })
                                                        .child(task),
                                                )
                                            })
                                            .children(
                                                nested.iter().map(|record| {
                                                    this.tool_panel(&scope, record, cx)
                                                }),
                                            )
                                            .into_any_element()
                                    })
                                    .unwrap_or_else(|_| div().into_any_element());
                            }
                            if let Some(change) = &change {
                                return weak
                                    .update(cx, |this, cx| {
                                        div()
                                            .w_full()
                                            .min_w_0()
                                            .flex()
                                            .flex_col()
                                            .gap_2()
                                            .child(
                                                div()
                                                    .id("tool-edit-diff")
                                                    .max_h(px(360.))
                                                    .overflow_y_scroll()
                                                    .track_scroll(&diff_scroll)
                                                    .chain_scroll_y(&diff_scroll)
                                                    .child(this.edit_diff(&scope, change, cx)),
                                            )
                                            .into_any_element()
                                    })
                                    .unwrap_or_else(|_| div().into_any_element());
                            }
                            if !pending_body
                                && let Some(db_preview) = db_record
                                    .as_ref()
                                    .and_then(|rec| crate::db_tool_ui::render_db_tool_preview(rec, theme))
                            {
                                return db_preview;
                            }
                            if !pending_body
                                && let Some(sm_preview) = schedule_memory_record.as_ref().and_then(
                                    |rec| {
                                        crate::schedule_memory_tool_ui::render_schedule_memory_preview(
                                            rec,
                                            &result_scroll,
                                            &output_scrollbar,
                                            theme,
                                        )
                                    },
                                )
                            {
                                return sm_preview;
                            }
                            if !pending_body
                                && let Some(skill_preview) = skill_record.as_ref().and_then(|rec| {
                                    crate::skill_tool_ui::render_skill_tool_preview(
                                        rec,
                                        &result_scroll,
                                        &output_scrollbar,
                                        theme,
                                    )
                                })
                            {
                                return skill_preview;
                            }
                            if !pending_body
                                && let Some(session_preview) =
                                    session_record.as_ref().and_then(|rec| {
                                        crate::session_tool_ui::render_session_tool_preview(
                                            rec,
                                            &result_scroll,
                                            &output_scrollbar,
                                            theme,
                                        )
                                    })
                            {
                                return session_preview;
                            }
                            if !pending_body
                                && let Some(api_preview) = api_record.as_ref().and_then(|rec| {
                                    crate::api_tool_ui::render_api_tool_preview(
                                        rec,
                                        &result_scroll,
                                        &output_scrollbar,
                                        theme,
                                    )
                                })
                            {
                                return api_preview;
                            }
                            if !pending_body
                                && let Some(ws_preview) = web_search_record.as_ref().and_then(
                                    |rec| {
                                        crate::web_search_tool_ui::render_web_search_tool_preview(
                                            rec,
                                            &result_scroll,
                                            &output_scrollbar,
                                            theme,
                                        )
                                    },
                                )
                            {
                                return ws_preview;
                            }
                            div()
                                .relative()
                                .w_full()
                                .min_w_0()
                                .flex_shrink_0()
                                .child(
                                    div()
                                        .id("tool-output")
                                        .debug_selector(|| "tool-output".into())
                                        .w_full()
                                        .min_w_0()
                                        .max_h(px(320.))
                                        .relative()
                                        .overflow_y_scroll()
                                        .track_scroll(&result_scroll)
                                        .text_size(px(12.))
                                        .line_height(px(20.))
                                        .font_family(gpui_glint::code_font::family())
                                        .text_color(rgb(p.text_muted))
                                        .child(div().w_full().min_w_0().pr(px(14.)).child(
                                            if pending_body {
                                                div()
                                                    .py_1()
                                                    .child(pending_skeleton(
                                                        pending_id.clone(),
                                                        theme,
                                                    ))
                                                    .into_any_element()
                                            } else if let Some(output) = &command_output {
                                                output.render().into_any_element()
                                            } else {
                                                div().child(result.clone()).into_any_element()
                                            },
                                        ))
                                        .child(crate::command_output::scroll_guard(
                                            &result_scroll,
                                            20.,
                                        )),
                                )
                                .child(tool_output_scrollbar(
                                    &result_scroll,
                                    &output_scrollbar,
                                    theme,
                                ))
                                .into_any_element()
                        })();
                        if is_code_mode {
                            return body;
                        }
                        gpui_glint::components::OperationPanel::new(operation_title.clone())
                            .child(body)
                            .status(status_icon, status_label)
                            .status_tone(status_tone)
                            .status_animation_id(status_animation_id.clone())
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
            self.prune_tool_panels(&mut cache, &panel_key);
        }
        drop(cache);
        if let Some((urls, panel_weak)) = pending_favicons {
            crate::web_search_tool_ui::ensure_favicons_loaded(urls, panel_weak, cx);
        }
        panel
    }
}
