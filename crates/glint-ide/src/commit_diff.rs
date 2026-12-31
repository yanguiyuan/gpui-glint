use crate::git_project;
use gpui::{App, AppContext as _, Entity};
use gpui_glint::components::DiffCard;
use std::path::PathBuf;

pub struct CommitDiff {
    pub fallback: Option<Entity<gpui_glint::components::FileFallback>>,
    pub commit: String,
    pub base: Option<String>,
    pub path: String,
    pub stash_untracked: Option<bool>,
    pub card: Option<Entity<DiffCard>>,
    pub error: Option<String>,
}

type DiffResult = Result<Vec<gpui_glint::components::DiffLine>, crate::workspace_diff::LoadError>;
type PreparedDiffResult =
    Result<gpui_glint::components::PreparedDiff, crate::workspace_diff::LoadError>;
impl CommitDiff {
    pub fn new(commit: String, path: String) -> Self {
        Self {
            commit,
            fallback: None,
            base: None,
            path,
            stash_untracked: None,
            card: None,
            error: None,
        }
    }

    pub fn against_worktree(base: String, path: String) -> Self {
        Self {
            base: Some(base),
            ..Self::new("工作区".into(), path)
        }
    }

    pub fn for_stash(reference: String, path: String, untracked: bool) -> Self {
        Self {
            stash_untracked: Some(untracked),
            ..Self::new(reference, path)
        }
    }

    pub fn load(&self, root: PathBuf) -> Result<crate::async_job::Job<DiffResult>, String> {
        let commit = self.commit.clone();
        let base = self.base.clone();
        let path = self.path.clone();
        let stash_untracked = self.stash_untracked;
        crate::async_job::Job::start(async move {
            Ok(if let Some(untracked) = stash_untracked {
                git_project::stash_file_diff(&root, &commit, &path, untracked).await
            } else if let Some(base) = base {
                git_project::branch_file_diff(&root, &base, &path).await
            } else {
                git_project::file_diff(&root, &commit, &path).await
            })
        })
    }

    pub fn is_live_worktree(&self) -> bool {
        self.stash_untracked.is_none()
            && (self.base.is_some() || self.commit == "工作区" || self.commit == "已暂存")
    }

    pub fn load_prepared(
        &self,
        root: PathBuf,
        diff_style: gpui_glint::components::DiffStyle,
    ) -> Result<crate::async_job::Job<PreparedDiffResult>, String> {
        let commit = self.commit.clone();
        let base = self.base.clone();
        let path = self.path.clone();
        let stash_untracked = self.stash_untracked;
        let side_by_side = diff_style == gpui_glint::components::DiffStyle::Split;
        crate::async_job::Job::start(async move {
            let lines = if let Some(untracked) = stash_untracked {
                git_project::stash_file_diff(&root, &commit, &path, untracked).await
            } else if let Some(base) = base {
                git_project::branch_file_diff(&root, &base, &path).await
            } else {
                git_project::file_diff(&root, &commit, &path).await
            };
            Ok(lines.map(|lines| DiffCard::prepare(lines, side_by_side)))
        })
    }

    pub fn set_prepared_result(
        &mut self,
        result: PreparedDiffResult,
        diff_style: gpui_glint::components::DiffStyle,
        soft_wrap: bool,
        fill_height: bool,
        cx: &mut App,
    ) {
        use crate::workspace_diff::LoadError;
        let _ = self.card.take();
        self.error = None;
        self.fallback = None;
        match result {
            Ok(prepared) => {
                let effective_soft_wrap = soft_wrap
                    && prepared.line_count() < gpui_glint::components::LARGE_DIFF_LINE_THRESHOLD;
                let language = crate::change::language(std::path::Path::new(&self.path));
                let left_title = self.left_title();
                let right_title = self.right_title();
                self.card = Some(cx.new(|cx| {
                    DiffCard::from_prepared(cx, language, prepared)
                        .path(self.path.clone())
                        .left_title(left_title)
                        .right_title(right_title)
                        .diff_style(diff_style)
                        .soft_wrap(effective_soft_wrap)
                        .header_visible(false)
                        .bridge_topbar_visible(!fill_height)
                        .fill_height(fill_height)
                }));
            }
            Err(error) => {
                let view = match error {
                    LoadError::Binary(source) => source.fallback(true),
                    LoadError::LargeFile(source) => source.fallback(false),
                    LoadError::Other(error) => {
                        self.error = Some(error);
                        return;
                    }
                };
                self.fallback = Some(cx.new(|_| view));
            }
        }
    }

    fn left_title(&self) -> String {
        if let Some(untracked) = self.stash_untracked {
            if untracked {
                "新建文件".to_owned()
            } else {
                format!("{}^1", self.commit)
            }
        } else {
            self.base.clone().unwrap_or_else(|| {
                let short: String = self.commit.chars().take(8).collect();
                if short == "工作区" || short == "已暂存" {
                    "HEAD".into()
                } else {
                    format!("{short}^")
                }
            })
        }
    }

    fn right_title(&self) -> String {
        if self.stash_untracked.is_some() {
            self.commit.clone()
        } else if self.base.is_some() {
            "工作区".to_owned()
        } else {
            self.commit.chars().take(8).collect()
        }
    }

    pub fn set_result(
        &mut self,
        result: DiffResult,
        diff_style: gpui_glint::components::DiffStyle,
        soft_wrap: bool,
        fill_height: bool,
        cx: &mut App,
    ) {
        self.set_result_with_topbar(
            result,
            diff_style,
            soft_wrap,
            fill_height,
            !fill_height,
            cx,
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub fn set_result_with_topbar(
        &mut self,
        result: DiffResult,
        diff_style: gpui_glint::components::DiffStyle,
        soft_wrap: bool,
        fill_height: bool,
        bridge_topbar_visible: bool,
        cx: &mut App,
    ) {
        use crate::workspace_diff::LoadError;
        let existing_card = self.card.take();
        self.error = None;
        self.fallback = None;
        match result {
            Ok(lines) => {
                // Disable soft-wrap by default for massive diffs (e.g. 20k+ lines) so
                // scrolling never triggers full-document height recalculations; users can
                // still re-enable wrapping manually from the toolbar.
                let effective_soft_wrap =
                    soft_wrap && lines.len() < gpui_glint::components::LARGE_DIFF_LINE_THRESHOLD;
                if let Some(card) = existing_card {
                    card.update(cx, |card, cx| {
                        card.set_lines(lines, cx);
                        card.set_diff_style(diff_style, cx);
                        card.set_soft_wrap(effective_soft_wrap, cx);
                    });
                    self.card = Some(card);
                    return;
                }
                let language = crate::change::language(std::path::Path::new(&self.path));
                let left_title = if let Some(untracked) = self.stash_untracked {
                    if untracked {
                        "新建文件".to_owned()
                    } else {
                        format!("{}^1", self.commit)
                    }
                } else {
                    self.base.clone().unwrap_or_else(|| {
                        let short: String = self.commit.chars().take(8).collect();
                        if short == "工作区" || short == "已暂存" {
                            "HEAD".into()
                        } else {
                            format!("{short}^")
                        }
                    })
                };
                let right_title = if self.stash_untracked.is_some() {
                    self.commit.clone()
                } else if self.base.is_some() {
                    "工作区".to_owned()
                } else {
                    self.commit.chars().take(8).collect()
                };
                self.card = Some(cx.new(|cx| {
                    DiffCard::from_lines(cx, language, lines)
                        .path(self.path.clone())
                        .left_title(left_title)
                        .right_title(right_title)
                        .diff_style(diff_style)
                        .soft_wrap(effective_soft_wrap)
                        .header_visible(false)
                        .bridge_topbar_visible(bridge_topbar_visible)
                        .fill_height(fill_height)
                }));
            }
            Err(error) => {
                let view = match error {
                    LoadError::Binary(source) => source.fallback(true),
                    LoadError::LargeFile(source) => source.fallback(false),
                    LoadError::Other(error) => {
                        self.error = Some(error);
                        return;
                    }
                };
                self.fallback = Some(cx.new(|_| view));
            }
        }
    }
}
