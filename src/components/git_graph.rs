//! Reusable Git history and branch comparison viewer. The host owns all Git I/O.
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
    theme: ThemePreset,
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
            theme: ThemePreset::default(),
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
            detail_hash: Self::selectable_detail_text(cx, ThemePreset::default()),
            detail_subject: Self::selectable_detail_text(cx, ThemePreset::default()),
            detail_body: Self::selectable_detail_text(cx, ThemePreset::default()),
            detail_author: Self::selectable_detail_text(cx, ThemePreset::default()),
            detail_committer: Self::selectable_detail_text(cx, ThemePreset::default()),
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
    fn selectable_detail_text(cx: &mut Context<Self>, theme: ThemePreset) -> Entity<CodeCard> {
        cx.new(|cx| {
            CodeCard::new(cx, "text", "")
                .theme(theme)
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
        if self.theme != theme {
            self.theme = theme;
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
    fn ref_chip(&self, label: &str, kind: RefKind) -> gpui::Div {
        let p = self.theme.palette();
        let (background, foreground, border) = match kind {
            RefKind::Head => (
                self.theme.tokens().accent_tint,
                self.theme.tokens().accent,
                self.theme.tokens().accent_tint,
            ),
            RefKind::Local => (
                self.theme.tokens().surface_hover,
                self.theme.tokens().text_secondary,
                self.theme.tokens().border_subtle,
            ),
            RefKind::Remote => (p.surface, p.text_muted, p.border),
            RefKind::Tag => (
                self.theme.tokens().surface_hover,
                self.theme.tokens().warning,
                p.border,
            ),
        };
        div()
            .h(px(16.))
            .max_w(px(132.))
            .px(px(5.))
            .flex()
            .items_center()
            .rounded(px(4.))
            .border_1()
            .border_color(rgb(border))
            .bg(rgb(background))
            .text_color(rgb(foreground))
            .text_size(px(9.5))
            .child(div().min_w_0().truncate().child(label.to_owned()))
    }
    fn reference_row(&self, chips: &[(String, RefKind)]) -> gpui::Div {
        let mut row = div().flex().items_center().gap_1().overflow_hidden();
        for (label, kind) in chips.iter().take(VISIBLE_REFERENCE_CHIPS) {
            row = row.child(self.ref_chip(label, *kind));
        }
        if chips.len() > VISIBLE_REFERENCE_CHIPS {
            row = row.child(self.ref_chip(
                &format!("+{}", chips.len() - VISIBLE_REFERENCE_CHIPS),
                RefKind::Remote,
            ));
        }
        row
    }
    fn filter_chip(
        &self,
        label: &'static str,
        active: bool,
        selector: &'static str,
        toggle: fn(&mut Self),
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let p = self.theme.palette();
        div()
            .id(SharedString::from(format!("git-filter:{selector}")))
            .debug_selector(move || selector.to_string())
            .h(px(24.))
            .px(px(8.))
            .flex()
            .items_center()
            .flex_shrink_0()
            .rounded(px(6.))
            .border_1()
            .border_color(rgb(if active {
                self.theme.tokens().accent
            } else {
                p.border
            }))
            .bg(rgb(if active {
                self.theme.tokens().accent_tint
            } else {
                p.surface
            }))
            .text_color(rgb(if active {
                self.theme.tokens().accent
            } else {
                p.text_muted
            }))
            .text_size(px(11.))
            .cursor_pointer()
            .hover(|style| style.bg(rgb(p.surface_subtle)))
            .child(label)
            .on_click(cx.listener(move |this, _, _, cx| {
                toggle(this);
                cx.notify();
            }))
    }
    fn load_more_button(&self, cx: &mut Context<Self>) -> gpui::Stateful<gpui::Div> {
        Button::new("加载更多")
            .kind(ButtonKind::Glass)
            .size(ButtonSize::Small)
            .theme(self.theme)
            .render()
            .debug_selector(|| "git-load-more".into())
            .on_click(cx.listener(|_, _, _, cx| cx.emit(GitGraphEvent::LoadMore)))
    }
    fn refresh_button(&self, cx: &mut Context<Self>) -> gpui::Stateful<gpui::Div> {
        let button = IconButton::new(Icon::Refresh, "刷新 Git")
            .theme(self.theme)
            .render()
            .debug_selector(|| "git-refresh".into());
        if self.loading {
            button.opacity(0.45)
        } else {
            button.on_click(cx.listener(|_, _, _, cx| cx.emit(GitGraphEvent::Refresh)))
        }
    }
    fn details_panel(&self, cx: &mut Context<Self>) -> gpui::Stateful<gpui::Div> {
        let p = self.theme.palette();
        let mut panel = div()
            .id("git-commit-details")
            .debug_selector(|| "git-commit-details".into())
            .when(!self.horizontal, |panel| {
                panel
                    .max_h(px(320.))
                    .flex_shrink_0()
                    .border_t_1()
                    .border_color(rgb(p.border))
            })
            .when(self.horizontal, |panel| panel.size_full().min_h_0())
            .overflow_y_scroll()
            .p_3()
            .text_size(px(12.));
        let Some(details) = &self.commit_details else {
            return panel.child(
                self.details
                    .clone()
                    .unwrap_or_else(|| "正在读取提交详情…".into()),
            );
        };
        let id = details.id.clone();
        let message = details.message.clone();
        let has_body = details
            .message
            .split_once('\n')
            .map(|(_, body)| body.trim())
            .is_some_and(|body| !body.is_empty());
        panel = panel
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .mb_2()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .font_family("monospace")
                            .text_color(rgb(p.text_muted))
                            .debug_selector(|| "git-commit-hash-text".into())
                            .child(self.detail_hash.clone()),
                    )
                    .child(
                        IconButton::new(
                            if self.copied_hash {
                                Icon::CheckCircle
                            } else {
                                Icon::Copy
                            },
                            if self.copied_hash {
                                "已复制完整 Hash"
                            } else {
                                "复制提交 Hash"
                            },
                        )
                        .theme(self.theme)
                        .render()
                        .id("copy-commit-hash")
                        .debug_selector(|| "copy-commit-hash".into())
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.write_to_clipboard(gpui::ClipboardItem::new_string(id.clone()));
                            this.copied_hash = true;
                            cx.notify();
                        })),
                    ),
            )
            .child(
                // 复制信息的按钮跟随标题，避免和 Hash 复制按钮在两个图标并排时难以区分。
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .mb_2()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .debug_selector(|| "git-commit-subject-text".into())
                            .child(self.detail_subject.clone()),
                    )
                    .child(
                        IconButton::new(
                            if self.copied_message {
                                Icon::CheckCircle
                            } else {
                                Icon::Copy
                            },
                            if self.copied_message {
                                "已复制提交信息"
                            } else {
                                "复制提交信息"
                            },
                        )
                        .theme(self.theme)
                        .render()
                        .id("copy-commit-message")
                        .debug_selector(|| "copy-commit-message".into())
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.write_to_clipboard(gpui::ClipboardItem::new_string(message.clone()));
                            this.copied_message = true;
                            cx.notify();
                        })),
                    ),
            )
            .when(has_body, |panel| {
                panel.child(
                    div()
                        .mb_2()
                        .text_size(px(11.))
                        .text_color(rgb(p.text_muted))
                        .debug_selector(|| "git-commit-body-text".into())
                        .child(self.detail_body.clone()),
                )
            })
            .child(
                div()
                    .text_size(px(11.))
                    .text_color(rgb(p.text_muted))
                    .child(self.detail_author.clone()),
            );
        if details.committer != details.author || details.committed_at != details.authored_at {
            panel = panel.child(
                div()
                    .text_size(px(11.))
                    .text_color(rgb(p.text_muted))
                    .child(self.detail_committer.clone()),
            );
        }
        let additions: usize = details.files.iter().filter_map(|f| f.additions).sum();
        let deletions: usize = details.files.iter().filter_map(|f| f.deletions).sum();
        let (tree_rows, all_dir_paths) =
            build_commit_file_tree_rows(&details.files, &self.commit_file_tree_collapsed);
        let all_collapsed = !all_dir_paths.is_empty()
            && all_dir_paths
                .iter()
                .all(|dir| self.commit_file_tree_collapsed.contains(dir));
        let toggle_dirs = all_dir_paths.clone();
        panel = panel.child(
            div()
                .mt_3()
                .mb_1()
                .flex()
                .items_center()
                .gap_2()
                .child(format!("{} 个改动文件", details.files.len()))
                .child(
                    div()
                        .text_color(rgb(self.theme.tokens().success))
                        .child(format!("+{additions}")),
                )
                .child(
                    div()
                        .text_color(rgb(self.theme.tokens().danger))
                        .child(format!("−{deletions}")),
                )
                .when(!all_dir_paths.is_empty(), |row| {
                    row.child(div().flex_1()).child(
                        div()
                            .id("git-commit-files-toggle-all")
                            .debug_selector(|| "git-commit-files-toggle-all".into())
                            .px(px(5.))
                            .py(px(2.))
                            .rounded(px(4.))
                            .cursor_pointer()
                            .text_size(px(10.5))
                            .text_color(rgb(p.text_muted))
                            .hover(|s| s.bg(rgb(p.surface_subtle)).text_color(rgb(p.text)))
                            .child(if all_collapsed {
                                "展开全部"
                            } else {
                                "折叠全部"
                            })
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if all_collapsed {
                                    this.commit_file_tree_collapsed.clear();
                                } else {
                                    this.commit_file_tree_collapsed =
                                        toggle_dirs.iter().cloned().collect();
                                }
                                cx.notify();
                            })),
                    )
                }),
        );
        if details.parents.len() > 1 {
            panel = panel.child(
                div()
                    .text_size(px(10.))
                    .text_color(rgb(p.text_muted))
                    .child("合并提交：以下改动相对第一父提交"),
            );
        }
        let mut tree_container = div().flex().flex_col().gap(px(1.));
        for row in tree_rows {
            match row {
                CommitFileTreeRow::Directory {
                    path,
                    label,
                    depth,
                    count,
                    collapsed,
                } => {
                    let toggle_path = path.clone();
                    tree_container = tree_container.child(
                        ChangeNavigation::directory_element(
                            format!("git-file-dir:{path}"),
                            label,
                            depth,
                            count,
                            collapsed,
                            self.theme,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if !this.commit_file_tree_collapsed.remove(&toggle_path) {
                                this.commit_file_tree_collapsed.insert(toggle_path.clone());
                            }
                            cx.notify();
                        })),
                    );
                }
                CommitFileTreeRow::File {
                    index,
                    label,
                    depth,
                } => {
                    let file = &details.files[index];
                    let path = file.path.clone();
                    let commit = details.id.clone();
                    let file_icon = Icon::for_file_name(&label).render(14.);
                    let file_icon = if let Some(color) = Icon::color_for_file_name(&label) {
                        file_icon.text_color(rgb(color))
                    } else {
                        file_icon.text_color(rgb(p.text_muted))
                    };
                    tree_container = tree_container.child(
                        div()
                            .id(SharedString::from(format!("git-file:{}", file.path)))
                            .debug_selector({
                                let path = path.clone();
                                move || format!("git-file:{path}")
                            })
                            .h(px(28.))
                            .flex_shrink_0()
                            .w_full()
                            .pr_2()
                            .pl(px(if depth == 0 {
                                8.
                            } else {
                                20. + depth as f32 * 16.
                            }))
                            .flex()
                            .items_center()
                            .gap_2()
                            .rounded(px(6.))
                            .cursor_pointer()
                            .text_size(px(12.))
                            .hover(|s| s.bg(rgb(p.surface_subtle)))
                            .child(file_icon)
                            .child(div().flex_1().min_w_0().truncate().child(label))
                            .when(file.additions.is_none(), |d| {
                                d.child(
                                    div()
                                        .flex_shrink_0()
                                        .text_size(px(10.))
                                        .text_color(rgb(p.text_muted))
                                        .child("二进制"),
                                )
                            })
                            .when_some(file.additions, |d, count| {
                                d.child(
                                    div()
                                        .flex_shrink_0()
                                        .font_family("monospace")
                                        .text_size(px(10.))
                                        .text_color(rgb(self.theme.tokens().success))
                                        .child(format!("+{count}")),
                                )
                            })
                            .when_some(file.deletions, |d, count| {
                                d.child(
                                    div()
                                        .flex_shrink_0()
                                        .font_family("monospace")
                                        .text_size(px(10.))
                                        .text_color(rgb(self.theme.tokens().danger))
                                        .child(format!("−{count}")),
                                )
                            })
                            .child(Icon::ChevronRight.render(12.).text_color(rgb(p.text_muted)))
                            .on_click(cx.listener(move |_, event: &gpui::ClickEvent, _, cx| {
                                if event.click_count() >= 2 {
                                    cx.emit(GitGraphEvent::OpenFilePreview { path: path.clone() });
                                } else {
                                    cx.emit(GitGraphEvent::OpenFile {
                                        commit: commit.clone(),
                                        path: path.clone(),
                                    });
                                }
                            })),
                    );
                }
            }
        }
        panel = panel.child(tree_container);
        panel
    }
    fn commit_row(
        &self,
        commit: &GitCommit,
        lane: Option<LaneRow>,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        if self.horizontal {
            return self.horizontal_commit_row(commit, lane, cx);
        }
        let p = self.theme.palette();
        let id = commit.id.clone();
        let selected = self.selected.as_ref() == Some(&id);
        let chips = reference_chips(&commit.references);
        let height = if chips.is_empty() {
            ROW_HEIGHT_COMPACT
        } else {
            ROW_HEIGHT
        };
        let mut text = div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap_1()
            .child(
                div()
                    .truncate()
                    .child(highlighted(&commit.summary, &self.query, self.theme)),
            )
            .child(
                div()
                    .text_size(px(10.))
                    .text_color(rgb(p.text_muted))
                    .truncate()
                    .child(format!(
                        "{} · {} · {}",
                        short_id(&commit.id),
                        commit.author,
                        commit.date
                    )),
            );
        if !chips.is_empty() {
            text = text.child(self.reference_row(&chips));
        }
        let copy_hash = commit.id.clone();
        let copied = self.copied_commit.as_deref() == Some(commit.id.as_str());
        div()
            .id(SharedString::from(format!("git-commit:{id}")))
            .debug_selector(move || format!("git-commit:{id}"))
            .h(px(height))
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap_2()
            .px_2()
            .rounded(px(6.))
            .cursor_pointer()
            .when(selected, |d| d.bg(rgb(p.surface_subtle)))
            .hover(|d| d.bg(rgb(p.surface_subtle)))
            .when_some(lane, |d, lane| {
                let width = (lane.width as f32 * 12. + 12.).max(28.);
                d.child(
                    gpui::canvas(
                        |_, _, _| (),
                        move |bounds, _, window, _| {
                            let x = |lane: usize| bounds.left() + px(12. + lane as f32 * 12.);
                            let middle = bounds.center().y;
                            let colors = [p.accent, 0x9b6ed3, 0x38a080, 0xd09a38];
                            for &(from, to, from_node) in &lane.edges {
                                let mut path = gpui::PathBuilder::stroke(px(1.5));
                                path.move_to(point(
                                    x(from),
                                    if from_node { middle } else { bounds.top() },
                                ));
                                path.line_to(point(x(from), middle));
                                path.line_to(point(x(to), bounds.bottom()));
                                if let Ok(path) = path.build() {
                                    window.paint_path(path, rgb(colors[from % colors.len()]));
                                }
                            }
                            if lane.incoming {
                                let mut path = gpui::PathBuilder::stroke(px(1.5));
                                path.move_to(point(x(lane.node), bounds.top()));
                                path.line_to(point(x(lane.node), middle));
                                if let Ok(path) = path.build() {
                                    window.paint_path(path, rgb(colors[lane.node % colors.len()]));
                                }
                            }
                            let mut circle = gpui::PathBuilder::fill();
                            for i in 0..=20 {
                                let angle = i as f32 * std::f32::consts::TAU / 20.;
                                let pt = point(
                                    x(lane.node) + px(3.5 * angle.cos()),
                                    middle + px(3.5 * angle.sin()),
                                );
                                if i == 0 {
                                    circle.move_to(pt);
                                } else {
                                    circle.line_to(pt);
                                }
                            }
                            if let Ok(path) = circle.build() {
                                window.paint_path(path, rgb(colors[lane.node % colors.len()]));
                            }
                        },
                    )
                    .w(px(width))
                    .h_full()
                    .flex_shrink_0(),
                )
            })
            .child(text)
            .child(
                div()
                    .id(SharedString::from(format!("git-copy:{}", commit.id)))
                    .debug_selector({
                        let copy = commit.id.clone();
                        move || format!("git-copy:{copy}")
                    })
                    .size(px(22.))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(5.))
                    .text_color(rgb(if copied {
                        self.theme.tokens().accent
                    } else {
                        p.text_muted
                    }))
                    .hover(|s| s.bg(rgb(p.border)))
                    .child(Icon::Copy.render(12.).text_color(rgb(if copied {
                        self.theme.tokens().accent
                    } else {
                        p.text_muted
                    })))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.write_to_clipboard(gpui::ClipboardItem::new_string(copy_hash.clone()));
                        this.copied_commit = Some(copy_hash.clone());
                        cx.stop_propagation();
                        cx.notify();
                    })),
            )
            .on_click({
                let id = commit.id.clone();
                cx.listener(move |this, _, window, cx| {
                    window.focus(&this.focus, cx);
                    this.select_commit(&id, cx);
                })
            })
    }
}
impl Render for GitGraph {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.theme.palette();
        let tab = if self.comparison_available() {
            self.tab
        } else {
            GraphTab::History
        };
        let comparison_tab = tab != GraphTab::History;
        let show_files = tab == GraphTab::Files;
        let file_changes = self
            .data
            .comparison
            .as_ref()
            .and_then(|comparison| comparison.file_changes.as_ref());
        let file_list_ready = show_files
            && !self.loading
            && self.error.is_none()
            && file_changes.is_some_and(Result::is_ok);
        let use_uniform_list = self.horizontal
            && !comparison_tab
            && !show_files
            && !self.cached_visible_history().0.is_empty();
        let mut body = div()
            .id("git-graph-scroll")
            .debug_selector(|| "git-graph-scroll".into())
            .flex_1()
            .min_h_0()
            .when(use_uniform_list, |d| d.h_full().overflow_hidden())
            .when(!use_uniform_list, |d| {
                d.overflow_y_scroll().track_scroll(&self.scroll)
            })
            .track_focus(&self.focus)
            .tab_index(0)
            .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, window, cx| {
                if this.search.focus_handle(cx).is_focused(window) {
                    return;
                }
                match event.keystroke.key.as_str() {
                    "up" => {
                        this.step_selection(false, cx);
                        cx.stop_propagation();
                    }
                    "down" => {
                        this.step_selection(true, cx);
                        cx.stop_propagation();
                    }
                    "escape" if this.selected.is_some() => {
                        this.clear_selection(cx);
                        cx.stop_propagation();
                    }
                    _ => {}
                }
            }))
            .p_3()
            .flex()
            .flex_col()
            .gap_2();
        if let Some(error) = &self.error {
            body = body.child(
                div()
                    .debug_selector(|| "git-error".into())
                    .flex()
                    .flex_col()
                    .gap_2()
                    .p_2()
                    .rounded(px(8.))
                    .border_1()
                    .border_color(rgb(self.theme.tokens().danger_tint_hover))
                    .bg(rgb(self.theme.tokens().danger_tint))
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(rgb(self.theme.tokens().danger))
                            .child(error.clone()),
                    )
                    .child(self.refresh_button(cx)),
            );
        }
        let content_empty = if comparison_tab {
            self.data.comparison.is_none() && self.data.comparison_error.is_none()
        } else {
            self.data.commits.is_empty()
        };
        if self.loading && content_empty {
            body = body.child(
                div()
                    .debug_selector(|| "git-history-loading-skeleton".into())
                    .flex()
                    .flex_col()
                    .gap_3()
                    .children((0..6usize).map(|index| {
                        div()
                            .flex()
                            .gap_3()
                            .items_start()
                            .child(
                                Skeleton::new(("git-node-loading", index))
                                    .width(12.)
                                    .height(12.)
                                    .rounded(6.)
                                    .theme(self.theme),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .gap_2()
                                    .child(
                                        Skeleton::new(("git-title-loading", index))
                                            .height(12.)
                                            .theme(self.theme),
                                    )
                                    .child(
                                        Skeleton::new(("git-meta-loading", index))
                                            .width(140.)
                                            .height(10.)
                                            .theme(self.theme),
                                    ),
                            )
                    })),
            );
        } else if self.loading {
            body = body.child(div().text_color(rgb(p.text_muted)).child("正在读取 Git…"));
        }
        if show_files {
            if !self.loading && self.error.is_none() {
                let error = file_changes
                    .and_then(|result| result.as_ref().err())
                    .or(self.data.comparison_error.as_ref());
                body = body.child(
                    div().text_color(rgb(p.text_muted)).child(
                        error
                            .cloned()
                            .unwrap_or_else(|| "没有可比较的提交".to_owned()),
                    ),
                );
            }
        } else if comparison_tab {
            if let Some(comparison) = &self.data.comparison {
                for (title, count, commits) in [
                    (
                        "当前分支独有".to_owned(),
                        comparison.current_count,
                        &comparison.current_only,
                    ),
                    (
                        format!("{} 独有", self.data.compare_branch),
                        comparison.target_count,
                        &comparison.target_only,
                    ),
                ] {
                    body = body.child(
                        div()
                            .mt_2()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child(format!("{title} · {count}")),
                    );
                    if count == 0 {
                        body = body.child(div().text_color(rgb(p.text_muted)).child("无独有提交"));
                    }
                    for commit in commits {
                        body = body.child(self.commit_row(commit, None, cx));
                    }
                    if count > commits.len() {
                        body = body.child(
                            div()
                                .text_size(px(11.))
                                .text_color(rgb(p.text_muted))
                                .child(format!("仅显示前 {} 条", commits.len())),
                        );
                    }
                }
            } else if let Some(error) = &self.data.comparison_error {
                body = body.child(error.clone());
            } else if !self.loading {
                body = body.child(
                    div()
                        .text_color(rgb(p.text_muted))
                        .child("选一个对比分支查看差异"),
                );
            }
        } else {
            // Each canvas ends at its row boundary. Keep graph rows contiguous;
            // the outer body's gap is only for notices and the history footer.
            let (visible_indices, visible_lanes) = self.cached_visible_history();
            let visible_count = visible_indices.len();
            if self.horizontal && visible_count > 0 {
                let has_more = self.data.has_more;
                let item_count = visible_count + usize::from(has_more);
                let indices = visible_indices.clone();
                let lanes = visible_lanes.clone();
                let list = gpui::uniform_list(
                    "git-graph-uniform-list",
                    item_count,
                    cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                        range
                            .map(|row_idx| {
                                if row_idx < indices.len() {
                                    let commit = &this.data.commits[indices[row_idx]];
                                    let lane = lanes[row_idx].clone();
                                    this.commit_row(commit, Some(lane), cx).into_any_element()
                                } else {
                                    div()
                                        .h(px(28.))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .child(this.load_more_button(cx))
                                        .into_any_element()
                                }
                            })
                            .collect::<Vec<_>>()
                    }),
                )
                .flex_1()
                .w_full()
                .h_full()
                .track_scroll(&self.uniform_scroll);
                body = body.child(list);
            } else {
                let mut history = div().flex().flex_col().flex_shrink_0();
                for (&commit_idx, lane) in visible_indices.iter().zip(visible_lanes.iter()) {
                    let commit = &self.data.commits[commit_idx];
                    history = history.child(self.commit_row(commit, Some(lane.clone()), cx));
                }
                body = body.child(history);
                if visible_count == 0 && !self.loading && self.error.is_none() {
                    body = body.child(div().text_color(rgb(p.text_muted)).child(
                        if self.data.commits.is_empty() {
                            if self.data.file_filter.is_some() {
                                "该文件尚无提交记录"
                            } else {
                                "尚无提交"
                            }
                        } else {
                            "没有匹配的提交"
                        },
                    ));
                }
                if self.data.has_more {
                    body = body.child(
                        div()
                            .flex()
                            .justify_center()
                            .pt_1()
                            .child(self.load_more_button(cx)),
                    );
                }
            }
        }
        if self.horizontal {
            use gpui::AnimationExt as _;
            let visible_count = if comparison_tab {
                self.data
                    .comparison
                    .as_ref()
                    .map_or(0, |c| c.current_count + c.target_count)
            } else {
                self.cached_visible_history().0.len()
            };
            let center = if file_list_ready {
                div()
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .child(self.branch_files.clone())
                    .into_any_element()
            } else {
                body.p_1().gap_0().into_any_element()
            };
            let right = div()
                .w(px(340.))
                .h_full()
                .min_h_0()
                .flex_shrink_0()
                .border_l_1()
                .border_color(rgb(p.border))
                .child(if self.selected.is_some() {
                    self.details_panel(cx)
                        .with_animation(
                            "git-horizontal-details-enter",
                            gpui::Animation::new(std::time::Duration::from_millis(160))
                                .with_easing(gpui::ease_out_quint()),
                            |view, t| view.opacity(0.65 + 0.35 * t),
                        )
                        .into_any_element()
                } else {
                    div()
                        .size_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .p_4()
                        .text_size(px(11.5))
                        .text_color(rgb(p.text_muted))
                        .child("选择一条提交查看详情与变更文件")
                        .into_any_element()
                });
            return div()
                .id("git-graph")
                .debug_selector(|| "git-graph".into())
                .size_full()
                .min_w_0()
                .min_h_0()
                .flex()
                .flex_col()
                .text_size(px(12.))
                .text_color(rgb(p.text))
                .when(self.background_visible, |graph| graph.bg(rgb(p.surface)))
                .child(self.horizontal_filter_bar(tab, visible_count, window, cx))
                .child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .min_w_0()
                        .flex()
                        .flex_row()
                        .when(self.branch_sidebar_open, |row| {
                            row.child(
                                div()
                                    .h_full()
                                    .overflow_hidden()
                                    .flex_shrink_0()
                                    .child(self.horizontal_branch_sidebar(cx))
                                    .with_animation(
                                        "git-horizontal-branches-enter",
                                        gpui::Animation::new(std::time::Duration::from_millis(160))
                                            .with_easing(gpui::ease_out_quint()),
                                        |view, t| view.w(px(184. * t)),
                                    ),
                            )
                        })
                        .child(center)
                        .when(!show_files, |row| row.child(right)),
                );
        }
        div()
            .id("git-graph")
            .debug_selector(|| "git-graph".into())
            .size_full()
            .min_w_0()
            .flex()
            .flex_col()
            .text_size(px(12.))
            .text_color(rgb(p.text))
            .when(self.background_visible, |graph| graph.bg(rgb(p.surface)))
            .when(self.header_visible, |graph| {
                graph.child(
                    div()
                        .flex()
                        .flex_shrink_0()
                        .items_center()
                        .gap_2()
                        .p_3()
                        .border_b_1()
                        .border_color(rgb(p.border))
                        .child(Icon::GitBranch.render(16.))
                        .child(div().flex_1().child("GitGraph"))
                        .child(self.refresh_button(cx))
                        .child(
                            IconButton::new(Icon::Close, "关闭 GitGraph")
                                .theme(self.theme)
                                .render()
                                .on_click(cx.listener(|_, _, _, cx| {
                                    cx.emit(GitGraphEvent::CloseRequested)
                                })),
                        ),
                )
            })
            .child(self.filter_bar(tab, cx))
            .child(if file_list_ready {
                div()
                    .flex_1()
                    .min_h_0()
                    .child(self.branch_files.clone())
                    .into_any_element()
            } else {
                body.into_any_element()
            })
            .when(!show_files && self.selected.is_some(), |root| {
                root.child(self.details_panel(cx))
            })
    }
}
impl GitGraph {
    fn horizontal_commit_row(
        &self,
        commit: &GitCommit,
        lane: Option<LaneRow>,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let p = self.theme.palette();
        let id = commit.id.clone();
        let selector_id = id.clone();
        let selected = self.selected.as_ref() == Some(&id);
        let chips = reference_chips(&commit.references);
        div()
            .id(SharedString::from(format!("git-commit:{id}")))
            .debug_selector(move || format!("git-commit:{selector_id}"))
            .h(px(28.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap_2()
            .px_2()
            .rounded(px(4.))
            .cursor_pointer()
            .when(selected, |d| d.bg(rgb(p.accent_tint)))
            .hover(|d| d.bg(rgb(p.surface_subtle)))
            .when_some(lane, |d, lane| {
                let width = (lane.width as f32 * 12. + 12.).max(24.);
                d.child(
                    gpui::canvas(
                        |_, _, _| (),
                        move |bounds, _, window, _| {
                            let x = |lane: usize| bounds.left() + px(10. + lane as f32 * 12.);
                            let middle = bounds.center().y;
                            let colors = [p.accent, 0x9b6ed3, 0x38a080, 0xd09a38];
                            for &(from, to, from_node) in &lane.edges {
                                let mut path = gpui::PathBuilder::stroke(px(1.5));
                                path.move_to(point(
                                    x(from),
                                    if from_node { middle } else { bounds.top() },
                                ));
                                path.line_to(point(x(from), middle));
                                path.line_to(point(x(to), bounds.bottom()));
                                if let Ok(path) = path.build() {
                                    window.paint_path(path, rgb(colors[from % colors.len()]));
                                }
                            }
                            if lane.incoming {
                                let mut path = gpui::PathBuilder::stroke(px(1.5));
                                path.move_to(point(x(lane.node), bounds.top()));
                                path.line_to(point(x(lane.node), middle));
                                if let Ok(path) = path.build() {
                                    window.paint_path(path, rgb(colors[lane.node % colors.len()]));
                                }
                            }
                            let mut circle = gpui::PathBuilder::fill();
                            for i in 0..=16 {
                                let angle = i as f32 * std::f32::consts::TAU / 16.;
                                let pt = point(
                                    x(lane.node) + px(3.0 * angle.cos()),
                                    middle + px(3.0 * angle.sin()),
                                );
                                if i == 0 {
                                    circle.move_to(pt);
                                } else {
                                    circle.line_to(pt);
                                }
                            }
                            circle.close();
                            if let Ok(path) = circle.build() {
                                window.paint_path(path, rgb(colors[lane.node % colors.len()]));
                            }
                        },
                    )
                    .w(px(width))
                    .h_full()
                    .flex_shrink_0(),
                )
            })
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(px(12.))
                    .child(highlighted(&commit.summary, &self.query, self.theme)),
            )
            .when(!chips.is_empty(), |row| {
                row.child(div().flex_shrink_0().child(self.reference_row(&chips)))
            })
            .child(
                div()
                    .w(px(104.))
                    .flex_shrink_0()
                    .truncate()
                    .text_size(px(11.))
                    .text_color(rgb(p.text_muted))
                    .child(commit.author.clone()),
            )
            .child(
                div()
                    .w(px(76.))
                    .flex_shrink_0()
                    .text_right()
                    .font_family("monospace")
                    .text_size(px(10.5))
                    .text_color(rgb(p.text_muted))
                    .child(commit.date.clone()),
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                window.focus(&this.focus, cx);
                this.select_commit(&id, cx);
            }))
    }

    fn horizontal_filter_bar(
        &self,
        tab: GraphTab,
        visible_count: usize,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let p = self.theme.palette();
        let history = tab == GraphTab::History;
        let weak = cx.entity().downgrade();
        let has_filters = self.filter_active();
        let branch_focused = self.branch_search.focus_handle(cx).is_focused(window);
        let search_focused = self.search.focus_handle(cx).is_focused(window);
        div()
            .h(px(38.))
            .flex_shrink_0()
            .px_2()
            .flex()
            .items_center()
            .gap_2()
            .border_b_1()
            .border_color(rgb(p.border))
            .child(
                IconButton::new(Icon::Sidebar, "展开或收起分支栏")
                    .plain()
                    .theme(self.theme)
                    .render()
                    .debug_selector(|| "git-horizontal-sidebar-toggle".into())
                    .when(self.branch_sidebar_open, |btn| btn.text_color(rgb(p.text)))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.branch_sidebar_open = !this.branch_sidebar_open;
                        cx.notify();
                    })),
            )
            .when(self.branch_sidebar_open, |bar| {
                bar.child(
                    div()
                        .w(px(156.))
                        .flex_shrink_0()
                        .debug_selector(|| "git-branch-search".into())
                        .child(
                            SearchInput::new("")
                                .control(self.branch_search.clone())
                                .pill()
                                .theme(self.theme)
                                .focused(branch_focused)
                                .full_width()
                                .render(),
                        ),
                )
            })
            .when(self.comparison_available(), |bar| {
                bar.child(
                    div().flex_shrink_0().child(
                        SegmentedControl::new([
                            SegmentOption::new("提交历史").debug_selector("git-tab-history"),
                            SegmentOption::new("分支差异").debug_selector("git-tab-comparison"),
                            SegmentOption::new("文件差异").debug_selector("git-tab-files"),
                        ])
                        .id("git-graph-mode")
                        .selected(match tab {
                            GraphTab::History => 0,
                            GraphTab::Comparison => 1,
                            GraphTab::Files => 2,
                        })
                        .theme(self.theme)
                        .on_change(move |index, _, cx| {
                            let _ = weak.update(cx, |this, cx| {
                                this.tab = match index {
                                    1 => GraphTab::Comparison,
                                    2 => GraphTab::Files,
                                    _ => GraphTab::History,
                                };
                                cx.notify();
                            });
                        })
                        .render(),
                    ),
                )
            })
            .when(!self.data.branches.is_empty(), |bar| {
                bar.child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .flex_shrink_0()
                        .child(
                            div()
                                .text_size(px(11.))
                                .text_color(rgb(p.text_muted))
                                .child("分支"),
                        )
                        .child(self.compare.clone()),
                )
            })
            .when(history, |bar| {
                bar.child(
                    div()
                        .w(px(196.))
                        .flex_shrink_0()
                        .debug_selector(|| "git-history-search".into())
                        .child(
                            SearchInput::new("")
                                .control(self.search.clone())
                                .pill()
                                .theme(self.theme)
                                .focused(search_focused)
                                .full_width()
                                .render(),
                        ),
                )
                .child(
                    div()
                        .flex_shrink_0()
                        .debug_selector(|| "git-filter-author".into())
                        .child(self.author_select.clone()),
                )
                .child(
                    div()
                        .flex_shrink_0()
                        .debug_selector(|| "git-filter-date".into())
                        .child(self.date_select.clone()),
                )
                .when_some(self.data.file_filter.clone(), |bar, path| {
                    let name = path.rsplit('/').next().unwrap_or(&path).to_owned();
                    bar.child(
                        div()
                            .id("git-filter-path-chip")
                            .px_1p5()
                            .py_0p5()
                            .rounded(px(5.))
                            .bg(rgb(p.accent_tint))
                            .text_size(px(11.))
                            .text_color(rgb(p.accent))
                            .flex()
                            .items_center()
                            .gap_1()
                            .cursor_pointer()
                            .on_click(cx.listener(|_, _, _, cx| {
                                cx.emit(GitGraphEvent::ClearFileFilter);
                            }))
                            .child(format!("路径：{name}"))
                            .child(Icon::Close.render(10.)),
                    )
                })
                .child(self.filter_chip(
                    "合并",
                    self.merge_only,
                    "git-filter-merges",
                    |this| this.merge_only = !this.merge_only,
                    cx,
                ))
                .child(self.filter_chip(
                    "有标记",
                    self.labeled_only,
                    "git-filter-labeled",
                    |this| this.labeled_only = !this.labeled_only,
                    cx,
                ))
                .when(has_filters, |bar| {
                    bar.child(
                        div()
                            .id("git-clear-filters")
                            .debug_selector(|| "git-clear-filters".into())
                            .px_1p5()
                            .py_0p5()
                            .rounded(px(4.))
                            .cursor_pointer()
                            .text_size(px(11.))
                            .text_color(rgb(p.accent))
                            .hover(|s| s.bg(rgb(p.accent_tint)))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.clear_all_filters(cx);
                            }))
                            .child("清除筛选"),
                    )
                })
            })
            .child(div().flex_1())
            .child(
                div()
                    .flex_shrink_0()
                    .text_size(px(11.))
                    .text_color(rgb(p.text_muted))
                    .child(format!("{visible_count} 个提交")),
            )
    }

    fn horizontal_branch_sidebar(&self, cx: &mut Context<Self>) -> gpui::Stateful<gpui::Div> {
        let p = self.theme.palette();
        let current = self.data.current_branch.clone();
        let compare = self.data.compare_branch.clone();
        let filter = self.branch_query.trim().to_lowercase();
        let filtered_branches: Vec<&String> = self
            .data
            .branches
            .iter()
            .filter(|b| filter.is_empty() || b.to_lowercase().contains(&filter))
            .collect();
        let mut sidebar = div()
            .id("git-horizontal-branches")
            .w(px(184.))
            .h_full()
            .min_h_0()
            .flex_shrink_0()
            .overflow_y_scroll()
            .border_r_1()
            .border_color(rgb(p.border))
            .p_2()
            .flex()
            .flex_col()
            .gap_0p5();
        if !current.is_empty() && (filter.is_empty() || current.to_lowercase().contains(&filter)) {
            sidebar = sidebar
                .child(
                    div()
                        .px_1p5()
                        .py_1()
                        .text_size(px(10.))
                        .text_color(rgb(p.text_muted))
                        .child("当前分支"),
                )
                .child(
                    div()
                        .px_2()
                        .py_1()
                        .rounded(px(5.))
                        .bg(rgb(p.accent_tint))
                        .flex()
                        .items_center()
                        .gap_1p5()
                        .child(Icon::GitBranch.render(12.).text_color(rgb(p.accent)))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_size(px(11.5))
                                .font_weight(gpui::FontWeight::MEDIUM)
                                .text_color(rgb(p.text))
                                .child(current.clone()),
                        ),
                );
        }
        if !filtered_branches.is_empty() {
            sidebar = sidebar.child(
                div()
                    .px_1p5()
                    .pt_2()
                    .pb_1()
                    .text_size(px(10.))
                    .text_color(rgb(p.text_muted))
                    .child(format!("本地分支 · {}", filtered_branches.len())),
            );
            for branch in filtered_branches {
                let name = branch.clone();
                let is_current = *branch == current;
                let is_compare = *branch == compare && !is_current;
                sidebar = sidebar.child(
                    div()
                        .id(SharedString::from(format!("git-branch-item:{name}")))
                        .px_2()
                        .py_1()
                        .rounded(px(5.))
                        .cursor_pointer()
                        .flex()
                        .items_center()
                        .gap_1p5()
                        .when(is_compare, |d| d.bg(rgb(p.surface_subtle)))
                        .hover(|d| d.bg(rgb(p.surface_subtle)))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if name == this.data.current_branch {
                                this.tab = GraphTab::History;
                                cx.notify();
                            } else {
                                cx.emit(GitGraphEvent::CompareBranch(name.clone()));
                            }
                        }))
                        .child(Icon::GitBranch.render(11.).text_color(rgb(if is_current {
                            p.accent
                        } else {
                            p.text_muted
                        })))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_size(px(11.5))
                                .text_color(rgb(if is_current || is_compare {
                                    p.text
                                } else {
                                    p.text_muted
                                }))
                                .child(branch.clone()),
                        ),
                );
            }
        }
        sidebar
    }

    fn filter_bar(&self, tab: GraphTab, cx: &mut Context<Self>) -> gpui::Div {
        let p = self.theme.palette();
        let history = tab == GraphTab::History;
        let weak = cx.entity().downgrade();
        div()
            .px_3()
            .py_2()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .gap_2()
            .border_b_1()
            .border_color(rgb(p.border))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .child(format!("当前：{}", self.data.current_branch)),
                    )
                    .when(history && self.filter_active(), |row| {
                        row.child(
                            div()
                                .text_size(px(10.))
                                .text_color(rgb(p.text_muted))
                                .child(format!("{} 条", self.cached_visible_history().0.len())),
                        )
                    })
                    .when(history, |row| {
                        row.child(self.filter_chip(
                            "合并",
                            self.merge_only,
                            "git-filter-merges",
                            |this| this.merge_only = !this.merge_only,
                            cx,
                        ))
                        .child(self.filter_chip(
                            "有标记",
                            self.labeled_only,
                            "git-filter-labeled",
                            |this| this.labeled_only = !this.labeled_only,
                            cx,
                        ))
                    }),
            )
            .when_some(self.data.file_filter.clone(), |bar, file_path| {
                bar.child(
                    div()
                        .debug_selector(|| "git-file-filter-banner".into())
                        .flex()
                        .items_center()
                        .gap_1()
                        .px_2()
                        .py_1()
                        .rounded(px(6.))
                        .bg(rgb(p.surface))
                        .border_1()
                        .border_color(rgb(p.border))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_size(px(11.))
                                .text_color(rgb(p.text))
                                .child(format!("文件历史：{file_path}")),
                        )
                        .child(
                            IconButton::new(Icon::Close, "清除文件筛选")
                                .plain()
                                .theme(self.theme)
                                .render()
                                .debug_selector(|| "git-clear-file-filter".into())
                                .on_click(cx.listener(|_, _, _, cx| {
                                    cx.emit(GitGraphEvent::ClearFileFilter);
                                })),
                        ),
                )
            })
            .when(self.data.file_filter.is_none(), |bar| {
                bar.child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child("对比")
                        .child(self.compare.clone()),
                )
                .child(
                    SegmentedControl::new([
                        SegmentOption::new("提交历史").debug_selector("git-tab-history"),
                        SegmentOption::new("分支差异")
                            .debug_selector("git-tab-comparison")
                            .disabled(!self.comparison_available()),
                        SegmentOption::new("文件差异")
                            .debug_selector("git-tab-files")
                            .disabled(!self.comparison_available()),
                    ])
                    .id("git-graph-tabs")
                    .theme(self.theme)
                    .selected(tab as usize)
                    .on_change(move |index, _, cx| {
                        let _ = weak.update(cx, |this, cx| {
                            let tab = match index {
                                1 => GraphTab::Comparison,
                                2 => GraphTab::Files,
                                _ => GraphTab::History,
                            };
                            if tab == GraphTab::Files && this.tab != tab && !this.loading {
                                cx.emit(GitGraphEvent::RefreshFiles);
                            }
                            this.tab = tab;
                            this.scroll = ScrollHandle::new();
                            cx.notify();
                        });
                    }),
                )
            })
            .when(history, |row| {
                row.child(
                    SearchInput::new("搜索提交、Hash、作者")
                        .theme(self.theme)
                        .full_width()
                        .control(self.search.clone())
                        .render(),
                )
            })
    }
}

#[derive(Default)]
struct BranchFileTreeNode {
    directories: std::collections::BTreeMap<String, BranchFileTreeNode>,
    files: std::collections::BTreeMap<String, Vec<usize>>,
    count: usize,
}

fn build_branch_file_tree_rows(
    files: &GitBranchFiles,
    collapsed: &std::collections::HashSet<String>,
) -> Vec<ChangeRow> {
    let mut root = BranchFileTreeNode::default();
    let display_paths: Vec<String> = files
        .files
        .iter()
        .map(|file| crate::paths::display_path(&file.path).replace('\\', "/"))
        .collect();
    for (index, display) in display_paths.iter().enumerate() {
        let mut parts = display.split('/').filter(|p| !p.is_empty()).peekable();
        let mut node = &mut root;
        node.count += 1;
        let mut inserted = false;
        while let Some(part) = parts.next() {
            if parts.peek().is_none() {
                node.files.entry(part.to_owned()).or_default().push(index);
                inserted = true;
            } else {
                node = node.directories.entry(part.to_owned()).or_default();
                node.count += 1;
            }
        }
        if !inserted {
            node.files.entry(display.clone()).or_default().push(index);
        }
    }

    fn flatten(
        node: &BranchFileTreeNode,
        prefix: &str,
        depth: usize,
        files: &GitBranchFiles,
        collapsed: &std::collections::HashSet<String>,
        rows: &mut Vec<ChangeRow>,
    ) {
        for (dir_name, child) in &node.directories {
            let mut path = if prefix.is_empty() {
                dir_name.clone()
            } else {
                format!("{prefix}/{dir_name}")
            };
            let mut label = dir_name.clone();
            let mut child = child;
            while child.files.is_empty()
                && child.directories.len() == 1
                && !collapsed.contains(&path)
            {
                let (next_label, next) = child.directories.first_key_value().unwrap();
                path.push('/');
                path.push_str(next_label);
                label.push('/');
                label.push_str(next_label);
                child = next;
            }
            let is_collapsed = collapsed.contains(&path);
            rows.push(ChangeRow::Directory {
                path: path.clone(),
                label,
                depth,
                count: child.count,
                collapsed: is_collapsed,
                staged: None,
            });
            if !is_collapsed {
                flatten(child, &path, depth + 1, files, collapsed, rows);
            }
        }
        for (file_name, indices) in &node.files {
            for &index in indices {
                let file = &files.files[index];
                let untracked = files.untracked.contains(&file.path);
                rows.push(ChangeRow::File {
                    path: file.path.clone(),
                    label: file_name.clone(),
                    depth,
                    status: untracked.then_some(super::ChangeStatus::Untracked),
                    staged: false,
                    additions: file.additions,
                    deletions: file.deletions,
                    binary: !untracked && file.additions.is_none(),
                });
            }
        }
    }

    let mut rows = Vec::with_capacity(files.files.len());
    flatten(&root, "", 0, files, collapsed, &mut rows);
    rows
}

enum CommitFileTreeRow {
    Directory {
        path: String,
        label: String,
        depth: usize,
        count: usize,
        collapsed: bool,
    },
    File {
        index: usize,
        label: String,
        depth: usize,
    },
}

fn build_commit_file_tree_rows(
    files: &[GitCommitFile],
    collapsed: &std::collections::HashSet<String>,
) -> (Vec<CommitFileTreeRow>, Vec<String>) {
    let mut root = BranchFileTreeNode::default();
    let display_paths: Vec<String> = files
        .iter()
        .map(|file| crate::paths::display_path(&file.path).replace('\\', "/"))
        .collect();
    for (index, display) in display_paths.iter().enumerate() {
        let mut parts = display.split('/').filter(|p| !p.is_empty()).peekable();
        let mut node = &mut root;
        node.count += 1;
        let mut inserted = false;
        while let Some(part) = parts.next() {
            if parts.peek().is_none() {
                node.files.entry(part.to_owned()).or_default().push(index);
                inserted = true;
            } else {
                node = node.directories.entry(part.to_owned()).or_default();
                node.count += 1;
            }
        }
        if !inserted {
            node.files.entry(display.clone()).or_default().push(index);
        }
    }

    fn flatten(
        node: &BranchFileTreeNode,
        prefix: &str,
        depth: usize,
        collapsed: &std::collections::HashSet<String>,
        rows: &mut Vec<CommitFileTreeRow>,
        all_dirs: &mut Vec<String>,
    ) {
        for (dir_name, child) in &node.directories {
            let mut path = if prefix.is_empty() {
                dir_name.clone()
            } else {
                format!("{prefix}/{dir_name}")
            };
            let mut label = dir_name.clone();
            let mut child = child;
            while child.files.is_empty()
                && child.directories.len() == 1
                && !collapsed.contains(&path)
            {
                let (next_label, next) = child.directories.first_key_value().unwrap();
                path.push('/');
                path.push_str(next_label);
                label.push('/');
                label.push_str(next_label);
                child = next;
            }
            all_dirs.push(path.clone());
            let is_collapsed = collapsed.contains(&path);
            rows.push(CommitFileTreeRow::Directory {
                path: path.clone(),
                label,
                depth,
                count: child.count,
                collapsed: is_collapsed,
            });
            if !is_collapsed {
                flatten(child, &path, depth + 1, collapsed, rows, all_dirs);
            }
        }
        for (file_name, indices) in &node.files {
            for &index in indices {
                rows.push(CommitFileTreeRow::File {
                    index,
                    label: file_name.clone(),
                    depth,
                });
            }
        }
    }

    let mut rows = Vec::with_capacity(files.len());
    let mut all_dirs = Vec::new();
    flatten(&root, "", 0, collapsed, &mut rows, &mut all_dirs);
    (rows, all_dirs)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[gpui::test]
    fn structured_details_copy_full_hash_and_emit_file_navigation(cx: &mut gpui::TestAppContext) {
        const ID: &str = "0123456789abcdef0123456789abcdef01234567";
        let (graph, window) = cx.add_window_view(|_, cx| {
            let mut graph = GitGraph::new(cx);
            graph.selected = Some(ID.into());
            graph.set_commit_details(
                GitCommitDetails {
                    id: ID.into(),
                    author: "Author".into(),
                    message: "A clear summary".into(),
                    files: vec![GitCommitFile {
                        path: "src/main.rs".into(),
                        additions: Some(2),
                        deletions: Some(1),
                    }],
                    ..Default::default()
                },
                cx,
            );
            graph
        });
        window.simulate_resize(gpui::size(px(420.), px(700.)));
        let events = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let received = events.clone();
        let _observer = window.new(|cx: &mut Context<()>| {
            cx.subscribe(&graph, move |_, _, event: &GitGraphEvent, _| {
                received.borrow_mut().push(event.clone())
            })
            .detach();
        });
        window.run_until_parked();
        let copy = window.debug_bounds("copy-commit-hash").unwrap();
        window.simulate_click(copy.center(), Default::default());
        window.run_until_parked();
        assert_eq!(window.read_from_clipboard().unwrap().text().unwrap(), ID);
        let message = window.debug_bounds("copy-commit-message").unwrap();
        // 复制信息的按钮跟随标题，不与 Hash 复制图标并排，避免看起来像重复按钮。
        assert!(message.origin.y > copy.origin.y);
        window.simulate_click(message.center(), Default::default());
        window.run_until_parked();
        assert_eq!(
            window.read_from_clipboard().unwrap().text().unwrap(),
            "A clear summary"
        );
        let file = window.debug_bounds("git-file:src/main.rs").unwrap();
        window.simulate_click(file.center(), Default::default());
        window.run_until_parked();
        assert_eq!(
            *events.borrow(),
            vec![GitGraphEvent::OpenFile {
                commit: ID.into(),
                path: "src/main.rs".into()
            }]
        );
        graph.update(window, |g, cx| {
            g.reset(cx);
            g.set_commit_details(
                GitCommitDetails {
                    id: ID.into(),
                    ..Default::default()
                },
                cx,
            );
        });
        graph.read_with(window, |g, _| assert!(g.commit_details.is_none()));
    }
    #[gpui::test]
    fn commit_details_text_is_selectable_and_copyable(cx: &mut gpui::TestAppContext) {
        const ID: &str = "5e9aa54e6e81db9cb0032a186e64922d308ac1c9";
        const SUBJECT: &str = "Merge branch 'feat-member-group-ext-attrs' into private_test";
        const BODY: &str = "Detailed commit body line";
        cx.update(super::super::bind_code_card_keys);
        let (_, window) = cx.add_window_view(|_, cx| {
            let mut graph = GitGraph::new(cx);
            graph.selected = Some(ID.into());
            graph.set_commit_details(
                GitCommitDetails {
                    id: ID.into(),
                    author: "yanguiyuan".into(),
                    authored_at: "2026-12-22T17:45:41+08:00".into(),
                    message: format!("{SUBJECT}\n\n{BODY}"),
                    ..Default::default()
                },
                cx,
            );
            graph
        });
        window.simulate_resize(gpui::size(px(420.), px(700.)));
        window.run_until_parked();

        let subject_bounds = window.debug_bounds("git-commit-subject-text").unwrap();
        window.simulate_click(subject_bounds.center(), Default::default());
        window.simulate_keystrokes("ctrl-a ctrl-c");
        window.run_until_parked();
        assert_eq!(
            window.read_from_clipboard().unwrap().text().unwrap(),
            SUBJECT
        );

        let body_bounds = window.debug_bounds("git-commit-body-text").unwrap();
        window.simulate_click(body_bounds.center(), Default::default());
        window.simulate_keystrokes("ctrl-a ctrl-c");
        window.run_until_parked();
        assert_eq!(window.read_from_clipboard().unwrap().text().unwrap(), BODY);
    }
    #[gpui::test]
    fn history_rows_touch_so_graph_edges_connect_across_commits(cx: &mut gpui::TestAppContext) {
        let commit = |id: &str, parents: &[&str]| GitCommit {
            id: id.into(),
            parents: parents.iter().map(|s| s.to_string()).collect(),
            summary: format!("Commit {id}"),
            references: "HEAD -> feature".into(),
            ..Default::default()
        };
        let (_, window) = cx.add_window_view(|_, cx| {
            let mut graph = GitGraph::new(cx);
            graph.set_data(
                GitGraphData {
                    commits: vec![
                        commit("merge", &["left", "right"]),
                        commit("left", &["base"]),
                        commit("right", &["base"]),
                        commit("base", &[]),
                    ],
                    ..Default::default()
                },
                cx,
            );
            graph
        });
        window.simulate_resize(gpui::size(px(400.), px(700.)));
        window.run_until_parked();
        for pair in [
            "git-commit:merge",
            "git-commit:left",
            "git-commit:right",
            "git-commit:base",
        ]
        .windows(2)
        {
            let previous = window.debug_bounds(pair[0]).unwrap();
            let next = window.debug_bounds(pair[1]).unwrap();
            assert_eq!(
                previous.bottom(),
                next.top(),
                "Graph rows must have no vertical gap"
            );
            assert_eq!(
                previous.left(),
                next.left(),
                "Graph lanes must share a horizontal origin"
            );
            assert_eq!(previous.size.height, px(ROW_HEIGHT));
        }
    }
    #[gpui::test]
    fn undecorated_rows_are_compact_and_still_touch(cx: &mut gpui::TestAppContext) {
        let plain = |id: &str, parents: &[&str]| GitCommit {
            id: id.into(),
            parents: parents.iter().map(|s| s.to_string()).collect(),
            summary: format!("Commit {id}"),
            ..Default::default()
        };
        let (_, window) = cx.add_window_view(|_, cx| {
            let mut graph = GitGraph::new(cx);
            graph.set_data(
                GitGraphData {
                    commits: vec![
                        GitCommit {
                            references: "HEAD -> main, tag: v1".into(),
                            ..plain("tagged", &["plain"])
                        },
                        plain("plain", &[]),
                    ],
                    ..Default::default()
                },
                cx,
            );
            graph
        });
        window.simulate_resize(gpui::size(px(400.), px(700.)));
        window.run_until_parked();
        let tagged = window.debug_bounds("git-commit:tagged").unwrap();
        let plain_row = window.debug_bounds("git-commit:plain").unwrap();
        assert_eq!(tagged.size.height, px(ROW_HEIGHT));
        assert_eq!(plain_row.size.height, px(ROW_HEIGHT_COMPACT));
        assert_eq!(tagged.bottom(), plain_row.top());
    }
    #[gpui::test]
    fn search_and_filters_hide_rows_without_changing_host_data(cx: &mut gpui::TestAppContext) {
        let commit = |id: &str, summary: &str, parents: &[&str], references: &str| GitCommit {
            id: id.into(),
            parents: parents.iter().map(|s| s.to_string()).collect(),
            summary: summary.into(),
            references: references.into(),
            ..Default::default()
        };
        let (graph, window) = cx.add_window_view(|_, cx| {
            let mut graph = GitGraph::new(cx);
            graph.set_data(
                GitGraphData {
                    current_branch: "main".into(),
                    branches: vec!["main".into()],
                    compare_branch: "main".into(),
                    commits: vec![
                        commit(
                            "ffffff",
                            "Merge release",
                            &["aaaaaa", "bbbbbb"],
                            "HEAD -> main",
                        ),
                        commit("aaaaaa", "Add search", &["cccccc"], ""),
                        commit("bbbbbb", "Add filters", &["cccccc"], "tag: v1"),
                        commit("cccccc", "Initial commit", &[], ""),
                    ],
                    ..Default::default()
                },
                cx,
            );
            graph
        });
        window.simulate_resize(gpui::size(px(420.), px(700.)));
        window.run_until_parked();
        assert!(window.debug_bounds("git-commit:aaaaaa").is_some());
        graph.update(window, |graph, cx| {
            graph.merge_only = true;
            cx.notify();
        });
        window.run_until_parked();
        assert!(window.debug_bounds("git-commit:ffffff").is_some());
        assert!(window.debug_bounds("git-commit:aaaaaa").is_none());
        graph.update(window, |graph, cx| {
            graph.merge_only = false;
            graph.labeled_only = true;
            cx.notify();
        });
        window.run_until_parked();
        assert!(window.debug_bounds("git-commit:bbbbbb").is_some());
        assert!(window.debug_bounds("git-commit:cccccc").is_none());
        graph.update(window, |graph, cx| {
            graph.labeled_only = false;
            graph.query = "search".into();
            cx.notify();
        });
        window.run_until_parked();
        assert!(window.debug_bounds("git-commit:aaaaaa").is_some());
        assert!(window.debug_bounds("git-commit:ffffff").is_none());
        graph.read_with(window, |graph, _| {
            assert_eq!(graph.visible_commits().len(), 1);
            assert_eq!(graph.data.commits.len(), 4);
        });
    }
    #[gpui::test]
    fn truncated_history_offers_load_more(cx: &mut gpui::TestAppContext) {
        let (graph, window) = cx.add_window_view(|_, cx| {
            let mut graph = GitGraph::new(cx);
            graph.set_data(
                GitGraphData {
                    current_branch: "main".into(),
                    commits: vec![GitCommit {
                        id: "abcdef12".into(),
                        summary: "A commit".into(),
                        ..Default::default()
                    }],
                    has_more: true,
                    ..Default::default()
                },
                cx,
            );
            graph
        });
        window.simulate_resize(gpui::size(px(400.), px(600.)));
        let events = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let received = events.clone();
        let _observer = window.new(|cx: &mut Context<()>| {
            cx.subscribe(&graph, move |_, _, event: &GitGraphEvent, _| {
                received.borrow_mut().push(event.clone())
            })
            .detach();
        });
        window.run_until_parked();
        let button = window.debug_bounds("git-load-more").unwrap();
        window.simulate_click(button.center(), Default::default());
        window.run_until_parked();
        assert_eq!(*events.borrow(), vec![GitGraphEvent::LoadMore]);
    }
    #[gpui::test]
    fn comparison_tab_requires_a_compare_branch(cx: &mut gpui::TestAppContext) {
        let (graph, window) = cx.add_window_view(|_, cx| GitGraph::new(cx));
        window.simulate_resize(gpui::size(px(400.), px(600.)));
        window.run_until_parked();
        let tab = window.debug_bounds("git-tab-comparison").unwrap();
        window.simulate_click(tab.center(), Default::default());
        window.run_until_parked();
        graph.read_with(window, |graph, _| assert!(graph.tab == GraphTab::History));
    }

    #[gpui::test]
    fn branch_files_and_unique_commits_have_separate_tabs(cx: &mut gpui::TestAppContext) {
        let (graph, window) = cx.add_window_view(|_, cx| {
            let mut graph = GitGraph::new(cx);
            graph.set_data(
                GitGraphData {
                    current_branch: "feature".into(),
                    branches: vec!["master".into(), "feature".into()],
                    compare_branch: "master".into(),
                    comparison: Some(GitComparison {
                        current_count: 1,
                        current_only: vec![GitCommit {
                            id: "feature-commit".into(),
                            ..Default::default()
                        }],
                        file_changes: Some(Ok(GitBranchFiles {
                            base: "base".into(),
                            files: vec![GitCommitFile {
                                path: "main.rs".into(),
                                additions: Some(1),
                                deletions: Some(0),
                            }],
                            ..Default::default()
                        })),
                        ..Default::default()
                    }),
                    ..Default::default()
                },
                cx,
            );
            graph
        });
        window.simulate_resize(gpui::size(px(400.), px(600.)));
        let events = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let received = events.clone();
        let _observer = window.new(|cx: &mut Context<()>| {
            cx.subscribe(&graph, move |_, _, event: &GitGraphEvent, _| {
                received.borrow_mut().push(event.clone())
            })
            .detach();
        });
        let click = |window: &mut gpui::VisualTestContext, selector| {
            window.run_until_parked();
            let position = window.debug_bounds(selector).unwrap().center();
            window.simulate_click(position, Default::default());
            window.run_until_parked();
        };
        click(window, "git-tab-comparison");
        assert!(window.debug_bounds("git-commit:feature-commit").is_some());
        click(window, "git-tab-files");
        assert!(window.debug_bounds("git-commit:feature-commit").is_none());
        click(window, "change-file:main.rs:false");
        assert_eq!(
            *events.borrow(),
            [
                GitGraphEvent::RefreshFiles,
                GitGraphEvent::OpenComparedFile {
                    base: "base".into(),
                    path: "main.rs".into(),
                }
            ]
        );
        let file_pos = window
            .debug_bounds("change-file:main.rs:false")
            .unwrap()
            .center();
        window.simulate_event(gpui::MouseDownEvent {
            button: gpui::MouseButton::Left,
            position: file_pos,
            click_count: 2,
            ..Default::default()
        });
        window.simulate_event(gpui::MouseUpEvent {
            button: gpui::MouseButton::Left,
            position: file_pos,
            click_count: 2,
            ..Default::default()
        });
        window.run_until_parked();
        assert_eq!(
            events.borrow().last(),
            Some(&GitGraphEvent::OpenFilePreview {
                path: "main.rs".into(),
            })
        );
    }
    #[test]
    fn merge_lanes_join_existing_parent_without_duplicate_lanes() {
        let commit = |id: &str, parents: &[&str]| GitCommit {
            id: id.into(),
            parents: parents.iter().map(|s| s.to_string()).collect(),
            ..Default::default()
        };
        let layout = lanes(&[
            commit("merge", &["left", "right"]),
            commit("left", &["base"]),
            commit("right", &["base"]),
            commit("base", &[]),
        ]);
        assert_eq!(layout[0].edges, vec![(0, 0, true), (0, 1, true)]);
        assert_eq!(layout[2].edges, vec![(0, 0, false), (1, 0, true)]);
        assert_eq!(layout[3].width, 1);
    }
    #[test]
    fn reference_chips_split_head_branches_remotes_and_tags() {
        assert_eq!(
            reference_chips("HEAD -> main, origin/main, origin/HEAD, tag: v1.2"),
            vec![
                ("HEAD".to_owned(), RefKind::Head),
                ("main".to_owned(), RefKind::Local),
                ("origin/main".to_owned(), RefKind::Remote),
                ("origin/HEAD".to_owned(), RefKind::Head),
                ("v1.2".to_owned(), RefKind::Tag),
            ]
        );
        assert_eq!(
            reference_chips("feature/x"),
            vec![("feature/x".to_owned(), RefKind::Remote)]
        );
        assert!(reference_chips("").is_empty());
        assert!(reference_chips(" , ").is_empty());
    }

    #[gpui::test]
    fn commit_selection_emits_event_and_project_reset_rejects_stale_details(
        cx: &mut gpui::TestAppContext,
    ) {
        let (graph, window) = cx.add_window_view(|_, cx| {
            let mut graph = GitGraph::new(cx);
            graph.set_data(
                GitGraphData {
                    current_branch: "feature".into(),
                    branches: vec!["master".into(), "feature".into()],
                    compare_branch: "master".into(),
                    commits: vec![GitCommit {
                        id: "abcdef12".into(),
                        summary: "A commit".into(),
                        ..Default::default()
                    }],
                    ..Default::default()
                },
                cx,
            );
            graph
        });
        window.simulate_resize(gpui::size(px(400.), px(600.)));
        let events = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let received = events.clone();
        let _observer = window.new(|cx: &mut Context<()>| {
            cx.subscribe(&graph, move |_, _, event: &GitGraphEvent, _| {
                received.borrow_mut().push(event.clone())
            })
            .detach();
        });
        window.run_until_parked();
        let row = window.debug_bounds("git-commit:abcdef12").unwrap();
        window.simulate_click(row.center(), Default::default());
        window.run_until_parked();
        assert_eq!(
            *events.borrow(),
            vec![GitGraphEvent::SelectCommit("abcdef12".into())]
        );
        assert!(window.debug_bounds("git-commit-details").is_some());
        graph.update(window, |g, cx| {
            g.reset(cx);
            g.set_details("abcdef12", "stale".into(), cx);
        });
        graph.read_with(window, |g, _| {
            assert!(g.details.is_none());
            assert!(g.data.commits.is_empty());
        });
    }

    #[gpui::test]
    fn file_filter_banner_hides_branch_tabs_and_emits_clear_event(cx: &mut gpui::TestAppContext) {
        let (graph, window) = cx.add_window_view(|_, cx| {
            let mut graph = GitGraph::new(cx);
            graph.set_data(
                GitGraphData {
                    current_branch: "main".into(),
                    branches: vec!["main".into()],
                    file_filter: Some("src/image_cache.rs".into()),
                    commits: vec![GitCommit {
                        id: "12345678".into(),
                        summary: "update image cache".into(),
                        ..Default::default()
                    }],
                    ..Default::default()
                },
                cx,
            );
            graph
        });
        window.simulate_resize(gpui::size(px(400.), px(600.)));
        let events = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let received = events.clone();
        let _observer = window.new(|cx: &mut Context<()>| {
            cx.subscribe(&graph, move |_, _, event: &GitGraphEvent, _| {
                received.borrow_mut().push(event.clone())
            })
            .detach();
        });
        window.run_until_parked();
        assert!(window.debug_bounds("git-file-filter-banner").is_some());
        assert!(window.debug_bounds("git-tab-comparison").is_none());
        let clear = window.debug_bounds("git-clear-file-filter").unwrap();
        window.simulate_click(clear.center(), Default::default());
        window.run_until_parked();
        assert_eq!(*events.borrow(), vec![GitGraphEvent::ClearFileFilter]);
    }

    #[gpui::test]
    fn branch_files_render_as_collapsible_tree_with_compacted_folders(
        cx: &mut gpui::TestAppContext,
    ) {
        let (graph, window) = cx.add_window_view(|_, cx| {
            let mut graph = GitGraph::new(cx);
            graph.set_data(
                GitGraphData {
                    current_branch: "feat/tree".into(),
                    branches: vec!["master".into(), "feat/tree".into()],
                    compare_branch: "master".into(),
                    comparison: Some(GitComparison {
                        file_changes: Some(Ok(GitBranchFiles {
                            base: "base-sha".into(),
                            files: vec![
                                GitCommitFile {
                                    path: "go.mod".into(),
                                    additions: Some(1),
                                    deletions: Some(1),
                                },
                                GitCommitFile {
                                    path: "internal/imlogic/app/chat_rule.go".into(),
                                    additions: Some(32),
                                    deletions: Some(0),
                                },
                                GitCommitFile {
                                    path: "internal/imlogic/app/model/chat_rule.go".into(),
                                    additions: Some(24),
                                    deletions: Some(0),
                                },
                            ],
                            ..Default::default()
                        })),
                        ..Default::default()
                    }),
                    ..Default::default()
                },
                cx,
            );
            graph
        });
        window.simulate_resize(gpui::size(px(420.), px(600.)));
        window.run_until_parked();

        let files_tab = window.debug_bounds("git-tab-files").unwrap().center();
        window.simulate_click(files_tab, Default::default());
        window.run_until_parked();

        // Single-child chain `internal -> imlogic -> app` is compacted into one folder row.
        let dir_bounds = window
            .debug_bounds("change-directory:internal/imlogic/app")
            .expect("compacted directory row should render");
        assert!(
            window
                .debug_bounds("change-file:internal/imlogic/app/chat_rule.go:false")
                .is_some()
        );
        assert!(window.debug_bounds("change-file:go.mod:false").is_some());

        // Clicking the directory collapses its children while keeping root files visible.
        window.simulate_click(dir_bounds.center(), Default::default());
        window.run_until_parked();
        assert!(
            window
                .debug_bounds("change-file:internal/imlogic/app/chat_rule.go:false")
                .is_none(),
            "children should hide when directory is collapsed"
        );
        assert!(window.debug_bounds("change-file:go.mod:false").is_some());

        // Clicking again expands the directory back.
        let dir_bounds = window
            .debug_bounds("change-directory:internal/imlogic/app")
            .unwrap();
        window.simulate_click(dir_bounds.center(), Default::default());
        window.run_until_parked();
        assert!(
            window
                .debug_bounds("change-file:internal/imlogic/app/chat_rule.go:false")
                .is_some(),
            "children should reappear when directory is expanded"
        );
        let _ = graph;
    }

    #[gpui::test]
    fn commit_details_files_render_as_collapsible_tree(cx: &mut gpui::TestAppContext) {
        const ID: &str = "bfe3e7e2331bf8745c12bc6f968dc1ef63fcb267";
        let (graph, window) = cx.add_window_view(|_, cx| {
            let mut graph = GitGraph::new(cx);
            graph.selected = Some(ID.into());
            graph.set_commit_details(
                GitCommitDetails {
                    id: ID.into(),
                    author: "Yanguiyuan".into(),
                    message: "refactor(glint-agent): 重构模型选择器".into(),
                    files: vec![
                        GitCommitFile {
                            path: "crates/glint-agent/src/database.rs".into(),
                            additions: Some(5),
                            deletions: Some(3),
                        },
                        GitCommitFile {
                            path: "crates/glint-agent/src/external_agent.rs".into(),
                            additions: Some(8),
                            deletions: Some(0),
                        },
                        GitCommitFile {
                            path: "Cargo.toml".into(),
                            additions: Some(1),
                            deletions: Some(0),
                        },
                    ],
                    ..Default::default()
                },
                cx,
            );
            graph
        });
        window.simulate_resize(gpui::size(px(460.), px(700.)));
        window.run_until_parked();

        // Single-child directory chain `crates -> glint-agent -> src` is compacted.
        let dir_bounds = window
            .debug_bounds("git-file-dir:crates/glint-agent/src")
            .expect("compacted commit directory row should render");
        assert!(
            window
                .debug_bounds("git-file:crates/glint-agent/src/database.rs")
                .is_some()
        );
        assert!(
            window
                .debug_bounds("git-file:crates/glint-agent/src/external_agent.rs")
                .is_some()
        );
        assert!(window.debug_bounds("git-file:Cargo.toml").is_some());

        // Clicking the directory collapses its children while keeping root files visible.
        window.simulate_click(dir_bounds.center(), Default::default());
        window.run_until_parked();
        assert!(
            window
                .debug_bounds("git-file:crates/glint-agent/src/database.rs")
                .is_none()
        );
        assert!(window.debug_bounds("git-file:Cargo.toml").is_some());

        // Clicking "展开全部" expands all directories back.
        let toggle_all = window
            .debug_bounds("git-commit-files-toggle-all")
            .expect("toggle-all button should render");
        window.simulate_click(toggle_all.center(), Default::default());
        window.run_until_parked();
        assert!(
            window
                .debug_bounds("git-file:crates/glint-agent/src/database.rs")
                .is_some()
        );
        let _ = graph;
    }
}
