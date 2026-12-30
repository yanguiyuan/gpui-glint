//! Data models, events, filters, and DAG lane layout for [`GitGraph`].

use super::*;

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
    /// Git file change status (`A`/`M`/`D`/`R`/`U`), used for status coloring like Git Changes.
    pub status: Option<ChangeStatus>,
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
    /// Full diff against target branch tip (e.g. `git diff <target>`).
    pub file_changes: Option<Result<GitBranchFiles, String>>,
    /// Branch-only diff since merge-base (e.g. `git diff $(git merge-base <target> HEAD)`).
    pub branch_changes: Option<Result<GitBranchFiles, String>>,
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
    /// Remote-tracking branches (e.g. `origin/main`), selectable as comparison targets.
    pub remote_branches: Vec<String>,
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
    OpenCommit(String),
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
pub(super) struct LaneRow {
    pub(super) node: usize,
    pub(super) incoming: bool,
    pub(super) edges: Vec<(usize, usize, bool)>, // true: node -> parent; false: passing lane
    pub(super) width: usize,
}
pub(super) fn lanes(commits: &[GitCommit]) -> Vec<LaneRow> {
    lanes_for(&commits.iter().collect::<Vec<_>>())
}
pub(super) fn lanes_for(commits: &[&GitCommit]) -> Vec<LaneRow> {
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
pub(super) enum RefKind {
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
pub(super) fn reference_chips(references: &str) -> Vec<(String, RefKind)> {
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

pub(super) fn short_id(id: &str) -> String {
    id.chars().take(8).collect()
}

/// Decorate one text run with search matches while keeping truncation intact.
pub(super) fn highlighted(text: &str, query: &str, theme: ThemePreset) -> StyledText {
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
pub(super) enum GraphTab {
    History,
    Comparison,
    BranchFiles,
    Files,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum DateRangeFilter {
    #[default]
    All,
    Today,
    Days7,
    Days30,
    Days90,
}

impl DateRangeFilter {
    pub(super) fn from_value(value: &str) -> Self {
        match value {
            "today" => Self::Today,
            "7d" => Self::Days7,
            "30d" => Self::Days30,
            "90d" => Self::Days90,
            _ => Self::All,
        }
    }

    pub(super) fn matches(self, date_str: &str) -> bool {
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

pub(super) const AUTHOR_FILTER_ALL: &str = "all";
pub(super) const AUTHOR_FILTER_ME: &str = "__me__";

#[derive(Clone, PartialEq, Eq)]
pub(super) struct FilteredHistoryKey {
    pub(super) data_version: u64,
    pub(super) query: String,
    pub(super) merge_only: bool,
    pub(super) labeled_only: bool,
    pub(super) author_filter: Option<String>,
    pub(super) date_filter: DateRangeFilter,
}

pub(super) struct FilteredHistoryCache {
    pub(super) key: FilteredHistoryKey,
    pub(super) indices: std::rc::Rc<Vec<usize>>,
    pub(super) lanes: std::rc::Rc<Vec<LaneRow>>,
}

