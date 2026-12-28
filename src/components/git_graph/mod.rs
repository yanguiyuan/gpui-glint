//! Reusable Git history and branch comparison viewer. The host owns all Git I/O.
mod horizontal;
mod render;
#[cfg(test)]
mod tests;

use horizontal::*;

use super::{
    Button, ButtonKind, ButtonSize, ChangeNavigation, ChangeNavigationEvent, ChangeRow, CodeCard,
    Icon, IconButton, SearchInput, SegmentOption, SegmentedControl, Select, SelectEvent,
    SelectOption, Skeleton, TextEntry, search_highlight,
};
use crate::theme::ThemePreset;
use gpui::{
    AppContext, Context, Entity, EventEmitter, FocusHandle, Focusable, HighlightStyle, Render,
    ScrollHandle, SharedString, StyledText, Window, div, point, prelude::*, px, rgb,
};

/// Row height when the commit carries branch or tag decorations.
const ROW_HEIGHT: f32 = 68.;
/// Shorter row without a decoration line, so undecorated history stays dense.
const ROW_HEIGHT_COMPACT: f32 = 52.;
/// Decorations rendered before the remaining ones collapse into a `+N` chip.
const VISIBLE_REFERENCE_CHIPS: usize = 3;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GitCommit {
    pub id: String,
    pub parents: Vec<String>,
    pub summary: String,
    pub author: String,
    pub date: String,
    /// Git's `%D` decoration, e.g. `HEAD -> main, origin/main, tag: v1`.
    pub references: String,
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GitCommitFile {
    pub path: String,
    /// None represents a binary change, not zero lines.
    pub additions: Option<usize>,
    pub deletions: Option<usize>,
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GitCommitDetails {
    pub id: String,
    pub parents: Vec<String>,
    pub author: String,
    pub authored_at: String,
    pub committer: String,
    pub committed_at: String,
    pub message: String,
    /// Changes relative to the first parent; root commits compare against an empty tree.
    pub files: Vec<GitCommitFile>,
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GitComparison {
    pub current_count: usize,
    pub target_count: usize,
    pub current_only: Vec<GitCommit>,
    pub target_only: Vec<GitCommit>,
    pub file_changes: Option<Result<GitBranchFiles, String>>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GitBranchFiles {
    /// The compared branch as resolved when the graph loaded.
    pub base: String,
    pub files: Vec<GitCommitFile>,
    pub untracked: std::collections::BTreeSet<String>,
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GitGraphData {
    pub current_branch: String,
    pub branches: Vec<String>,
    pub compare_branch: String,
    /// Topological order, children before parents. Hosts may supply a bounded window.
    pub commits: Vec<GitCommit>,
    pub comparison: Option<GitComparison>,
    pub comparison_error: Option<String>,
    /// True when the host truncated the history window; the viewer then offers `LoadMore`.
    pub has_more: bool,
    /// When set, commits are filtered to this repository-relative file path.
    pub file_filter: Option<String>,
    /// Current repository Git user name (`git config user.name`), used for the "我" author filter.
    pub current_user: Option<String>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GitGraphEvent {
    CompareBranch(String),
    SelectCommit(String),
    OpenFile {
        commit: String,
        path: String,
    },
    OpenComparedFile {
        base: String,
        path: String,
    },
    OpenFilePreview {
        path: String,
    },
    RefreshFiles,
    Refresh,
    /// Request a wider history window from the host.
    LoadMore,
    ClearFileFilter,
    CloseRequested,
}

#[derive(Clone, Debug)]
struct LaneRow {
    node: usize,
    incoming: bool,
    edges: Vec<(usize, usize, bool)>, // true: node -> parent; false: passing lane
    width: usize,
}
fn lanes(commits: &[GitCommit]) -> Vec<LaneRow> {
    lanes_for(&commits.iter().collect::<Vec<_>>())
}
fn lanes_for(commits: &[&GitCommit]) -> Vec<LaneRow> {
    let mut active = Vec::<String>::new();
    commits
        .iter()
        .map(|commit| {
            let incoming = active.contains(&commit.id);
            let node = active
                .iter()
                .position(|id| id == &commit.id)
                .unwrap_or_else(|| {
                    active.push(commit.id.clone());
                    active.len() - 1
                });
            let before = active.clone();
            active.remove(node);
            for (offset, parent) in commit.parents.iter().enumerate() {
                if !active.contains(parent) {
                    active.insert((node + offset).min(active.len()), parent.clone());
                }
            }
            let mut edges = Vec::new();
            for (index, id) in before.iter().enumerate() {
                if index != node {
                    if let Some(to) = active.iter().position(|item| item == id) {
                        edges.push((index, to, false));
                    }
                }
            }
            for parent in &commit.parents {
                if let Some(to) = active.iter().position(|id| id == parent) {
                    edges.push((node, to, true));
                }
            }
            LaneRow {
                node,
                incoming,
                edges,
                width: before.len().max(active.len()),
            }
        })
        .collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RefKind {
    Head,
    Local,
    Remote,
    Tag,
}

fn classify_reference(name: &str) -> RefKind {
    if name == "HEAD" || name.ends_with("/HEAD") {
        RefKind::Head
    } else if name.contains('/') {
        RefKind::Remote
    } else {
        RefKind::Local
    }
}

/// Split Git's `%D` decoration into one entry per reference, dropping the `->` arrow.
fn reference_chips(references: &str) -> Vec<(String, RefKind)> {
    let mut chips = Vec::new();
    for token in references
        .split(',')
        .map(str::trim)
        .filter(|token| !token.is_empty())
    {
        if let Some(tag) = token.strip_prefix("tag: ") {
            chips.push((tag.to_owned(), RefKind::Tag));
        } else if let Some((from, to)) = token.split_once("->") {
            chips.push((from.trim().to_owned(), RefKind::Head));
            let name = to.trim();
            if !name.is_empty() {
                chips.push((name.to_owned(), classify_reference(name)));
            }
        } else {
            chips.push((token.to_owned(), classify_reference(token)));
        }
    }
    chips
}

fn short_id(id: &str) -> String {
    id.chars().take(8).collect()
}

/// Decorate one text run with search matches while keeping truncation intact.
fn highlighted(text: &str, query: &str, theme: ThemePreset) -> StyledText {
    let highlights = search_highlight::match_ranges(text, query.trim())
        .into_iter()
        .map(|range| {
            (
                range,
                HighlightStyle {
                    background_color: Some(search_highlight::color(theme.is_dark())),
                    ..Default::default()
                },
            )
        });
    StyledText::new(SharedString::from(text.to_owned())).with_highlights(highlights)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum GraphTab {
    History,
    Comparison,
    Files,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum DateRangeFilter {
    #[default]
    All,
    Today,
    Days7,
    Days30,
    Days90,
}

impl DateRangeFilter {
    fn from_value(value: &str) -> Self {
        match value {
            "today" => Self::Today,
            "7d" => Self::Days7,
            "30d" => Self::Days30,
            "90d" => Self::Days90,
            _ => Self::All,
        }
    }

    fn matches(self, date_str: &str) -> bool {
        let max_days = match self {
            Self::All => return true,
            Self::Today => 0,
            Self::Days7 => 7,
            Self::Days30 => 30,
            Self::Days90 => 90,
        };
        let Some(commit_day) = parse_ymd_days(date_str) else {
            return true;
        };
        let today = current_utc_days();
        today.saturating_sub(commit_day) <= max_days
    }
}

fn parse_ymd_days(date_str: &str) -> Option<i64> {
    let prefix = date_str.trim().get(..10)?;
    let mut parts = prefix.split('-');
    let y: i64 = parts.next()?.parse().ok()?;
    let m: i64 = parts.next()?.parse().ok()?;
    let d: i64 = parts.next()?.parse().ok()?;
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    Some(days_from_civil(y, m, d))
}

/// Howard Hinnant's civil-to-days algorithm (days since 1970-01-01).
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = y - i64::from(m <= 2);
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn current_utc_days() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| (d.as_secs() / 86_400) as i64)
}

const AUTHOR_FILTER_ALL: &str = "all";
const AUTHOR_FILTER_ME: &str = "__me__";

#[derive(Clone, PartialEq, Eq)]
struct FilteredHistoryKey {
    data_version: u64,
    query: String,
    merge_only: bool,
    labeled_only: bool,
    author_filter: Option<String>,
    date_filter: DateRangeFilter,
}

struct FilteredHistoryCache {
    key: FilteredHistoryKey,
    indices: std::rc::Rc<Vec<usize>>,
    lanes: std::rc::Rc<Vec<LaneRow>>,
}

pub struct GitGraph {
    data: GitGraphData,
    data_version: u64,
    lanes: Vec<LaneRow>,
    filtered_cache: std::cell::RefCell<Option<FilteredHistoryCache>>,
    theme: Option<ThemePreset>,
    compare: Entity<Select>,
    search: Entity<TextEntry>,
    branch_search: Entity<TextEntry>,
    author_select: Entity<Select>,
    date_select: Entity<Select>,
    query: String,
    branch_query: String,
    author_filter: Option<String>,
    date_filter: DateRangeFilter,
    branch_sidebar_open: bool,
    merge_only: bool,
    labeled_only: bool,
    selected: Option<String>,
    details: Option<String>,
    commit_details: Option<GitCommitDetails>,
    detail_hash: Entity<CodeCard>,
    detail_subject: Entity<CodeCard>,
    detail_body: Entity<CodeCard>,
    detail_author: Entity<CodeCard>,
    detail_committer: Entity<CodeCard>,
    copied_hash: bool,
    copied_message: bool,
    copied_commit: Option<String>,
    error: Option<String>,
    loading: bool,
    tab: GraphTab,
    branch_files: Entity<ChangeNavigation>,
    branch_file_tree_collapsed: std::collections::HashSet<String>,
    commit_file_tree_collapsed: std::collections::HashSet<String>,
    header_visible: bool,
    background_visible: bool,
    horizontal: bool,
    focus: FocusHandle,
    scroll: ScrollHandle,
    uniform_scroll: gpui::UniformListScrollHandle,
    _search_subscription: gpui::Subscription,
    _branch_search_subscription: gpui::Subscription,
    _author_subscription: gpui::Subscription,
    _date_subscription: gpui::Subscription,
    _subscription: gpui::Subscription,
    _files_subscription: gpui::Subscription,
}
impl EventEmitter<GitGraphEvent> for GitGraph {}
impl GitGraph {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let compare = cx.new(|cx| Select::new([], cx).searchable(true).width(160.));
        let subscription = cx.subscribe(&compare, |_, _, event: &SelectEvent, cx| {
            let SelectEvent::Changed(branch) = event;
            cx.emit(GitGraphEvent::CompareBranch(branch.to_string()));
        });
        let search = cx.new(|cx| TextEntry::new(cx, "按说明或提交号筛选", "").font_size(11.));
        let search_subscription = cx.observe(&search, |this: &mut Self, search, cx| {
            let query = search.read(cx).value().to_owned();
            if this.query != query {
                this.query = query;
                cx.notify();
            }
        });
        let branch_search = cx.new(|cx| TextEntry::new(cx, "分支或标签", "").font_size(11.));
        let branch_search_subscription = cx.observe(&branch_search, |this: &mut Self, input, cx| {
            let query = input.read(cx).value().to_owned();
            if this.branch_query != query {
                this.branch_query = query;
                cx.notify();
            }
        });
        let author_select = cx.new(|cx| {
            let mut s = Select::new([SelectOption::new(AUTHOR_FILTER_ALL, "作者：全部")], cx)
                .searchable(true)
                .width(126.);
            s.set_selected(Some(AUTHOR_FILTER_ALL.into()), cx);
            s
        });
        let author_subscription =
            cx.subscribe(&author_select, |this, _, event: &SelectEvent, cx| {
                let SelectEvent::Changed(value) = event;
                let next = if value.as_ref() == AUTHOR_FILTER_ALL {
                    None
                } else {
                    Some(value.to_string())
                };
                if this.author_filter != next {
                    this.author_filter = next;
                    cx.notify();
                }
            });
        let date_select = cx.new(|cx| {
            let mut s = Select::new(
                [
                    SelectOption::new("all", "日期：全部"),
                    SelectOption::new("today", "今天"),
                    SelectOption::new("7d", "最近 7 天"),
                    SelectOption::new("30d", "最近 30 天"),
                    SelectOption::new("90d", "最近 90 天"),
                ],
                cx,
            )
            .width(106.);
            s.set_selected(Some("all".into()), cx);
            s
        });
        let date_subscription = cx.subscribe(&date_select, |this, _, event: &SelectEvent, cx| {
            let SelectEvent::Changed(value) = event;
            let next = DateRangeFilter::from_value(value.as_ref());
            if this.date_filter != next {
                this.date_filter = next;
                cx.notify();
            }
        });
        let branch_files = cx.new(|cx| {
            ChangeNavigation::new(cx)
                .background_visible(false)
                .empty_label("当前工作区与对比分支没有文件内容差异")
        });
        let files_subscription = cx.subscribe(
            &branch_files,
            |this: &mut Self, _, event: &ChangeNavigationEvent, cx| match event {
                ChangeNavigationEvent::Select { path, .. } => {
                    if let Some(Ok(files)) = this
                        .data
                        .comparison
                        .as_ref()
                        .and_then(|comparison| comparison.file_changes.as_ref())
                    {
                        cx.emit(GitGraphEvent::OpenComparedFile {
                            base: files.base.clone(),
                            path: path.clone(),
                        });
                    }
                }
                ChangeNavigationEvent::Open { path } => {
                    cx.emit(GitGraphEvent::OpenFilePreview { path: path.clone() });
                }
                ChangeNavigationEvent::ToggleDirectory { path, .. } => {
                    if !this.branch_file_tree_collapsed.remove(path) {
                        this.branch_file_tree_collapsed.insert(path.clone());
                    }
                    this.sync_branch_file_rows(cx);
                }
                _ => {}
            },
        );
        Self {
            data: GitGraphData::default(),
            data_version: 0,
            lanes: Vec::new(),
            filtered_cache: std::cell::RefCell::new(None),
            theme: None,
            compare,
            search,
            branch_search,
            author_select,
            date_select,
            query: String::new(),
            branch_query: String::new(),
            author_filter: None,
            date_filter: DateRangeFilter::All,
            branch_sidebar_open: true,
            merge_only: false,
            labeled_only: false,
            selected: None,
            details: None,
            commit_details: None,
            detail_hash: Self::selectable_detail_text(cx),
            detail_subject: Self::selectable_detail_text(cx),
            detail_body: Self::selectable_detail_text(cx),
            detail_author: Self::selectable_detail_text(cx),
            detail_committer: Self::selectable_detail_text(cx),
            copied_hash: false,
            copied_message: false,
            copied_commit: None,
            error: None,
            loading: false,
            tab: GraphTab::History,
            branch_files,
            branch_file_tree_collapsed: std::collections::HashSet::new(),
            commit_file_tree_collapsed: std::collections::HashSet::new(),
            header_visible: true,
            background_visible: true,
            horizontal: false,
            focus: cx.focus_handle(),
            scroll: ScrollHandle::new(),
            uniform_scroll: gpui::UniformListScrollHandle::new(),
            _search_subscription: search_subscription,
            _branch_search_subscription: branch_search_subscription,
            _author_subscription: author_subscription,
            _date_subscription: date_subscription,
            _subscription: subscription,
            _files_subscription: files_subscription,
        }
    }
    fn selectable_detail_text(cx: &mut Context<Self>) -> Entity<CodeCard> {
        cx.new(|cx| {
            CodeCard::new(cx, "text", "")
                .read_only(true)
                .show_header(false)
                .prose(true)
                .inherit_style(true)
        })
    }
    pub fn header_visible(mut self, visible: bool) -> Self {
        self.header_visible = visible;
        self
    }

    pub fn background_visible(mut self, visible: bool) -> Self {
        self.background_visible = visible;
        self
    }

    pub fn set_horizontal(&mut self, horizontal: bool, cx: &mut Context<Self>) {
        if self.horizontal != horizontal {
            self.horizontal = horizontal;
            cx.notify();
        }
    }

    pub fn set_theme(&mut self, theme: ThemePreset, cx: &mut Context<Self>) {
        if self.theme != Some(theme) {
            self.theme = Some(theme);
            self.compare.update(cx, |s, cx| s.set_theme(theme, cx));
            self.search.update(cx, |s, cx| s.set_theme(theme, cx));
            self.branch_search
                .update(cx, |s, cx| s.set_theme(theme, cx));
            self.author_select
                .update(cx, |s, cx| s.set_theme(theme, cx));
            self.date_select.update(cx, |s, cx| s.set_theme(theme, cx));
            self.branch_files
                .update(cx, |files, cx| files.set_theme(theme, cx));
            for field in [
                &self.detail_hash,
                &self.detail_subject,
                &self.detail_body,
                &self.detail_author,
                &self.detail_committer,
            ] {
                field.update(cx, |card, cx| card.set_theme(theme, cx));
            }
            cx.notify();
        }
    }
    pub fn clear_theme(&mut self, cx: &mut Context<Self>) {
        if self.theme.take().is_some() {
            self.compare.update(cx, |s, cx| s.clear_theme(cx));
            self.search.update(cx, |s, cx| s.clear_theme(cx));
            self.branch_search.update(cx, |s, cx| s.clear_theme(cx));
            self.author_select.update(cx, |s, cx| s.clear_theme(cx));
            self.date_select.update(cx, |s, cx| s.clear_theme(cx));
            self.branch_files
                .update(cx, |files, cx| files.clear_theme(cx));
            for field in [
                &self.detail_hash,
                &self.detail_subject,
                &self.detail_body,
                &self.detail_author,
                &self.detail_committer,
            ] {
                field.update(cx, |card, cx| card.clear_theme(cx));
            }
            cx.notify();
        }
    }
    pub fn set_data(&mut self, data: GitGraphData, cx: &mut Context<Self>) {
        self.compare.update(cx, |s, cx| {
            s.set_options(
                data.branches
                    .iter()
                    .map(|b| SelectOption::new(b.clone(), b.clone())),
                cx,
            );
            s.set_selected(Some(data.compare_branch.clone().into()), cx);
        });
        let authors: std::collections::BTreeSet<&str> = data
            .commits
            .iter()
            .map(|c| c.author.as_str())
            .filter(|a| !a.is_empty())
            .collect();
        let has_current_user = data
            .current_user
            .as_deref()
            .is_some_and(|name| !name.trim().is_empty());
        if self.author_filter.as_deref().is_some_and(|selected| {
            if selected == AUTHOR_FILTER_ME {
                !has_current_user
            } else {
                !authors.contains(selected)
            }
        }) {
            self.author_filter = None;
        }
        let selected_author = self
            .author_filter
            .clone()
            .unwrap_or_else(|| AUTHOR_FILTER_ALL.to_owned());
        self.author_select.update(cx, |s, cx| {
            let mut options = vec![SelectOption::new(AUTHOR_FILTER_ALL, "作者：全部")];
            if has_current_user {
                options.push(SelectOption::new(AUTHOR_FILTER_ME, "我"));
            }
            for author in &authors {
                options.push(SelectOption::new((*author).to_owned(), (*author).to_owned()));
            }
            s.set_options(options, cx);
            s.set_selected(Some(selected_author.into()), cx);
        });
        self.lanes = lanes(&data.commits);
        self.data_version = self.data_version.wrapping_add(1);
        self.filtered_cache.borrow_mut().take();
        if data.compare_branch.is_empty() || data.file_filter.is_some() {
            self.tab = GraphTab::History;
        }
        self.data = data;
        self.sync_branch_file_rows(cx);
        self.error = None;
        self.loading = false;
        self.copied_commit = None;
        cx.notify();
    }

    fn sync_branch_file_rows(&mut self, cx: &mut Context<Self>) {
        if let Some(Ok(files)) = self
            .data
            .comparison
            .as_ref()
            .and_then(|comparison| comparison.file_changes.as_ref())
        {
            let rows = build_branch_file_tree_rows(files, &self.branch_file_tree_collapsed);
            self.branch_files.update(cx, |navigation, cx| {
                navigation.set_rows(rows, cx);
            });
        }
    }
    /// Clear previous-project state before an asynchronous reload.
    pub fn reset(&mut self, cx: &mut Context<Self>) {
        self.data = GitGraphData::default();
        self.data_version = self.data_version.wrapping_add(1);
        self.lanes.clear();
        self.filtered_cache.borrow_mut().take();
        self.selected = None;
        self.details = None;
        self.commit_details = None;
        self.commit_file_tree_collapsed.clear();
        self.copied_hash = false;
        self.copied_message = false;
        self.copied_commit = None;
        self.compare.update(cx, |s, cx| {
            s.set_options([], cx);
            s.set_selected(None, cx);
        });
        self.error = None;
        self.loading = true;
        self.scroll = ScrollHandle::new();
        self.branch_file_tree_collapsed.clear();
        self.branch_files.update(cx, |files, cx| files.reset(cx));
        cx.notify();
    }
    pub fn set_loading(&mut self, cx: &mut Context<Self>) {
        self.loading = true;
        self.error = None;
        self.selected = None;
        self.details = None;
        self.commit_details = None;
        self.commit_file_tree_collapsed.clear();
        self.copied_hash = false;
        self.copied_message = false;
        self.copied_commit = None;
        cx.notify();
    }
    pub fn set_error(&mut self, error: String, cx: &mut Context<Self>) {
        self.error = Some(error);
        self.loading = false;
        cx.notify();
    }
    pub fn set_details(&mut self, id: &str, text: String, cx: &mut Context<Self>) {
        if self.selected.as_deref() == Some(id) {
            self.details = Some(text);
            self.commit_details = None;
            self.copied_hash = false;
            self.copied_message = false;
            cx.notify();
        }
    }
    pub fn set_commit_details(&mut self, details: GitCommitDetails, cx: &mut Context<Self>) {
        if self.selected.as_deref() == Some(&details.id) {
            let subject = details
                .message
                .lines()
                .next()
                .unwrap_or_default()
                .to_owned();
            let body = details
                .message
                .split_once('\n')
                .map(|(_, body)| body.trim())
                .unwrap_or_default()
                .to_owned();
            let author = format!("{} · {}", details.author, details.authored_at);
            let committer = format!("提交者：{} · {}", details.committer, details.committed_at);
            self.detail_hash
                .update(cx, |card, cx| card.set_content(details.id.clone(), cx));
            self.detail_subject
                .update(cx, |card, cx| card.set_content(subject, cx));
            self.detail_body
                .update(cx, |card, cx| card.set_content(body, cx));
            self.detail_author
                .update(cx, |card, cx| card.set_content(author, cx));
            self.detail_committer
                .update(cx, |card, cx| card.set_content(committer, cx));
            let commit_changed = self
                .commit_details
                .as_ref()
                .is_none_or(|prev| prev.id != details.id);
            if commit_changed {
                self.commit_file_tree_collapsed.clear();
            }
            self.commit_details = Some(details);
            self.details = None;
            self.copied_hash = false;
            self.copied_message = false;
            cx.notify();
        }
    }
    fn comparison_available(&self) -> bool {
        !self.data.compare_branch.is_empty()
    }
    fn filter_active(&self) -> bool {
        self.merge_only
            || self.labeled_only
            || !self.query.trim().is_empty()
            || self.author_filter.is_some()
            || self.date_filter != DateRangeFilter::All
            || self.data.file_filter.is_some()
    }
    fn clear_all_filters(&mut self, cx: &mut Context<Self>) {
        self.query.clear();
        self.merge_only = false;
        self.labeled_only = false;
        self.author_filter = None;
        self.date_filter = DateRangeFilter::All;
        self.search.update(cx, |s, cx| s.set_value("", cx));
        self.author_select
            .update(cx, |s, cx| s.set_selected(Some("all".into()), cx));
        self.date_select
            .update(cx, |s, cx| s.set_selected(Some("all".into()), cx));
        if self.data.file_filter.is_some() {
            cx.emit(GitGraphEvent::ClearFileFilter);
        }
        cx.notify();
    }
    /// Cached filtered commit indices and computed DAG lanes for the active filter set.
    fn cached_visible_history(
        &self,
    ) -> (std::rc::Rc<Vec<usize>>, std::rc::Rc<Vec<LaneRow>>) {
        let key = FilteredHistoryKey {
            data_version: self.data_version,
            query: self.query.clone(),
            merge_only: self.merge_only,
            labeled_only: self.labeled_only,
            author_filter: self.author_filter.clone(),
            date_filter: self.date_filter,
        };
        if let Some(cache) = self.filtered_cache.borrow().as_ref()
            && cache.key == key
        {
            return (cache.indices.clone(), cache.lanes.clone());
        }
        let query = self.query.trim().to_lowercase();
        let unfiltered = query.is_empty()
            && !self.merge_only
            && !self.labeled_only
            && self.author_filter.is_none()
            && self.date_filter == DateRangeFilter::All;
        let indices: Vec<usize> = if unfiltered {
            (0..self.data.commits.len()).collect()
        } else {
            self.data
                .commits
                .iter()
                .enumerate()
                .filter(|(_, commit)| {
                    (!self.merge_only || commit.parents.len() > 1)
                        && (!self.labeled_only || !commit.references.is_empty())
                        && match self.author_filter.as_deref() {
                            None => true,
                            Some(AUTHOR_FILTER_ME) => self
                                .data
                                .current_user
                                .as_deref()
                                .is_some_and(|me| commit.author.eq_ignore_ascii_case(me.trim())),
                            Some(author) => commit.author == author,
                        }
                        && self.date_filter.matches(&commit.date)
                        && (query.is_empty()
                            || commit.summary.to_lowercase().contains(&query)
                            || commit.id.to_lowercase().contains(&query)
                            || commit.author.to_lowercase().contains(&query))
                })
                .map(|(index, _)| index)
                .collect()
        };
        let computed_lanes = if unfiltered && self.lanes.len() == self.data.commits.len() {
            self.lanes.clone()
        } else {
            let commits: Vec<&GitCommit> =
                indices.iter().map(|&idx| &self.data.commits[idx]).collect();
            lanes_for(&commits)
        };
        let indices = std::rc::Rc::new(indices);
        let lanes = std::rc::Rc::new(computed_lanes);
        *self.filtered_cache.borrow_mut() = Some(FilteredHistoryCache {
            key,
            indices: indices.clone(),
            lanes: lanes.clone(),
        });
        (indices, lanes)
    }

    /// Client-side filtering keeps the host payload untouched.
    #[cfg(test)]
    fn visible_commits(&self) -> Vec<&GitCommit> {
        let (indices, _) = self.cached_visible_history();
        indices
            .iter()
            .map(|&idx| &self.data.commits[idx])
            .collect()
    }
    pub fn select_commit(&mut self, id: &str, cx: &mut Context<Self>) {
        self.selected = Some(id.to_owned());
        self.details = None;
        self.commit_details = None;
        self.commit_file_tree_collapsed.clear();
        self.copied_hash = false;
        self.copied_message = false;
        let (indices, _) = self.cached_visible_history();
        if let Some(pos) = indices
            .iter()
            .position(|&idx| self.data.commits[idx].id == id)
        {
            if self.horizontal {
                self.uniform_scroll
                    .scroll_to_item(pos, gpui::ScrollStrategy::Nearest);
            } else {
                self.scroll.scroll_to_item(pos);
            }
        }
        cx.emit(GitGraphEvent::SelectCommit(id.to_owned()));
        cx.notify();
    }
    fn clear_selection(&mut self, cx: &mut Context<Self>) {
        self.selected = None;
        self.details = None;
        self.commit_details = None;
        self.commit_file_tree_collapsed.clear();
        self.copied_hash = false;
        self.copied_message = false;
        cx.notify();
    }
    /// Move the selection through the filtered rows and reveal it.
    fn step_selection(&mut self, forward: bool, cx: &mut Context<Self>) {
        let (indices, _) = self.cached_visible_history();
        if indices.is_empty() {
            return;
        }
        let index = self
            .selected
            .as_ref()
            .and_then(|id| indices.iter().position(|&idx| &self.data.commits[idx].id == id));
        let next = match (index, forward) {
            (Some(current), true) => (current + 1).min(indices.len() - 1),
            (Some(current), false) => current.saturating_sub(1),
            (None, _) => 0,
        };
        let id = self.data.commits[indices[next]].id.clone();
        if self.horizontal {
            self.uniform_scroll
                .scroll_to_item(next, gpui::ScrollStrategy::Nearest);
        } else {
            self.scroll.scroll_to_item(next);
        }
        self.select_commit(&id, cx);
    }
}
