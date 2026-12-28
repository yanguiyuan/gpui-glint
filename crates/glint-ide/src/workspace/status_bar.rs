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
                        _ => "Plain Text",
                    },
                );
            }
        }

        let breadcrumbs = self.status_breadcrumb.clone();

        let lsp_enabled = crate::settings::active_feature_toggles(cx).lsp_enabled;
        let (errs, warns) = self.lsp_ui.diagnostics.counts();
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
                        this.lsp_ui.problems_open = !this.lsp_ui.problems_open;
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

        gpui_glint::components::WorkspaceStatusBar::new(breadcrumbs, right)
    }

    pub(super) fn render_status_bar(&self, cx: &mut Context<Self>) -> gpui::Stateful<gpui::Div> {
        self.status_bar(cx)
            .render(self.theme(cx))
            .id("project-status-bar")
    }

}
