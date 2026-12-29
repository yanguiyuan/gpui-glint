//! Standalone L2 Feature View for a commit-scoped multi-file diff tab.

mod render;
#[cfg(test)]
mod tests;

use crate::commit_diff::CommitDiff;
use crate::git_project;
use gpui::{
    AppContext as _, Context, Entity, EventEmitter, FontWeight, InteractiveElement, IntoElement,
    ParentElement, Render, ScrollHandle, StatefulInteractiveElement, Styled, Task, Window, div,
    prelude::*, px, rgb,
};
use gpui_glint::components::{
    ChangeStatus, CodeCard, DiffStyle, GitCommitDetails, Icon, IconButton, RoundedCard, Skeleton,
    Tooltip,
};
use gpui_glint::theme::ThemePreset;
use std::path::{Path, PathBuf};

/// Maximum number of changed files expanded automatically when a commit tab opens.
/// Remaining files start collapsed and load on demand when expanded.
pub(super) const AUTO_EXPAND_LIMIT: usize = 10;

/// Events emitted upward from [`CommitTabView`] to the hosting workspace.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CommitTabEvent {
    OpenSingleFileDiff { commit: String, path: String },
    OpenSourceFile { path: String },
    DiffStyleChanged(DiffStyle),
    SoftWrapChanged(bool),
}

pub(super) struct CommitFileItem {
    pub(super) path: String,
    pub(super) additions: Option<usize>,
    pub(super) deletions: Option<usize>,
    pub(super) status: Option<ChangeStatus>,
    pub(super) collapsed: bool,
    pub(super) loading: bool,
    pub(super) diff: CommitDiff,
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
    body_editor: Option<Entity<CodeCard>>,
    copied_hash: bool,
    copied_message: bool,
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
        let body_editor = cx.new(|cx| {
            CodeCard::new(cx, "text", "")
                .theme(theme)
                .read_only(true)
                .show_header(false)
                .prose(true)
                .inherit_style(true)
        });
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
            body_editor: Some(body_editor),
            copied_hash: false,
            copied_message: false,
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
                            status: file.status,
                            collapsed,
                            loading: false,
                            diff: CommitDiff::new(full_id.clone(), file.path.clone()),
                        }
                    })
                    .collect();
                self.details = Some(details);
                self.copied_message = false;
                if let Some(editor) = &self.body_editor {
                    let body = self.body().unwrap_or_default();
                    editor.update(cx, |card, cx| card.set_content(body, cx));
                }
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

    pub(super) fn toggle_file(&mut self, file_index: usize, cx: &mut Context<Self>) {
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

    pub(super) fn set_all_collapsed(&mut self, collapsed: bool, cx: &mut Context<Self>) {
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
        if let Some(editor) = &self.body_editor {
            editor.update(cx, |card, cx| card.set_theme(theme, cx));
        }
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

    pub(super) fn body(&self) -> Option<String> {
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

pub(super) fn format_commit_date(iso: &str) -> String {
    if iso.len() >= 16 && iso.as_bytes().get(10) == Some(&b'T') {
        format!("{} {}", &iso[..10], &iso[11..16])
    } else if iso.len() >= 10 {
        iso[..10].to_owned()
    } else {
        iso.to_owned()
    }
}

