//! P2 IDE workflows for `ProjectFiles`:
//! - Unit Test Runner & Structured Test Results Drawer (Go `Test*`, Rust `#[test]`)
//! - Inline Git Blame (Annotate) with one-click Commit Diff jump
//! - Hunk-level Stage / Unstage / Revert & side-by-side Source Edit in Worktree Diff

use super::*;
use glint_ide::{
    diff_hunk::DiffHunk,
    git_blame::{BlameLine, format_blame_annotation},
    test_runner::{
        DiscoveredTest, TestCaseStatus, TestFramework, TestRunSummary, build_test_command,
        discover_tests, parse_cargo_test_output, parse_go_test_output,
    },
};

#[derive(Default)]
pub(super) struct P2ToolsState {
    // Test runner state
    pub test_panel_open: bool,
    pub test_running: bool,
    pub test_file: Option<String>,
    pub test_framework: Option<TestFramework>,
    pub test_summary: Option<TestRunSummary>,
    pub test_error: Option<String>,
    pub test_task: Option<Task<()>>,

    // Inline Git Blame state
    pub blame_enabled: bool,
    pub blame_path: Option<String>,
    pub blame_lines: Vec<BlameLine>,
    pub blame_task: Option<Task<()>>,

    // Diff Hunk operations state
    pub hunk_cache_key: Option<(String, bool)>,
    pub hunks: Vec<DiffHunk>,
    pub hunk_task: Option<Task<()>>,
    pub hunk_action_task: Option<Task<()>>,
}

impl P2ToolsState {
    pub fn reset_project(&mut self) {
        self.test_running = false;
        self.test_file = None;
        self.test_framework = None;
        self.test_summary = None;
        self.test_error = None;
        self.test_task = None;
        self.blame_path = None;
        self.blame_lines.clear();
        self.blame_task = None;
        self.hunk_cache_key = None;
        self.hunks.clear();
        self.hunk_task = None;
        self.hunk_action_task = None;
    }
}

impl ProjectFiles {
    /// Discover Go/Rust tests in the currently active file.
    pub(super) fn active_file_tests(&self, cx: &App) -> Option<(String, Vec<DiscoveredTest>)> {
        let index = self.active?;
        let doc = self.documents.get(index)?;
        let DocumentView::File(view) = &doc.view else {
            return None;
        };
        let source = view.read(cx).current_content(cx);
        let tests = discover_tests(Path::new(&doc.path), &source);
        (!tests.is_empty()).then_some((doc.path.clone(), tests))
    }

    pub(super) fn run_unit_tests(
        &mut self,
        file_path: String,
        framework: TestFramework,
        filter: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let Some(root) = self.root.clone() else {
            return;
        };
        if ssh_project::is_remote(&root) {
            self.p2.test_error = Some("远程 SSH 项目暂不支持本地单测运行器".to_owned());
            self.p2.test_panel_open = true;
            cx.notify();
            return;
        }
        self.p2.test_panel_open = true;
        self.p2.test_running = true;
        self.p2.test_file = Some(file_path.clone());
        self.p2.test_framework = Some(framework);
        self.p2.test_error = None;
        cx.notify();

        let (program, args, cwd) =
            build_test_command(&root, Path::new(&file_path), framework, filter.as_deref());
        self.p2.test_task = Some(cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let output = crate::child_process::command(&program)
                        .args(&args)
                        .current_dir(&cwd)
                        .output()
                        .map_err(|e| format!("无法启动 `{program}`：{e}"))?;
                    let mut combined = String::from_utf8_lossy(&output.stdout).into_owned();
                    let stderr = String::from_utf8_lossy(&output.stderr);
                    if !stderr.is_empty() {
                        if !combined.is_empty() {
                            combined.push('\n');
                        }
                        combined.push_str(&stderr);
                    }
                    let summary = match framework {
                        TestFramework::Go => parse_go_test_output(&combined),
                        TestFramework::Rust => parse_cargo_test_output(&combined),
                    };
                    Ok::<TestRunSummary, String>(summary)
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.p2.test_running = false;
                this.p2.test_task = None;
                match result {
                    Ok(summary) => this.p2.test_summary = Some(summary),
                    Err(err) => this.p2.test_error = Some(err),
                }
                cx.notify();
            });
        }));
    }

    pub(super) fn toggle_git_blame(&mut self, cx: &mut Context<Self>) {
        self.p2.blame_enabled = !self.p2.blame_enabled;
        if !self.p2.blame_enabled {
            self.p2.blame_task = None;
            self.p2.blame_path = None;
            self.p2.blame_lines.clear();
            if let Some(index) = self.active
                && let Some(doc) = self.documents.get(index)
                && let DocumentView::File(view) = &doc.view
            {
                let content = view.read(cx).current_content(cx).to_string();
                view.update(cx, |v, cx| v.set_line_annotations(&content, Vec::new(), cx));
            }
            cx.notify();
            return;
        }
        self.refresh_active_git_blame(cx);
    }

    pub(super) fn refresh_active_git_blame(&mut self, cx: &mut Context<Self>) {
        if !self.p2.blame_enabled {
            return;
        }
        let Some(root) = self.root.clone() else {
            return;
        };
        if ssh_project::is_remote(&root) {
            return;
        }
        let Some(index) = self.active else { return };
        let Some(doc) = self.documents.get(index) else {
            return;
        };
        let DocumentView::File(preview) = &doc.view else {
            return;
        };
        let file_path = doc.path.clone();
        let preview = preview.clone();
        let source = preview.read(cx).current_content(cx).to_string();
        self.p2.blame_task = Some(cx.spawn(async move |this, cx| {
            let path_buf = PathBuf::from(&file_path);
            let result = cx
                .background_executor()
                .spawn(async move { workspace_diff::file_git_blame(&root, &path_buf) })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.p2.blame_task = None;
                match result {
                    Ok(lines) => {
                        let annotations: Vec<SharedString> = lines
                            .iter()
                            .map(|line| format_blame_annotation(line).into())
                            .collect();
                        this.p2.blame_path = Some(file_path);
                        this.p2.blame_lines = lines;
                        preview.update(cx, |view, cx| {
                            view.set_line_annotations(&source, annotations, cx);
                        });
                    }
                    Err(err) => {
                        this.definition_error = Some(err);
                    }
                }
                cx.notify();
            });
        }));
    }

    /// Return the Git Blame entry for the current cursor line (if Blame is active).
    pub(super) fn active_line_blame(&self, cx: &App) -> Option<&BlameLine> {
        if !self.p2.blame_enabled {
            return None;
        }
        let index = self.active?;
        let doc = self.documents.get(index)?;
        if self.p2.blame_path.as_deref() != Some(doc.path.as_str()) {
            return None;
        }
        let loc = self.location(cx)?;
        self.p2.blame_lines.get(loc.line.saturating_sub(1))
    }

    fn ensure_diff_hunks_loaded(&mut self, path: &str, staged: bool, cx: &mut Context<Self>) {
        let key = (path.to_owned(), staged);
        if self.p2.hunk_cache_key.as_ref() == Some(&key) || self.p2.hunk_task.is_some() {
            return;
        }
        let Some(root) = self.root.clone() else {
            return;
        };
        if ssh_project::is_remote(&root) {
            return;
        }
        self.p2.hunk_cache_key = Some(key);
        let path_buf = PathBuf::from(path);
        self.p2.hunk_task = Some(cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { workspace_diff::file_unified_hunks(&root, &path_buf, staged) })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.p2.hunk_task = None;
                if let Ok(hunks) = result {
                    this.p2.hunks = hunks;
                } else {
                    this.p2.hunks.clear();
                }
                cx.notify();
            });
        }));
    }

    fn apply_diff_hunk(
        &mut self,
        path: String,
        staged: bool,
        revert: bool,
        patch: String,
        cx: &mut Context<Self>,
    ) {
        let Some(root) = self.root.clone() else {
            return;
        };
        self.p2.hunk_action_task = Some(cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { workspace_diff::apply_hunk_patch(&root, &patch, staged, revert) })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.p2.hunk_action_task = None;
                this.p2.hunk_cache_key = None;
                match result {
                    Ok(()) => {
                        this.refresh_changes(cx);
                        this.reload_open_clean_files(cx);
                        this.open_worktree_diff(path, staged, cx);
                    }
                    Err(err) => {
                        this.definition_error = Some(err);
                    }
                }
                cx.notify();
            });
        }));
    }

    /// Render the P2 Hunk toolbar & "Edit Source" action bar for Worktree / Staged Diff views.
    pub(super) fn diff_hunk_bar(
        &self,
        diff: &CommitDiff,
        cx: &mut Context<Self>,
    ) -> Option<gpui::Div> {
        let is_staged = diff.commit == "已暂存";
        let is_worktree = diff.commit == "工作区" || is_staged;
        if !is_worktree || diff.stash_untracked.is_some() {
            return None;
        }
        let key = (diff.path.clone(), is_staged);
        if self.p2.hunk_cache_key.as_ref() != Some(&key) && self.p2.hunk_task.is_none() {
            let path = diff.path.clone();
            let weak = cx.weak_entity();
            cx.defer(move |cx| {
                let _ = weak.update(cx, |this, cx| {
                    this.ensure_diff_hunks_loaded(&path, is_staged, cx);
                });
            });
        }
        let t = self.theme.tokens();
        let diff_path = diff.path.clone();
        let edit_path = diff.path.clone();
        let split_enabled = crate::workbench_settings::active_feature_toggles(cx).split_editor;

        let mut bar = div()
            .w_full()
            .px_3()
            .py_1()
            .flex()
            .items_center()
            .flex_wrap()
            .gap_1p5()
            .bg(rgb(t.surface_subtle))
            .border_b_1()
            .border_color(rgb(t.border_subtle))
            .child(
                div()
                    .id("diff-edit-source-btn")
                    .px_2()
                    .py(px(2.))
                    .rounded(px(5.))
                    .cursor_pointer()
                    .bg(rgb(t.surface))
                    .border_1()
                    .border_color(rgb(t.border))
                    .text_size(px(11.))
                    .text_color(rgb(t.accent))
                    .hover(|s| s.bg(rgb(t.surface_muted)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if split_enabled {
                            this.split_file_right(edit_path.clone(), cx);
                        } else {
                            this.open(edit_path.clone(), cx);
                        }
                    }))
                    .child(if split_enabled {
                        "右侧编辑源码"
                    } else {
                        "打开编辑源码"
                    }),
            );

        if self.p2.hunks.is_empty() {
            bar = bar.child(
                div()
                    .text_size(px(11.))
                    .text_color(rgb(t.text_muted))
                    .child("无可用 Hunk 操作"),
            );
        } else {
            for hunk in self.p2.hunks.clone() {
                let idx = hunk.index;
                let stage_patch = hunk.patch.clone();
                let revert_patch = hunk.patch.clone();
                let stage_path = diff_path.clone();
                let revert_path = diff_path.clone();
                bar = bar.child(
                    div()
                        .px_2()
                        .py(px(2.))
                        .rounded(px(5.))
                        .bg(rgb(t.surface))
                        .border_1()
                        .border_color(rgb(t.border_subtle))
                        .flex()
                        .items_center()
                        .gap_1p5()
                        .text_size(px(11.))
                        .child(
                            div()
                                .text_color(rgb(t.text_muted))
                                .child(format!(
                                    "Hunk #{} L{} (+{}/-{})",
                                    idx + 1,
                                    hunk.new_start,
                                    hunk.added,
                                    hunk.removed
                                )),
                        )
                        .child(
                            div()
                                .id(gpui::SharedString::from(format!("diff-hunk-stage-{idx}")))
                                .px_1p5()
                                .py(px(1.))
                                .rounded(px(4.))
                                .cursor_pointer()
                                .text_color(rgb(t.accent))
                                .hover(|s| s.bg(rgb(t.surface_subtle)))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.apply_diff_hunk(
                                        stage_path.clone(),
                                        is_staged,
                                        false,
                                        stage_patch.clone(),
                                        cx,
                                    );
                                }))
                                .child(if is_staged { "取消暂存" } else { "暂存" }),
                        )
                        .when(!is_staged, |chip| {
                            chip.child(
                                div()
                                    .id(gpui::SharedString::from(format!("diff-hunk-revert-{idx}")))
                                    .px_1p5()
                                    .py(px(1.))
                                    .rounded(px(4.))
                                    .cursor_pointer()
                                    .text_color(rgb(0xef4444))
                                    .hover(|s| s.bg(rgb(t.surface_subtle)))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.apply_diff_hunk(
                                            revert_path.clone(),
                                            false,
                                            true,
                                            revert_patch.clone(),
                                            cx,
                                        );
                                    }))
                                    .child("撤销"),
                            )
                        }),
                );
            }
        }
        Some(bar)
    }

    /// Render the bottom structured Test Runner drawer.
    pub(super) fn render_test_runner_drawer(&self, cx: &mut Context<Self>) -> Option<gpui::Div> {
        if !self.p2.test_panel_open {
            return None;
        }
        let p = self.theme.tokens();
        let discovered = self.active_file_tests(cx);
        let summary = self.p2.test_summary.as_ref();
        let failed_names = summary.map(|s| s.failed_names()).unwrap_or_default();
        let root = self.root.clone();

        let mut header_left = div()
            .flex()
            .items_center()
            .gap_2()
            .child(
                div()
                    .text_size(px(12.))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(rgb(p.text))
                    .child("测试运行器 (Tests)"),
            );
        if self.p2.test_running {
            header_left = header_left.child(
                div()
                    .text_size(px(11.))
                    .text_color(rgb(p.accent))
                    .child("运行中…"),
            );
        } else if let Some(s) = summary {
            header_left = header_left
                .child(
                    div()
                        .text_size(px(11.))
                        .text_color(rgb(0x16a34a))
                        .child(format!("通过 {}", s.passed)),
                )
                .child(
                    div()
                        .text_size(px(11.))
                        .text_color(rgb(if s.failed > 0 { 0xef4444 } else { p.text_muted }))
                        .child(format!("失败 {}", s.failed)),
                )
                .child(
                    div()
                        .text_size(px(11.))
                        .text_color(rgb(p.text_muted))
                        .child(format!("跳过 {}", s.skipped)),
                );
        }

        let mut header_right = div().flex().items_center().gap_1p5();
        if let Some((ref file_path, ref tests)) = discovered
            && let Some(first) = tests.first()
        {
            let run_path = file_path.clone();
            let fw = first.framework;
            header_right = header_right.child(
                div()
                    .id("test-runner-run-all")
                    .px_2()
                    .py(px(2.))
                    .rounded(px(4.))
                    .cursor_pointer()
                    .text_size(px(11.))
                    .text_color(rgb(p.accent))
                    .hover(|s| s.bg(rgb(p.surface_subtle)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.run_unit_tests(run_path.clone(), fw, None, cx);
                    }))
                    .child("运行当前文件"),
            );
        }
        if !failed_names.is_empty()
            && let (Some(file_path), Some(fw)) =
                (self.p2.test_file.clone(), self.p2.test_framework)
        {
            let filter = failed_names.first().cloned();
            header_right = header_right.child(
                div()
                    .id("test-runner-rerun-failed")
                    .px_2()
                    .py(px(2.))
                    .rounded(px(4.))
                    .cursor_pointer()
                    .text_size(px(11.))
                    .text_color(rgb(0xef4444))
                    .hover(|s| s.bg(rgb(p.surface_subtle)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.run_unit_tests(file_path.clone(), fw, filter.clone(), cx);
                    }))
                    .child("重跑失败用例"),
            );
        }
        header_right = header_right.child(
            div()
                .id("test-runner-close")
                .px_1p5()
                .py(px(2.))
                .rounded(px(4.))
                .cursor_pointer()
                .text_size(px(11.))
                .text_color(rgb(p.text_muted))
                .hover(|s| s.bg(rgb(p.surface_subtle)).text_color(rgb(p.text)))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.p2.test_panel_open = false;
                    cx.notify();
                }))
                .child("关闭"),
        );

        let mut body = div()
            .id("test-runner-scroll")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .px_3()
            .py_1p5()
            .flex()
            .flex_col()
            .gap_1p5();

        if let Some((file_path, tests)) = discovered {
            let mut pills = div().flex().items_center().flex_wrap().gap_1();
            for (idx, test) in tests.iter().enumerate() {
                let run_path = file_path.clone();
                let fw = test.framework;
                let name = test.name.clone();
                pills = pills.child(
                    div()
                        .id(gpui::SharedString::from(format!("discovered-test-{idx}")))
                        .px_2()
                        .py(px(2.))
                        .rounded(px(5.))
                        .cursor_pointer()
                        .bg(rgb(p.surface_subtle))
                        .text_size(px(11.))
                        .text_color(rgb(p.text))
                        .hover(|s| s.bg(rgb(p.surface_muted)))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.run_unit_tests(run_path.clone(), fw, Some(name.clone()), cx);
                        }))
                        .child(format!("▶ {} (L{})", test.name, test.line)),
                );
            }
            body = body.child(pills);
        }

        if let Some(err) = &self.p2.test_error {
            body = body.child(
                div()
                    .text_size(px(12.))
                    .text_color(rgb(0xef4444))
                    .child(err.clone()),
            );
        }

        if let Some(summary) = summary {
            if summary.cases.is_empty() && !summary.raw_output.trim().is_empty() {
                let preview: String = summary.raw_output.lines().take(12).collect::<Vec<_>>().join("\n");
                body = body.child(
                    div()
                        .text_size(px(11.5))
                        .text_color(rgb(p.text_muted))
                        .child(preview),
                );
            } else {
                for (idx, case) in summary.cases.iter().enumerate() {
                    let (badge, color) = match case.status {
                        TestCaseStatus::Passed => ("PASS", 0x16a34a),
                        TestCaseStatus::Failed => ("FAIL", 0xef4444),
                        TestCaseStatus::Skipped => ("SKIP", 0x6b7280),
                    };
                    let jump_target = case.file.as_ref().and_then(|file| {
                        let line = case.line?;
                        let full = if Path::new(file).is_absolute() {
                            file.clone()
                        } else if let Some(ref r) = root {
                            r.join(file).to_string_lossy().into_owned()
                        } else {
                            file.clone()
                        };
                        Some((full, line))
                    });
                    body = body.child(
                        div()
                            .id(gpui::SharedString::from(format!("test-case-row-{idx}")))
                            .px_2()
                            .py(px(3.))
                            .rounded(px(5.))
                            .flex()
                            .items_center()
                            .gap_2()
                            .when(jump_target.is_some(), |row| {
                                let (path, line) = jump_target.clone().unwrap();
                                row.cursor_pointer()
                                    .hover(|s| s.bg(rgb(p.surface_subtle)))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        let origin = this.location(cx);
                                        this.jump_from(origin, path.clone(), Some(line), cx);
                                    }))
                            })
                            .child(
                                div()
                                    .text_size(px(10.))
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .text_color(rgb(color))
                                    .child(badge),
                            )
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .text_color(rgb(p.text))
                                    .child(case.name.clone()),
                            )
                            .when_some(case.duration_ms, |row, ms| {
                                row.child(
                                    div()
                                        .text_size(px(11.))
                                        .text_color(rgb(p.text_muted))
                                        .child(format!("{ms}ms")),
                                )
                            })
                            .when_some(case.line, |row, line| {
                                row.child(
                                    div()
                                        .text_size(px(11.))
                                        .text_color(rgb(p.accent))
                                        .child(format!(
                                            "{}:{line}",
                                            case.file.as_deref().unwrap_or("")
                                        )),
                                )
                            }),
                    );
                }
            }
        }

        let islands = self.theme == ThemePreset::JetBrainsDark;
        Some(
            div()
                .w_full()
                .h(px(210.))
                .flex_shrink_0()
                .flex()
                .flex_col()
                .when(islands, |el| {
                    el.mt(px(6.))
                        .rounded(px(10.))
                        .bg(rgb(p.panel))
                        .border_1()
                        .border_color(gpui::rgba(self.theme.glass_line()))
                        .overflow_hidden()
                })
                .when(!islands, |el| {
                    el.bg(rgb(p.surface))
                        .border_t_1()
                        .border_color(rgb(p.border))
                })
                .child(
                    div()
                        .h(px(30.))
                        .px_3()
                        .flex()
                        .items_center()
                        .justify_between()
                        .border_b_1()
                        .border_color(rgb(p.border_subtle))
                        .child(header_left)
                        .child(header_right),
                )
                .child(body),
        )
    }
}
