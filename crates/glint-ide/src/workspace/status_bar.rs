//! Bottom workspace status bar (breadcrumbs, diagnostics, cursor, branch, notifications).

use super::*;

impl ProjectFiles {
    pub fn set_external_status_bar(&mut self, external: bool) {
        self.external_status_bar = external;
    }

    pub fn status_bar(
        &self,
        cx: &mut Context<Self>,
    ) -> gpui_glint::components::WorkspaceStatusBar {
        let t = self.theme(cx).tokens();
        let mut cursor_label: Option<String> = None;
        let mut eol_label: Option<&'static str> = None;
        let mut lang_label: Option<&'static str> = None;

        let root_prefix = self
            .root
            .as_ref()
            .map(|r| r.to_string_lossy().into_owned());
        let active_path_and_is_file = self
            .active
            .and_then(|idx| self.documents.get(idx))
            .map(|doc| (self.resolve_preview_path(&doc.path), true))
            .or_else(|| root_prefix.clone().map(|r| (r, false)));
        self.status_breadcrumb.update(cx, |b, cx| {
            b.set_root_prefix(root_prefix.clone(), cx);
            if let Some((path, is_file)) = active_path_and_is_file {
                b.set_path(path, is_file, cx);
            } else {
                b.set_path(String::new(), false, cx);
            }
        });

        if let Some(doc) = self.active.and_then(|idx| self.documents.get(idx)) {
            if let DocumentView::File(view) = &doc.view {
                let source = view.read(cx).current_content(cx);
                let offset = view.read(cx).cursor_offset(cx).unwrap_or(0).min(source.len());
                let prefix = &source[..offset];
                let line = prefix.bytes().filter(|&b| b == b'\n').count() + 1;
                let col = prefix
                    .rsplit_once('\n')
                    .map(|(_, tail)| tail.chars().count() + 1)
                    .unwrap_or_else(|| prefix.chars().count() + 1);
                cursor_label = Some(format!("{line}:{col}"));
                eol_label = Some(if source.contains("\r\n") { "CRLF" } else { "LF" });
                lang_label = Some(
                    match Path::new(&doc.path)
                        .extension()
                        .and_then(|e| e.to_str())
                        .map(|s| s.to_ascii_lowercase())
                        .as_deref()
                    {
                        Some("go") => "Go",
                        Some("rs") => "Rust",
                        Some("ts") | Some("tsx") => "TypeScript",
                        Some("js") | Some("jsx") | Some("mjs") => "JavaScript",
                        Some("py") => "Python",
                        Some("md") | Some("markdown") => "Markdown",
                        Some("json") => "JSON",
                        Some("toml") => "TOML",
                        Some("yaml") | Some("yml") => "YAML",
                        Some("sql") => "SQL",
                        Some("html") | Some("htm") => "HTML",
                        Some("css") | Some("scss") => "CSS",
                        Some("sh") | Some("bash") | Some("zsh") => "Shell",
                        Some("c") | Some("h") => "C",
                        Some("cc") | Some("cpp") | Some("hpp") => "C++",
                        Some("java") => "Java",
                        Some("kt") => "Kotlin",
                        Some("xidl") => "XIDL",
                        _ => "Plain Text",
                    },
                );
            }
        }

        let breadcrumbs = self.status_breadcrumb.clone();

        let lsp_enabled = crate::settings::active_feature_toggles(cx).lsp_enabled;
        let (errs, warns) = self.lsp_view.read(cx).diagnostic_counts();
        let branch = (!self.branch_history.current_branch.is_empty())
            .then(|| self.branch_history.current_branch.clone());

        let mut right = div().flex_shrink_0().flex().items_center().gap_3();

        if lsp_enabled && (errs > 0 || warns > 0) {
            right = right.child(
                div()
                    .id("status-bar-diagnostics")
                    .px_1p5()
                    .py(px(1.))
                    .rounded(px(4.))
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .hover(|s| s.bg(rgb(t.surface_hover)))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.lsp_view.update(cx, |view, cx| view.toggle_problems(cx));
                        cx.notify();
                    }))
                    .when(errs > 0, |el| {
                        el.child(div().text_color(rgb(t.danger)).child(format!("✕ {errs}")))
                    })
                    .when(warns > 0, |el| {
                        el.child(div().text_color(rgb(t.warning)).child(format!("△ {warns}")))
                    }),
            );
        }

        let test_count = self
            .active_file_tests(cx)
            .map(|(_, tests)| tests.len())
            .unwrap_or(0);
        if self.p2.test_panel_open || test_count > 0 {
            let label = if test_count > 0 {
                format!("单测({test_count})")
            } else {
                "单测".to_owned()
            };
            let active = self.p2.test_panel_open;
            right = right.child(
                div()
                    .id("status-bar-tests")
                    .px_1p5()
                    .py(px(1.))
                    .rounded(px(4.))
                    .cursor_pointer()
                    .text_color(rgb(if active { t.accent } else { t.text_muted }))
                    .when(active, |el| el.bg(rgb(t.surface_hover)))
                    .hover(|s| s.bg(rgb(t.surface_hover)).text_color(rgb(t.text)))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.p2.test_panel_open = !this.p2.test_panel_open;
                        cx.notify();
                    }))
                    .child(label),
            );
        }

        if self.p2.blame_enabled {
            right = right.child(
                div()
                    .id("status-bar-blame")
                    .px_1p5()
                    .py(px(1.))
                    .rounded(px(4.))
                    .cursor_pointer()
                    .bg(rgb(t.surface_hover))
                    .text_color(rgb(t.accent))
                    .hover(|s| s.opacity(0.85))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.toggle_git_blame(cx);
                    }))
                    .child("Blame"),
            );
        }

        if let Some(pos) = cursor_label {
            right = right.child(div().text_color(rgb(t.text_muted)).child(pos));
        }
        if let Some(eol) = eol_label {
            right = right.child(div().text_color(rgb(t.text_muted)).child(eol));
        }
        if lang_label.is_some() {
            right = right.child(div().text_color(rgb(t.text_muted)).child("UTF-8"));
        }
        if let Some(lang) = lang_label {
            right = right.child(div().text_color(rgb(t.text_muted)).child(lang));
        }
        if let Some(lsp_servers) = self.render_language_servers_status(cx) {
            right = right.child(lsp_servers);
        }
        if let Some(branch_name) = branch {
            right = right.child(
                div()
                    .id("status-bar-branch")
                    .px_1p5()
                    .py(px(1.))
                    .rounded(px(4.))
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .gap_1()
                    .text_color(rgb(t.text_secondary))
                    .hover(|s| s.bg(rgb(t.surface_hover)).text_color(rgb(t.text)))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.toggle_branch_panel(cx);
                    }))
                    .child(
                        gpui_glint::components::Icon::GitBranch
                            .render(11.)
                            .text_color(rgb(t.accent)),
                    )
                    .child(branch_name),
            );
        }

        let unread = self.notifications.unread_count();
        let notif_open = self.notifications.open();
        let notif_color = match self.notifications.highest_unread_level() {
            Some(NotificationLevel::Error) => t.danger,
            Some(NotificationLevel::Warning) => t.warning,
            Some(NotificationLevel::Info | NotificationLevel::Success) => t.accent,
            None if notif_open => t.accent,
            None => t.text_muted,
        };
        right = right.child(
            div()
                .id("status-bar-notifications")
                .px_1p5()
                .py(px(1.))
                .rounded(px(4.))
                .cursor_pointer()
                .flex()
                .items_center()
                .gap_1()
                .text_color(rgb(notif_color))
                .when(notif_open, |el| el.bg(rgb(t.surface_hover)))
                .hover(|s| s.bg(rgb(t.surface_hover)))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.toggle_notifications_drawer(cx);
                }))
                .child(
                    gpui_glint::components::Icon::Bell
                        .render(12.)
                        .text_color(rgb(notif_color)),
                )
                .when(unread > 0, |el| {
                    el.child(
                        div()
                            .text_size(px(10.5))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(rgb(notif_color))
                            .child(unread.to_string()),
                    )
                }),
        );

        let current_symbol = self
            .active_file_path()
            .and_then(|_| self.symbol_outline.read(cx).current_symbol().cloned());
        let left = div()
            .flex_1()
            .min_w_0()
            .flex()
            .items_center()
            .gap_1()
            .overflow_hidden()
            .child(breadcrumbs)
            .when_some(current_symbol, |row, sym| {
                let outline_open = self.symbol_outline_open;
                let pill = div()
                    .id("status-bar-current-symbol")
                    .debug_selector(|| "status-bar-current-symbol".into())
                    .flex_shrink_0()
                    .max_w(px(200.))
                    .px_1p5()
                    .py(px(1.))
                    .rounded(px(4.))
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .gap_1()
                    .when(outline_open, |el| el.bg(rgb(t.surface_hover)))
                    .hover(|s| s.bg(rgb(t.surface_hover)))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.toggle_symbol_outline(cx);
                    }))
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_size(px(10.))
                            .text_color(rgb(t.accent))
                            .child(sym.kind),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_size(px(11.))
                            .text_color(rgb(if outline_open {
                                t.accent
                            } else {
                                t.text_secondary
                            }))
                            .child(sym.name),
                    );
                row.child(
                    div()
                        .flex_shrink_0()
                        .text_size(px(11.))
                        .text_color(rgb(t.text_muted))
                        .child("›"),
                )
                .child(
                    gpui_glint::components::Tooltip::new(pill, "点击切换符号大纲")
                        .theme(self.theme(cx))
                        .render(cx),
                )
            });

        gpui_glint::components::WorkspaceStatusBar::new(left, right)
    }

    pub(super) fn render_status_bar(&self, cx: &mut Context<Self>) -> gpui::Stateful<gpui::Div> {
        self.status_bar(cx)
            .render(self.theme(cx))
            .id("project-status-bar")
    }

    fn render_language_servers_status(&self, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        if self.servers.is_empty() {
            return None;
        }
        let t = self.theme(cx).tokens();
        let servers: Vec<(String, Server, ProcessState)> = self
            .servers
            .iter()
            .map(|(ext, session)| (ext.clone(), session.server.clone(), session.process_state()))
            .collect();

        let has_failed = servers
            .iter()
            .any(|(_, _, state)| matches!(state, ProcessState::Failed(_)));
        let has_starting = servers
            .iter()
            .any(|(_, _, state)| matches!(state, ProcessState::Starting));
        let has_running = servers
            .iter()
            .any(|(_, _, state)| matches!(state, ProcessState::Running(_)));

        let dot_color = if has_failed {
            t.danger
        } else if has_starting {
            t.warning
        } else if has_running {
            t.success
        } else {
            t.text_muted
        };

        let trigger_label = if servers.len() == 1 {
            format!("LSP: {}", servers[0].1.label())
        } else {
            format!("LSP: {} +{}", servers[0].1.label(), servers.len() - 1)
        };

        let open = self.lsp_host.servers_menu_open;
        let trigger = div()
            .id("status-bar-lsp-servers")
            .px_1p5()
            .py(px(1.))
            .rounded(px(4.))
            .cursor_pointer()
            .flex()
            .items_center()
            .gap_1()
            .text_color(rgb(if open { t.text } else { t.text_secondary }))
            .when(open, |el| el.bg(rgb(t.surface_hover)))
            .hover(|s| s.bg(rgb(t.surface_hover)).text_color(rgb(t.text)))
            .child(
                div()
                    .size(px(6.))
                    .rounded_full()
                    .flex_shrink_0()
                    .bg(rgb(dot_color)),
            )
            .child(trigger_label)
            .child(
                gpui_glint::components::Icon::ChevronDown
                    .render(10.)
                    .text_color(rgb(t.text_muted)),
            );

        let content = if open {
            let mut list = div().flex().flex_col().gap(px(2.)).w_full();
            for (ext, server, state) in &servers {
                let (state_dot, state_text, state_color) = match state {
                    ProcessState::Starting => (t.warning, "启动中…".to_owned(), t.warning),
                    ProcessState::Running(pid) => {
                        (t.success, format!("运行中 · PID {pid}"), t.text_muted)
                    }
                    ProcessState::Failed(err) => (t.danger, format!("异常：{err}"), t.danger),
                    ProcessState::Finished => (t.text_muted, "已停止".to_owned(), t.text_muted),
                };

                let restart_ext = ext.clone();
                let stop_ext = ext.clone();
                let weak_restart = cx.entity().downgrade();
                let weak_stop = cx.entity().downgrade();

                let row = div()
                    .id(SharedString::from(format!("status-bar-lsp-row-{ext}")))
                    .px_2()
                    .py_1p5()
                    .rounded(px(6.))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .hover(|s| s.bg(rgb(t.surface_hover)))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_1p5()
                                    .min_w_0()
                                    .child(
                                        div()
                                            .size(px(6.))
                                            .rounded_full()
                                            .flex_shrink_0()
                                            .bg(rgb(state_dot)),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(12.))
                                            .font_weight(gpui::FontWeight::MEDIUM)
                                            .text_color(rgb(t.text))
                                            .truncate()
                                            .child(server.label().to_owned()),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(10.5))
                                            .text_color(rgb(t.text_muted))
                                            .truncate()
                                            .child(server.binary().to_owned()),
                                    ),
                            )
                            .child(
                                div()
                                    .pl(px(12.))
                                    .text_size(px(11.))
                                    .text_color(rgb(state_color))
                                    .truncate()
                                    .child(state_text),
                            ),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .gap_1()
                            .child(
                                div()
                                    .id(SharedString::from(format!(
                                        "status-bar-lsp-restart-{ext}"
                                    )))
                                    .px_1p5()
                                    .py(px(3.))
                                    .rounded(px(4.))
                                    .cursor_pointer()
                                    .flex()
                                    .items_center()
                                    .gap_1()
                                    .text_size(px(11.))
                                    .text_color(rgb(t.text_secondary))
                                    .hover(|s| s.bg(rgb(t.surface_subtle)).text_color(rgb(t.text)))
                                    .on_click(move |_, _, cx| {
                                        cx.stop_propagation();
                                        let ext = restart_ext.clone();
                                        let _ = weak_restart.update(cx, |this, cx| {
                                            this.lsp_host.servers_menu_open = false;
                                            this.restart_language_server(&ext, cx);
                                        });
                                    })
                                    .child(gpui_glint::components::Icon::Refresh.render(11.))
                                    .child("重启"),
                            )
                            .child(
                                div()
                                    .id(SharedString::from(format!("status-bar-lsp-stop-{ext}")))
                                    .px_1p5()
                                    .py(px(3.))
                                    .rounded(px(4.))
                                    .cursor_pointer()
                                    .flex()
                                    .items_center()
                                    .gap_1()
                                    .text_size(px(11.))
                                    .text_color(rgb(t.text_secondary))
                                    .hover(|s| {
                                        s.bg(rgb(t.surface_subtle)).text_color(rgb(t.danger))
                                    })
                                    .on_click(move |_, _, cx| {
                                        cx.stop_propagation();
                                        let ext = stop_ext.clone();
                                        let _ = weak_stop.update(cx, |this, cx| {
                                            this.stop_language_server(&ext, cx);
                                        });
                                    })
                                    .child(gpui_glint::components::Icon::Close.render(11.))
                                    .child("关闭"),
                            ),
                    );
                list = list.child(row);
            }

            if servers.len() > 1 {
                let weak_restart_all = cx.entity().downgrade();
                let weak_stop_all = cx.entity().downgrade();
                list = list
                    .child(div().h(px(1.)).bg(rgb(t.border)).my(px(4.)))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_1()
                            .child(
                                div()
                                    .id("status-bar-lsp-restart-all")
                                    .flex_1()
                                    .px_2()
                                    .py_1()
                                    .rounded(px(5.))
                                    .cursor_pointer()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .gap_1()
                                    .text_size(px(11.5))
                                    .text_color(rgb(t.text_secondary))
                                    .hover(|s| s.bg(rgb(t.surface_hover)).text_color(rgb(t.text)))
                                    .on_click(move |_, _, cx| {
                                        cx.stop_propagation();
                                        let _ = weak_restart_all.update(cx, |this, cx| {
                                            this.lsp_host.servers_menu_open = false;
                                            this.restart_all_language_servers(cx);
                                        });
                                    })
                                    .child(gpui_glint::components::Icon::Refresh.render(11.5))
                                    .child("重启全部"),
                            )
                            .child(
                                div()
                                    .id("status-bar-lsp-stop-all")
                                    .flex_1()
                                    .px_2()
                                    .py_1()
                                    .rounded(px(5.))
                                    .cursor_pointer()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .gap_1()
                                    .text_size(px(11.5))
                                    .text_color(rgb(t.text_secondary))
                                    .hover(|s| {
                                        s.bg(rgb(t.surface_hover)).text_color(rgb(t.danger))
                                    })
                                    .on_click(move |_, _, cx| {
                                        cx.stop_propagation();
                                        let _ = weak_stop_all.update(cx, |this, cx| {
                                            this.stop_all_language_servers(cx);
                                        });
                                    })
                                    .child(gpui_glint::components::Icon::Close.render(11.5))
                                    .child("关闭全部"),
                            ),
                    );
            }

            list.into_any_element()
        } else {
            div().into_any_element()
        };

        let weak = cx.entity().downgrade();
        Some(
            gpui_glint::components::Popover::new("status-bar-lsp-popover", trigger, content)
                .open(open)
                .above_trigger()
                .width(296.)
                .trigger_height(20.)
                .gap(6.)
                .padding(6.)
                .theme(self.theme(cx))
                .on_open_change(move |next, _window, cx| {
                    let _ = weak.update(cx, |this, cx| {
                        this.lsp_host.servers_menu_open = next;
                        cx.notify();
                    });
                })
                .into_any_element(),
        )
    }

}
