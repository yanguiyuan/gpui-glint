use gpui::{
    AppContext as _, Context, Entity, FontWeight, InteractiveElement, ParentElement, Styled, Task,
    div, px, rgb,
};
use gpui_glint::components::{CodeCard, CodeCardEvent, Icon};
use gpui_glint::theme::ThemePreset;
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    path::PathBuf,
    rc::Rc,
};

mod render;

pub type ListLink = Rc<RefCell<Option<(gpui::ListState, usize)>>>;

const LARGE_CONFLICT_DISABLE_WRAP_BYTES: usize = 512 * 1024;
pub(super) const CONFLICT_CONTEXT_VISIBLE: usize = 3;
pub(super) const CONFLICT_CONTEXT_STEP: usize = 10;

pub fn conflict_status_style(
    kind: crate::merge_conflicts::ConflictKind,
    theme: ThemePreset,
) -> (&'static str, u32) {
    use crate::merge_conflicts::ConflictKind;
    let dark = theme.is_dark();
    match kind {
        ConflictKind::BothModified => ("双方修改", if dark { 0xfb923c } else { 0xb45309 }),
        ConflictKind::BothAdded => ("双方新增", if dark { 0xc4b5fd } else { 0x7c3aed }),
        ConflictKind::DeletedByUs => ("当前侧删除", if dark { 0xff7b72 } else { 0xb42318 }),
        ConflictKind::DeletedByThem => ("传入侧删除", if dark { 0xfda4af } else { 0xbe185d }),
        ConflictKind::BothDeleted => ("双方删除", if dark { 0xf87171 } else { 0x991b1b }),
        ConflictKind::AddedByUs => ("当前侧新增", if dark { 0x4bc26b } else { 0x257235 }),
        ConflictKind::AddedByThem => ("传入侧新增", if dark { 0x5eead4 } else { 0x0f766e }),
        ConflictKind::Other => ("冲突", if dark { 0xfb923c } else { 0xb45309 }),
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct ConflictContextExpansion {
    pub(super) top: usize,
    pub(super) bottom: usize,
    pub(super) all: bool,
}

impl ConflictContextExpansion {
    pub(super) const ALL: Self = Self {
        top: 0,
        bottom: 0,
        all: true,
    };
}

pub(super) struct ConflictCache {
    pub(super) hunk_start_lines: Result<Vec<usize>, String>,
    pub(super) has_markers: bool,
    pub(super) dirty: bool,
}

impl ConflictCache {
    fn compute(content: &str, original: &str) -> Self {
        Self {
            hunk_start_lines: crate::merge_conflicts::hunk_start_lines(content),
            has_markers: crate::merge_conflicts::has_markers(content),
            dirty: content != original,
        }
    }
}

/// Drafts save and stage automatically once all conflict markers are removed.
pub struct ConflictView {
    pub tree_depth: Option<usize>,
    pub list_link: ListLink,
    pub file: crate::merge_conflicts::Conflict,
    pub project: PathBuf,
    pub(super) bridge: Option<crate::bridge::AgentBridgeHandle>,
    pub(super) language: &'static str,
    pub expanded: bool,
    pub(super) expand_generation: u64,
    pub(super) standalone: bool,
    pub(super) conflict_editor_enabled: bool,
    /// Conflict hunks in the pristine file, shown in the collapsed badge.
    pub count: usize,
    /// Cached conflict metadata updated only on editor content changes.
    pub(super) conflict_cache: ConflictCache,
    /// Editable merged result with line numbers and syntax highlighting.
    pub editor: Entity<CodeCard>,
    /// Scroll chain for the capped merge-result viewport inside the list.
    pub(super) result_scroll: gpui::ScrollHandle,
    pub(super) detail_scroll: Option<gpui::ScrollHandle>,
    reveal_revision: Option<u64>,
    pub(super) reveal_hunk: Rc<Cell<usize>>,
    pub(super) reveal_pending: Rc<Cell<bool>>,
    auto_resolve_task: Option<Task<()>>,
    /// Read-only highlighted previews keyed by (hunk index, side).
    pub sides: RefCell<HashMap<(usize, usize), Entity<CodeCard>>>,
    /// Expansion state for collapsed unchanged context blocks around conflicts.
    pub(super) context_expansions: HashMap<usize, ConflictContextExpansion>,
    pub notice: Option<String>,
    pub task: Option<Task<()>>,
}

pub struct ConflictResolved;

impl gpui::EventEmitter<ConflictResolved> for ConflictView {}

/// Build the conflict request: instruction text plus the file snapshot as a
/// separate reference attachment, so history shows a compact highlighted diff
/// reference with its own icon instead of an inline JSON blob.
pub fn conflict_submission(
    file: &crate::merge_conflicts::Conflict,
) -> gpui_glint::components::ComposerSubmission {
    let (mut text, snapshot) = crate::merge_conflicts::agent_request(file);
    let mut references = Vec::new();
    if let Some((name, content)) = snapshot {
        let mut reference =
            gpui_glint::components::ComposerReference::conflict_snapshot(name, &content);
        reference.token = reference.label();
        text.push('\n');
        text.push_str(&reference.token);
        references.push(reference);
    }
    gpui_glint::components::ComposerSubmission {
        text: text.into(),
        references,
        images: Vec::new(),
    }
}

impl ConflictView {
    pub(super) fn theme(&self, cx: &gpui::App) -> ThemePreset {
        gpui_glint::theme::active_theme(cx)
    }

    pub fn file_header(&self, cx: &gpui::App) -> gpui::Div {
        let p = self.theme(cx).palette();
        div()
            .debug_selector(|| "current-conflict-file".into())
            .h(px(38.))
            .flex_shrink_0()
            .px_3()
            .flex()
            .items_center()
            .gap_2()
            .border_b_1()
            .border_color(rgb(p.border))
            .bg(rgb(p.surface))
            .text_size(px(12.))
            .text_color(rgb(p.text))
            .child(Icon::GitConflict.render(14.).text_color(rgb(p.accent)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .font_weight(FontWeight::MEDIUM)
                    .child(self.file.label.clone()),
            )
            .child(
                div()
                    .text_size(px(11.))
                    .text_color(rgb(p.text_muted))
                    .child("正在解决冲突"),
            )
    }

    pub fn ask_agent(&mut self, cx: &mut Context<Self>) {
        let Some(bridge) = self.bridge.clone() else {
            return;
        };
        if self.task.is_some() {
            return;
        }
        if self.conflict_cache.dirty {
            self.notice =
                Some("存在未保存的合并草稿，请先保存或重置草稿，避免 Agent 覆盖手动修改。".into());
            self.expanded = true;
            cx.notify();
            return;
        }
        let submission = conflict_submission(&self.file);
        let result = bridge.resolve_conflict_with_agent(&self.project, submission, cx);
        self.notice = Some(match result {
            Ok(()) => "已请求 Agent 解决此文件；完成后刷新工作区审阅。".into(),
            Err(error) => error,
        });
        self.expanded = true;
        cx.notify();
    }

    pub fn new(
        file: crate::merge_conflicts::Conflict,
        project: PathBuf,
        bridge: Option<crate::bridge::AgentBridgeHandle>,
        cx: &mut Context<Self>,
    ) -> Self {
        let conflict_cache = ConflictCache::compute(&file.original, &file.original);
        let count = conflict_cache
            .hunk_start_lines
            .as_ref()
            .map(Vec::len)
            .unwrap_or(0);
        let language = crate::change::language(&file.path);
        let large_file = file.original.len() > LARGE_CONFLICT_DISABLE_WRAP_BYTES;
        let editor = cx.new(|cx| {
            let mut card = CodeCard::new(cx, language, file.original.clone()).show_header(false);
            if large_file {
                card = card.soft_wrap(false);
            }
            card
        });
        cx.subscribe(&editor, |this, _, event: &CodeCardEvent, cx| {
            if matches!(event, CodeCardEvent::Changed(_)) {
                this.refresh_conflict_cache(cx);
                this.schedule_auto_resolve(cx);
                cx.notify();
            }
        })
        .detach();
        Self {
            list_link: Default::default(),
            tree_depth: None,
            file,
            project,
            bridge,
            language,
            expanded: false,
            expand_generation: 0,
            standalone: false,
            conflict_editor_enabled: false,
            count,
            conflict_cache,
            editor,
            result_scroll: gpui::ScrollHandle::new(),
            detail_scroll: None,
            reveal_revision: None,
            reveal_hunk: Rc::new(Cell::new(0)),
            reveal_pending: Rc::new(Cell::new(false)),
            auto_resolve_task: None,
            sides: Default::default(),
            context_expansions: HashMap::new(),
            notice: None,
            task: None,
        }
    }

    pub(super) fn refresh_conflict_cache(&mut self, cx: &gpui::App) {
        let content = self.editor.read(cx).content();
        self.conflict_cache = ConflictCache::compute(content, &self.file.original);
    }

    pub fn standalone(mut self, value: bool) -> Self {
        self.standalone = value;
        self
    }

    pub fn reveal(
        &mut self,
        scroll: gpui::ScrollHandle,
        revision: u64,
        cx: &mut Context<Self>,
    ) {
        self.detail_scroll = Some(scroll);
        if self.reveal_revision != Some(revision) {
            self.reveal_revision = Some(revision);
            self.expanded = true;
            if self.standalone {
                self.reveal_pending.set(false);
                self.reveal_editor_conflict(true, cx);
            } else {
                self.reveal_pending.set(true);
                cx.notify();
            }
        }
    }

    pub fn reveal_now(&mut self, scroll: gpui::ScrollHandle, cx: &mut Context<Self>) {
        self.detail_scroll = Some(scroll);
        self.expanded = true;
        if self.standalone {
            self.reveal_pending.set(false);
            self.reveal_editor_conflict(true, cx);
        } else {
            self.reveal_hunk.set(0);
            self.reveal_pending.set(true);
            cx.notify();
        }
    }

    fn reveal_editor_conflict(&mut self, nearest: bool, cx: &mut Context<Self>) {
        let current_line = self.editor.read(cx).navigation_position().0;
        if let Ok(lines) = &self.conflict_cache.hunk_start_lines
            && !lines.is_empty()
        {
            let target_index = if nearest {
                let pos = lines.partition_point(|&line| line < current_line);
                if pos == 0 {
                    0
                } else if pos >= lines.len() {
                    lines.len() - 1
                } else if current_line.abs_diff(lines[pos - 1]) <= lines[pos].abs_diff(current_line)
                {
                    pos - 1
                } else {
                    pos
                }
            } else {
                self.reveal_hunk.get().min(lines.len() - 1)
            };
            self.reveal_hunk.set(target_index);
            let line = lines[target_index];
            self.editor
                .update(cx, |editor, cx| editor.reveal_line_range(line, line, cx));
            cx.notify();
            return;
        }
        // Fallback when conflict markers are malformed/unmatched: jump to the nearest marker line.
        let nearest_marker = {
            let text = self.editor.read(cx).content();
            text.lines()
                .enumerate()
                .filter_map(|(idx, line)| {
                    (line.starts_with("<<<<<<<")
                        || line.starts_with("=======")
                        || line.starts_with("|||||||")
                        || line.starts_with(">>>>>>>"))
                    .then_some(idx + 1)
                })
                .min_by_key(|&line| line.abs_diff(current_line))
        };
        if let Some(line) = nearest_marker {
            self.editor
                .update(cx, |editor, cx| editor.reveal_line_range(line, line, cx));
        }
        cx.notify();
    }

    pub(super) fn jump_hunk(&mut self, delta: isize, total: usize, cx: &mut Context<Self>) {
        if total == 0 {
            return;
        }
        let current = self.reveal_hunk.get().min(total - 1) as isize;
        let next = (current + delta).rem_euclid(total as isize) as usize;
        self.reveal_hunk.set(next);
        if self.standalone {
            self.reveal_pending.set(false);
            self.reveal_editor_conflict(false, cx);
        } else {
            self.reveal_pending.set(true);
            self.reveal_editor_conflict(false, cx);
        }
    }

    pub(super) fn resolve_all_hunks(&mut self, side: usize, cx: &mut Context<Self>) {
        let next_text = {
            let text = self.editor.read(cx).content();
            let Ok(hunks) = crate::merge_conflicts::hunks(text) else {
                return;
            };
            if hunks.is_empty() {
                return;
            }
            let mut out = String::with_capacity(text.len());
            let mut cursor = 0usize;
            for hunk in &hunks {
                if hunk.range.start >= cursor && hunk.range.end <= text.len() {
                    out.push_str(&text[cursor..hunk.range.start]);
                    match side {
                        0 => out.push_str(&hunk.ours),
                        1 => out.push_str(&hunk.theirs),
                        _ => {
                            out.push_str(&hunk.ours);
                            out.push_str(&hunk.theirs);
                        }
                    }
                    cursor = hunk.range.end;
                }
            }
            out.push_str(&text[cursor..]);
            out
        };
        self.editor
            .update(cx, |editor, cx| editor.set_content(next_text, cx));
        self.refresh_conflict_cache(cx);
        self.notice = None;
        cx.notify();
    }

    fn schedule_auto_resolve(&mut self, cx: &mut Context<Self>) {
        self.auto_resolve_task = None;
        if self.file.limitation.is_some() || self.conflict_cache.has_markers {
            return;
        }
        let timer = cx
            .background_executor()
            .timer(std::time::Duration::from_millis(600));
        self.auto_resolve_task = Some(cx.spawn(async move |weak, cx| {
            timer.await;
            let _ = weak.update(cx, |this, cx| {
                if !this.conflict_cache.has_markers {
                    this.save(cx);
                }
            });
        }));
    }

    pub(super) fn choose(&mut self, index: usize, choice: usize, cx: &mut Context<Self>) {
        if self.task.is_some() {
            return;
        }
        let updated = {
            let text = self.editor.read(cx).content();
            let Ok(hunks) = crate::merge_conflicts::hunks(text) else {
                return;
            };
            let Some(hunk) = hunks.get(index) else {
                return;
            };
            let mut result = String::with_capacity(text.len());
            result.push_str(&text[..hunk.range.start]);
            match choice {
                0 => result.push_str(&hunk.ours),
                1 => result.push_str(&hunk.theirs),
                _ => {
                    result.push_str(&hunk.ours);
                    result.push_str(&hunk.theirs);
                }
            }
            result.push_str(&text[hunk.range.end..]);
            result
        };
        self.editor
            .update(cx, |editor, cx| editor.set_content(updated, cx));
        self.refresh_conflict_cache(cx);
        self.notice = None;
        cx.notify();
    }

    pub(super) fn save(&mut self, cx: &mut Context<Self>) {
        if self.task.is_some() {
            return;
        }
        self.auto_resolve_task = None;
        if !self.conflict_cache.dirty && !self.conflict_cache.has_markers {
            self.notice = None;
            cx.notify();
            return;
        }
        let result = self.editor.read(cx).content().to_owned();
        let file = self.file.clone();
        let saved = result.clone();
        let work = cx
            .background_executor()
            .spawn(async move { crate::merge_conflicts::save(&file, &result) });
        self.task = Some(cx.spawn(async move |weak, cx| {
            let result = work.await;
            let _ = weak.update(cx, |this, cx| {
                if let Some(task) = this.task.take() {
                    task.detach();
                }
                match result {
                    Ok(()) => {
                        this.file.original = saved;
                        this.refresh_conflict_cache(cx);
                        this.notice = None;
                        cx.emit(ConflictResolved);
                        if let Some(bridge) = &this.bridge {
                            bridge.on_conflict_resolved(&this.project, weak.entity_id(), cx);
                        }
                    }
                    Err(error) => this.notice = Some(error),
                }
                cx.notify();
            });
        }));
        cx.notify();
    }
}
