//! Standalone L2 Feature View for a commit-scoped multi-file diff tab.

use crate::commit_diff::CommitDiff;
use crate::git_project;
use gpui::{
    Context, EventEmitter, FontWeight, InteractiveElement, IntoElement, ParentElement, Render,
    ScrollHandle, StatefulInteractiveElement, Styled, Task, Window, div, prelude::*, px, rgb,
};
use gpui_glint::components::{DiffStyle, GitCommitDetails, Icon, RoundedCard, Skeleton, Tooltip};
use gpui_glint::theme::ThemePreset;
use std::path::{Path, PathBuf};

/// Maximum number of changed files expanded automatically when a commit tab opens.
/// Remaining files start collapsed and load on demand when expanded.
const AUTO_EXPAND_LIMIT: usize = 10;

/// Events emitted upward from [`CommitTabView`] to the hosting workspace.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CommitTabEvent {
    OpenSingleFileDiff { commit: String, path: String },
    OpenSourceFile { path: String },
    DiffStyleChanged(DiffStyle),
    SoftWrapChanged(bool),
}

struct CommitFileItem {
    path: String,
    additions: Option<usize>,
    deletions: Option<usize>,
    collapsed: bool,
    loading: bool,
    diff: CommitDiff,
}

/// Independent GPUI entity rendering a commit's metadata and collapsible stacked file diffs.
pub struct CommitTabView {
    root: PathBuf,
    commit: String,
    theme: ThemePreset,
    diff_style: DiffStyle,
    soft_wrap: bool,
    details: Option<GitCommitDetails>,
    error: Option<String>,
    files: Vec<CommitFileItem>,
    scroll: ScrollHandle,
    copied_hash: bool,
    _details_task: Option<Task<()>>,
    file_tasks: Vec<Task<()>>,
}

impl EventEmitter<CommitTabEvent> for CommitTabView {}

impl CommitTabView {
    pub fn new(
        root: PathBuf,
        commit: String,
        theme: ThemePreset,
        diff_style: DiffStyle,
        soft_wrap: bool,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut view = Self {
            root,
            commit,
            theme,
            diff_style,
            soft_wrap,
            details: None,
            error: None,
            files: Vec::new(),
            scroll: ScrollHandle::new(),
            copied_hash: false,
            _details_task: None,
            file_tasks: Vec::new(),
        };
        view.start_load_details(cx);
        view
    }

    fn start_load_details(&mut self, cx: &mut Context<Self>) {
        let root = self.root.clone();
        let commit = self.commit.clone();
        match crate::async_job::Job::start(async move { git_project::details(&root, &commit).await })
        {
            Ok(job) => {
                self._details_task = Some(cx.spawn(async move |weak, cx| {
                    let result = job.result().await;
                    let _ = weak.update(cx, |this, cx| {
                        this.apply_details_result(result, cx);
                    });
                }));
            }
            Err(err) => {
                self.error = Some(err);
            }
        }
    }

    fn apply_details_result(
        &mut self,
        result: Result<GitCommitDetails, String>,
        cx: &mut Context<Self>,
    ) {
        match result {
            Ok(details) => {
                let full_id = details.id.clone();
                self.commit = full_id.clone();
                self.error = None;
                let mut to_load = Vec::new();
                self.files = details
                    .files
                    .iter()
                    .enumerate()
                    .map(|(idx, file)| {
                        let collapsed = idx >= AUTO_EXPAND_LIMIT;
                        if !collapsed {
                            to_load.push(idx);
                        }
                        CommitFileItem {
                            path: file.path.clone(),
                            additions: file.additions,
                            deletions: file.deletions,
                            collapsed,
                            loading: false,
                            diff: CommitDiff::new(full_id.clone(), file.path.clone()),
                        }
                    })
                    .collect();
                self.details = Some(details);
                for idx in to_load {
                    self.load_file_diff(idx, cx);
                }
            }
            Err(err) => {
                self.error = Some(err);
            }
        }
        cx.notify();
    }

    fn load_file_diff(&mut self, file_index: usize, cx: &mut Context<Self>) {
        let Some(item) = self.files.get_mut(file_index) else {
            return;
        };
        if item.loading
            || item.diff.card.is_some()
            || item.diff.fallback.is_some()
            || item.diff.error.is_some()
        {
            return;
        }
        item.loading = true;
        let job = match item.diff.load(self.root.clone()) {
            Ok(job) => job,
            Err(err) => {
                item.loading = false;
                item.diff.error = Some(err);
                cx.notify();
                return;
            }
        };
        let task = cx.spawn(async move |weak, cx| {
            let result = job.result().await;
            let _ = weak.update(cx, |this, cx| {
                let theme = this.theme;
                let diff_style = this.diff_style;
                let soft_wrap = this.soft_wrap;
                if let Some(item) = this.files.get_mut(file_index) {
                    item.loading = false;
                    item.diff.set_result_with_topbar(
                        result.unwrap_or_else(|e| Err(e.into())),
                        theme,
                        diff_style,
                        soft_wrap,
                        false,
                        false,
                        cx,
                    );
                }
                cx.notify();
            });
        });
        self.file_tasks.push(task);
    }

    fn toggle_file(&mut self, file_index: usize, cx: &mut Context<Self>) {
        let Some(item) = self.files.get_mut(file_index) else {
            return;
        };
        item.collapsed = !item.collapsed;
        let expanded = !item.collapsed;
        if expanded {
            self.load_file_diff(file_index, cx);
        }
        cx.notify();
    }

    fn set_all_collapsed(&mut self, collapsed: bool, cx: &mut Context<Self>) {
        let mut to_load = Vec::new();
        for (idx, item) in self.files.iter_mut().enumerate() {
            item.collapsed = collapsed;
            if !collapsed {
                to_load.push(idx);
            }
        }
        for idx in to_load {
            self.load_file_diff(idx, cx);
        }
        cx.notify();
    }

    // --- Push-down setters from host ---

    pub fn set_theme(&mut self, theme: ThemePreset, cx: &mut Context<Self>) {
        if self.theme == theme {
            return;
        }
        self.theme = theme;
        for item in &self.files {
            if let Some(view) = &item.diff.fallback {
                view.update(cx, |view, cx| view.set_theme(theme, cx));
            }
            if let Some(card) = &item.diff.card {
                card.update(cx, |card, cx| card.set_theme(theme, cx));
            }
        }
        cx.notify();
    }

    pub fn set_diff_style(&mut self, style: DiffStyle, cx: &mut Context<Self>) {
        if self.diff_style == style {
            return;
        }
        self.diff_style = style;
        for item in &self.files {
            if let Some(card) = &item.diff.card {
                card.update(cx, |card, cx| card.set_diff_style(style, cx));
            }
        }
        cx.notify();
    }

    pub fn set_soft_wrap(&mut self, enabled: bool, cx: &mut Context<Self>) {
        if self.soft_wrap == enabled {
            return;
        }
        self.soft_wrap = enabled;
        for item in &self.files {
            if let Some(card) = &item.diff.card {
                card.update(cx, |card, cx| card.set_soft_wrap(enabled, cx));
            }
        }
        cx.notify();
    }

    // --- Read-only queries for host tab bar & actions ---

    pub fn matches_commit(&self, candidate: &str) -> bool {
        if self.commit.eq_ignore_ascii_case(candidate) {
            return true;
        }
        if self.commit.len() >= 7 && candidate.len() >= 7 {
            let a = self.commit.to_ascii_lowercase();
            let b = candidate.to_ascii_lowercase();
            return a.starts_with(&b) || b.starts_with(&a);
        }
        false
    }

    pub fn short_hash(&self) -> String {
        self.commit.chars().take(7).collect()
    }

    pub fn has_details(&self) -> bool {
        self.details.is_some()
    }

    pub fn subject(&self) -> Option<&str> {
        self.details.as_ref().and_then(|d| {
            d.message
                .lines()
                .map(str::trim)
                .find(|line| !line.is_empty())
        })
    }

    fn body(&self) -> Option<String> {
        let details = self.details.as_ref()?;
        let mut lines = details.message.lines();
        for line in lines.by_ref() {
            if !line.trim().is_empty() {
                break;
            }
        }
        let rest: String = lines.collect::<Vec<_>>().join("\n");
        let trimmed = rest.trim();
        (!trimmed.is_empty()).then(|| trimmed.to_owned())
    }

    pub fn tab_title(&self) -> String {
        let Some(subject) = self.subject() else {
            return self.short_hash();
        };
        let mut chars = subject.chars();
        let preview: String = chars.by_ref().take(28).collect();
        if chars.next().is_some() {
            format!("{preview}…")
        } else {
            preview
        }
    }

    pub fn tab_tooltip(&self) -> String {
        let short = self.short_hash();
        match &self.details {
            Some(details) => {
                let subject = self.subject().unwrap_or(&short);
                let date = format_commit_date(&details.authored_at);
                format!("{short} · {subject}\n{} · {date}", details.author)
            }
            None => self.commit.clone(),
        }
    }

    pub fn chat_summary(&self) -> (String, String) {
        let short = self.short_hash();
        let subject = self.subject().unwrap_or(&short);
        let files = self
            .files
            .iter()
            .map(|f| format!("- {}", f.path))
            .collect::<Vec<_>>()
            .join("\n");
        let body = if files.is_empty() {
            format!("提交 {short}：{subject}")
        } else {
            format!("提交 {short}：{subject}\n\n改动文件：\n{files}")
        };
        (format!("{short}.commit"), body)
    }

    // --- Internal rendering ---

    fn render_header(&self, cx: &mut Context<Self>) -> gpui::Div {
        let t = self.theme.tokens();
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
                .theme(self.theme)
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
        let t = self.theme.tokens();
        let collapsed = item.collapsed;
        let file_name = Path::new(&item.path)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(&item.path);
        let file_icon = Icon::for_file_name(file_name);
        let file_color = Icon::color_for_file_name(file_name);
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
                    .text_color(rgb(t.text))
                    .child(item.path.clone()),
            )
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
            .theme(self.theme)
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
                            .theme(self.theme),
                    ),
                );
            }
        }

        card
    }

    fn render_body(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let t = self.theme.tokens();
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
                        .theme(self.theme),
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
            list = list.child(
                div()
                    .flex_shrink_0()
                    .px_3()
                    .py_2()
                    .rounded(px(8.))
                    .bg(rgb(t.panel))
                    .border_1()
                    .border_color(rgb(t.border_subtle))
                    .text_size(px(12.))
                    .text_color(rgb(t.text_muted))
                    .child(body_text),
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

impl Render for CommitTabView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme.tokens();
        div()
            .size_full()
            .min_h_0()
            .bg(rgb(t.surface))
            .flex()
            .flex_col()
            .child(self.render_header(cx))
            .child(self.render_body(cx))
    }
}

fn format_commit_date(iso: &str) -> String {
    if iso.len() >= 16 && iso.as_bytes().get(10) == Some(&b'T') {
        format!("{} {}", &iso[..10], &iso[11..16])
    } else if iso.len() >= 10 {
        iso[..10].to_owned()
    } else {
        iso.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_glint::components::GitCommitFile;

    fn sample_view(file_count: usize) -> CommitTabView {
        let details = GitCommitDetails {
            id: "abcdef1234567890abcdef1234567890abcdef12".into(),
            parents: vec!["1111111111111111111111111111111111111111".into()],
            author: "Alice".into(),
            authored_at: "2026-12-29T16:30:00+08:00".into(),
            committer: "Alice".into(),
            committed_at: "2026-12-29T16:30:00+08:00".into(),
            message: "feat: add commit tab\n\nDetailed body line".into(),
            files: (0..file_count)
                .map(|i| GitCommitFile {
                    path: format!("src/file_{i}.rs"),
                    additions: Some(i + 1),
                    deletions: Some(i),
                })
                .collect(),
        };
        let files = details
            .files
            .iter()
            .enumerate()
            .map(|(idx, f)| CommitFileItem {
                path: f.path.clone(),
                additions: f.additions,
                deletions: f.deletions,
                collapsed: idx >= AUTO_EXPAND_LIMIT,
                loading: false,
                diff: CommitDiff::new(details.id.clone(), f.path.clone()),
            })
            .collect();
        CommitTabView {
            root: PathBuf::from("."),
            commit: details.id.clone(),
            theme: ThemePreset::default(),
            diff_style: DiffStyle::Bridge,
            soft_wrap: false,
            details: Some(details),
            error: None,
            files,
            scroll: ScrollHandle::new(),
            copied_hash: false,
            _details_task: None,
            file_tasks: Vec::new(),
        }
    }

    #[test]
    fn commit_tab_matches_short_and_full_hash_and_formats_metadata() {
        let view = sample_view(12);
        assert!(view.matches_commit("abcdef1"));
        assert!(view.matches_commit("ABCDEF1234"));
        assert!(view.matches_commit("abcdef1234567890abcdef1234567890abcdef12"));
        assert!(!view.matches_commit("9999999"));
        assert!(!view.matches_commit("abc"));
        assert_eq!(view.short_hash(), "abcdef1");
        assert_eq!(view.subject(), Some("feat: add commit tab"));
        assert_eq!(view.body().as_deref(), Some("Detailed body line"));
        assert_eq!(view.tab_title(), "feat: add commit tab");
        assert!(view.tab_tooltip().contains("Alice · 2026-12-29 16:30"));
        assert!(!view.files[0].collapsed);
        assert!(!view.files[9].collapsed);
        assert!(view.files[10].collapsed);
        assert!(view.files[11].collapsed);
        let (label, content) = view.chat_summary();
        assert_eq!(label, "abcdef1.commit");
        assert!(content.contains("src/file_0.rs"));
    }
}
