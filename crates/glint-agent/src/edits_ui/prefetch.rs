use super::*;

pub(super) type ListLink = Rc<RefCell<Option<(gpui::ListState, usize)>>>;

pub(super) const DIFF_PREFETCH_DELAY: Duration = Duration::from_millis(150);
pub(super) const DIFF_PREFETCH_CAPACITY: usize = 24;
pub(super) const DIFF_ON_DEMAND_DIRECTORIES: &[&str] = &[
    "vendor",
    "node_modules",
    "third_party",
    "target",
    "dist",
    "build",
    "generated",
    ".next",
];

pub(super) fn diff_on_demand(label: &str) -> bool {
    let Some((directory, _)) = label.rsplit_once('/') else {
        return false;
    };
    directory.split('/').any(|part| {
        DIFF_ON_DEMAND_DIRECTORIES
            .iter()
            .any(|directory| part.eq_ignore_ascii_case(directory))
    })
}

pub(super) type DiffKey = (Uuid, bool, bool);
pub(super) struct DiffPreview {
    pub(super) change: Change,
    pub(super) prepared: gpui_glint::components::PreparedDiff,
    pub(super) cacheable: bool,
}
pub(super) type DiffLoadResult = Result<DiffPreview, crate::workspace_diff::LoadError>;

pub(super) fn prepare_workspace_diff(
    source: &crate::workspace_diff::Source,
    manual: bool,
    side_by_side: bool,
) -> DiffLoadResult {
    let mut change = crate::workspace_diff::load_with_options(source, manual)?;
    let lines = change.take_lines();
    let cacheable = lines.len() <= 4_000
        && change.before.as_deref().map_or(0, str::len) + change.after.len() <= 256 * 1024;
    let prepared = DiffCard::prepare(lines, side_by_side);
    Ok(DiffPreview {
        change,
        prepared,
        cacheable,
    })
}

#[derive(Default)]
pub(crate) struct DiffPrefetch {
    pub(super) files: Rc<Vec<Change>>,
    side_by_side: bool,
    next: usize,
    pub(super) attempted: HashSet<DiffKey>,
    pub(super) ready: HashMap<DiffKey, DiffPreview>,
    // A click on this same version can take over the result of the current read.
    pub(super) active: Option<(DiffKey, Option<oneshot::Sender<DiffLoadResult>>)>,
}

impl DiffPrefetch {
    pub(super) fn update_inventory(&mut self, files: &Rc<Vec<Change>>, side_by_side: bool) {
        if self.side_by_side == side_by_side && Rc::ptr_eq(&self.files, files) {
            return;
        }
        let ids: HashSet<_> = files.iter().map(|file| file.id).collect();
        let valid = |(id, _, layout): &DiffKey| *layout == side_by_side && ids.contains(id);
        self.ready.retain(|key, _| valid(key));
        self.attempted.retain(valid);
        self.files = files.clone();
        self.side_by_side = side_by_side;
        self.next = 0;
    }

    pub(super) fn has_pending(&self) -> bool {
        self.next < self.files.len() * 2 && self.ready.len() < DIFF_PREFETCH_CAPACITY
    }

    pub(super) fn next_source(
        &mut self,
        sources: &HashMap<PathBuf, crate::workspace_diff::Source>,
    ) -> Option<(DiffKey, crate::workspace_diff::Source)> {
        while self.has_pending() {
            let file = &self.files[self.next / 2];
            let staged = self.next % 2 == 1;
            self.next += 1;
            let Some(source) = sources.get(&file.path) else {
                continue;
            };
            let changed = if staged {
                source.staged
            } else {
                source.unstaged
            };
            let key = (file.id, staged, self.side_by_side);
            if changed && !diff_on_demand(&source.label) && self.attempted.insert(key) {
                self.active = Some((key, None));
                return Some((key, source.for_layer(staged)));
            }
        }
        None
    }

    pub(super) fn finish(&mut self, key: DiffKey, result: DiffLoadResult) {
        let Some((_, waiter)) = self.active.take() else {
            return;
        };
        if let Some(waiter) = waiter {
            let _ = waiter.send(result);
        } else if self.attempted.contains(&key)
            && let Ok(preview) = result
            && preview.cacheable
        {
            self.ready.insert(key, preview);
        }
    }
}

pub(super) fn change_file_label(label: &str, tree: bool) -> String {
    if tree {
        label.rsplit('/').next().unwrap_or(label).to_owned()
    } else {
        label.to_owned()
    }
}

pub(super) fn change_directory(row: &crate::workspace_tree::Row, staged: Option<bool>) -> ChangeRow {
    let crate::workspace_tree::Row::Directory {
        path,
        label,
        depth,
        count,
        collapsed,
    } = row
    else {
        unreachable!("expected a change directory")
    };
    ChangeRow::Directory {
        path: path.clone(),
        label: label.clone(),
        depth: *depth,
        count: *count,
        collapsed: *collapsed,
        staged,
    }
}

pub(super) fn file_status_style(
    status: crate::workspace_diff::FileStatus,
    theme: ThemePreset,
) -> (&'static str, u32) {
    use crate::workspace_diff::FileStatus;
    if theme.is_solid_ide_dark() {
        let t = theme.tokens();
        return match status {
            FileStatus::Added => ("新增", t.success),
            FileStatus::Modified => ("修改", t.accent),
            FileStatus::Deleted => ("删除", t.danger),
            FileStatus::Renamed => ("重命名", t.accent_hover),
            FileStatus::Untracked => ("未跟踪", t.success),
        };
    }
    let dark = theme.is_dark();
    match status {
        FileStatus::Added => ("新增", if dark { 0x4bc26b } else { 0x257235 }),
        FileStatus::Modified => ("修改", if dark { 0xe5c07b } else { 0x966300 }),
        FileStatus::Deleted => ("删除", if dark { 0xff7b72 } else { 0xb42318 }),
        FileStatus::Renamed => ("重命名", if dark { 0x79b8ff } else { 0x0969da }),
        FileStatus::Untracked => ("未跟踪", if dark { 0xa8b0bd } else { 0x6e7781 }),
    }
}

#[derive(Clone)]
pub(crate) enum GitRow {
    Group(bool, usize),
    Directory(bool, crate::workspace_tree::Row),
    File(bool, usize, usize),
}

pub(super) enum StageTarget {
    Files(Vec<crate::workspace_diff::Source>),
    Group(bool),
    Directory(String, bool),
}

impl GitRow {
    pub(super) fn key(&self, files: &[Change]) -> String {
        match self {
            Self::Group(staged, _) => format!("group:{staged}"),
            Self::Directory(staged, crate::workspace_tree::Row::Directory { path, .. }) => {
                format!("dir:{staged}:{path}")
            }
            Self::File(staged, index, _) => {
                format!("file:{staged}:{}", files[*index].path.display())
            }
            _ => unreachable!(),
        }
    }
}

pub(crate) struct VirtualFiles {
    pub(super) files: Rc<Vec<Change>>,
    pub(super) rows: Option<Rc<Vec<crate::workspace_tree::Row>>>,
    pub(super) scope: String,
    pub(super) state: gpui::ListState,
    pub(super) expanded: bool,
    pub(super) measured_width: gpui::Pixels,
    pub(super) prefix: usize,
    pub(super) conflict_rows: Rc<Vec<crate::workspace_tree::Row>>,
}
pub(super) fn watch_row<V: 'static>(view: &Entity<V>, link: ListLink, cx: &mut Context<AgentWorkspace>) {
    cx.observe(view, move |_, _, cx| {
        if let Some((list, index)) = &*link.borrow() {
            if *index < list.item_count() {
                list.remeasure_items(*index..*index + 1);
            }
            cx.notify();
        }
    })
    .detach();
}

