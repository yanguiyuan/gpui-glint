use gpui::{
    AppContext as _, Context, Entity, FontWeight, InteractiveElement, IntoElement, ParentElement,
    Render, SharedString, StatefulInteractiveElement, Styled, Task, Window, div, point,
    prelude::*, px, rgb,
};
use gpui_glint::components::{
    Button, ButtonKind, ButtonSize, ChainScroll, CodeCard, CodeCardEvent, DiffColors, Icon,
    IconButton,
};
use gpui_glint::theme::ThemePreset;
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    path::PathBuf,
    rc::Rc,
};

pub type ListLink = Rc<RefCell<Option<(gpui::ListState, usize)>>>;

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

const CONFLICT_CONTEXT_VISIBLE: usize = 3;
const CONFLICT_CONTEXT_STEP: usize = 10;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct ConflictContextExpansion {
    top: usize,
    bottom: usize,
    all: bool,
}

impl ConflictContextExpansion {
    const ALL: Self = Self {
        top: 0,
        bottom: 0,
        all: true,
    };
}

/// Drafts save and stage automatically once all conflict markers are removed.
pub struct ConflictView {
    pub tree_depth: Option<usize>,
    pub list_link: ListLink,
    pub file: crate::merge_conflicts::Conflict,
    pub project: PathBuf,
    bridge: Option<crate::bridge::AgentBridgeHandle>,
    pub theme: ThemePreset,
    language: &'static str,
    pub expanded: bool,
    expand_generation: u64,
    standalone: bool,
    /// Conflict hunks in the pristine file, shown in the collapsed badge.
    pub count: usize,
    /// Editable merged result with line numbers and syntax highlighting.
    pub editor: Entity<CodeCard>,
    /// Scroll chain for the capped merge-result viewport inside the list.
    result_scroll: gpui::ScrollHandle,
    detail_scroll: Option<gpui::ScrollHandle>,
    reveal_revision: Option<u64>,
    reveal_hunk: Rc<Cell<usize>>,
    reveal_pending: Rc<Cell<bool>>,
    auto_resolve_task: Option<Task<()>>,
    /// Read-only highlighted previews keyed by (hunk index, side).
    pub sides: RefCell<HashMap<(usize, usize), Entity<CodeCard>>>,
    /// Expansion state for collapsed unchanged context blocks around conflicts.
    context_expansions: HashMap<usize, ConflictContextExpansion>,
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
    pub fn file_header(&self) -> gpui::Div {
        let p = self.theme.palette();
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
        if self.editor.read(cx).content() != self.file.original {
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
        theme: ThemePreset,
        cx: &mut Context<Self>,
    ) -> Self {
        let count = crate::merge_conflicts::hunks(&file.original)
            .map(|hunks| hunks.len())
            .unwrap_or(0);
        let language = crate::change::language(&file.path);
        let editor = cx.new(|cx| {
            CodeCard::new(cx, language, file.original.clone())
                .theme(theme)
                .show_header(false)
        });
        cx.subscribe(&editor, |this, _, event: &CodeCardEvent, cx| {
            if matches!(event, CodeCardEvent::Changed(_)) {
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
            theme,
            language,
            expanded: false,
            expand_generation: 0,
            standalone: false,
            count,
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

    pub fn standalone(mut self, value: bool) -> Self {
        self.standalone = value;
        self
    }

    pub fn set_theme(&mut self, theme: ThemePreset, cx: &mut Context<Self>) {
        if self.theme != theme {
            self.theme = theme;
            self.editor
                .update(cx, |editor, cx| editor.set_theme(theme, cx));
            cx.notify();
        }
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
        let (text, current_line) = {
            let editor = self.editor.read(cx);
            (editor.content().to_owned(), editor.navigation_position().0)
        };
        if let Ok(hunks) = crate::merge_conflicts::hunks(&text)
            && !hunks.is_empty()
        {
            let line_of = |offset: usize| {
                text[..offset.min(text.len())]
                    .bytes()
                    .filter(|b| *b == b'\n')
                    .count()
                    + 1
            };
            let target_index = if nearest {
                hunks
                    .iter()
                    .enumerate()
                    .min_by_key(|(_, hunk)| line_of(hunk.range.start).abs_diff(current_line))
                    .map(|(index, _)| index)
                    .unwrap_or(0)
            } else {
                self.reveal_hunk.get().min(hunks.len() - 1)
            };
            self.reveal_hunk.set(target_index);
            let line = line_of(hunks[target_index].range.start);
            self.editor
                .update(cx, |editor, cx| editor.reveal_line_range(line, line, cx));
            cx.notify();
            return;
        }
        // Fallback when conflict markers are malformed/unmatched: jump to the nearest marker line.
        let marker_lines: Vec<usize> = text
            .lines()
            .enumerate()
            .filter_map(|(idx, line)| {
                (line.starts_with("<<<<<<<")
                    || line.starts_with("=======")
                    || line.starts_with("|||||||")
                    || line.starts_with(">>>>>>>"))
                .then_some(idx + 1)
            })
            .collect();
        if let Some(&line) = marker_lines
            .iter()
            .min_by_key(|&&line| line.abs_diff(current_line))
        {
            self.editor
                .update(cx, |editor, cx| editor.reveal_line_range(line, line, cx));
        }
        cx.notify();
    }

    fn jump_hunk(&mut self, delta: isize, total: usize, cx: &mut Context<Self>) {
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

    fn resolve_all_hunks(&mut self, side: usize, cx: &mut Context<Self>) {
        let mut text = self.editor.read(cx).content().to_owned();
        while let Ok(hunks) = crate::merge_conflicts::hunks(&text) {
            let Some(hunk) = hunks.first() else {
                break;
            };
            let replacement = match side {
                0 => hunk.ours.clone(),
                1 => hunk.theirs.clone(),
                _ => format!("{}{}", hunk.ours, hunk.theirs),
            };
            text.replace_range(hunk.range.clone(), &replacement);
        }
        self.editor
            .update(cx, |editor, cx| editor.set_content(text, cx));
        self.notice = None;
        cx.notify();
    }

    fn schedule_auto_resolve(&mut self, cx: &mut Context<Self>) {
        self.auto_resolve_task = None;
        if self.file.limitation.is_some()
            || crate::merge_conflicts::has_markers(self.editor.read(cx).content())
        {
            return;
        }
        let timer = cx
            .background_executor()
            .timer(std::time::Duration::from_millis(600));
        self.auto_resolve_task = Some(cx.spawn(async move |weak, cx| {
            timer.await;
            let _ = weak.update(cx, |this, cx| {
                if !crate::merge_conflicts::has_markers(this.editor.read(cx).content()) {
                    this.save(cx);
                }
            });
        }));
    }

    fn choose(&mut self, index: usize, choice: usize, cx: &mut Context<Self>) {
        if self.task.is_some() {
            return;
        }
        let text = self.editor.read(cx).content().to_owned();
        if let Ok(hunks) = crate::merge_conflicts::hunks(&text) {
            if let Some(hunk) = hunks.get(index) {
                let replacement = match choice {
                    0 => hunk.ours.clone(),
                    1 => hunk.theirs.clone(),
                    _ => format!("{}{}", hunk.ours, hunk.theirs),
                };
                let mut result = text;
                result.replace_range(hunk.range.clone(), &replacement);
                self.editor
                    .update(cx, |editor, cx| editor.set_content(result, cx));
                self.notice = None;
                cx.notify();
            }
        }
    }

    fn save(&mut self, cx: &mut Context<Self>) {
        if self.task.is_some() {
            return;
        }
        self.auto_resolve_task = None;
        let result = self.editor.read(cx).content().to_owned();
        if result == self.file.original && !crate::merge_conflicts::has_markers(&result) {
            self.notice = None;
            cx.notify();
            return;
        }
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

    /// Actions and both colored sides live in the same source stream.
    fn hunk_card(
        &self,
        index: usize,
        hunk: &crate::merge_conflicts::Hunk,
        text: &str,
        first: usize,
        busy: bool,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let raw = &text[hunk.range.clone()];
        let split = raw
            .split_inclusive('\n')
            .scan(0, |offset, line| {
                let start = *offset;
                *offset += line.len();
                Some((start, line))
            })
            .find(|(_, line)| line.starts_with("======="))
            .map_or(raw.len(), |(offset, _)| offset);
        let p = self.theme.palette();
        let mut actions = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_1()
            .px_3()
            .py_2()
            .bg(rgb(p.surface_subtle))
            .border_b_1()
            .border_color(rgb(p.border))
            .child(
                div()
                    .text_size(px(11.))
                    .text_color(rgb(p.text_muted))
                    .mr_2()
                    .child(format!("冲突 {} · L{first}", index + 1)),
            );
        for (choice, label) in ["采用当前侧", "采用传入侧", "保留双方"]
            .into_iter()
            .enumerate()
        {
            actions = actions.child(
                Button::new(label)
                    .size(ButtonSize::Small)
                    .kind(ButtonKind::Tinted)
                    .theme(self.theme)
                    .when(busy, |button| button.disabled())
                    .render()
                    .debug_selector(move || format!("merge-choice:{index}:{choice}"))
                    .on_click(cx.listener(move |this, _, _, cx| this.choose(index, choice, cx))),
            );
        }
        actions = actions.child(
            div().ml_2().child(
                Button::new("Agent 解决")
                    .icon(Icon::Sparkles)
                    .size(ButtonSize::Small)
                    .kind(ButtonKind::Plain)
                    .theme(self.theme)
                    .when(busy, |button| button.disabled())
                    .render()
                    .on_click(cx.listener(|this, _, _, cx| this.ask_agent(cx))),
            ),
        );
        let ours = self.side_preview(index, 0, Self::preview_text(&raw[..split]), cx);
        let theirs = self.side_preview(index, 1, Self::preview_text(&raw[split..]), cx);
        ours.update(cx, |card, cx| {
            card.set_inline_preview(
                first,
                Some(if self.theme.is_dark() {
                    0x193d32
                } else {
                    0xd9efe3
                }),
                cx,
            )
        });
        theirs.update(cx, |card, cx| {
            card.set_inline_preview(
                first + raw[..split].lines().count(),
                Some(if self.theme.is_dark() {
                    0x20384f
                } else {
                    0xdcedfc
                }),
                cx,
            )
        });
        let scroll = self.detail_scroll.clone();
        let pending = self.reveal_pending.clone();
        let target_hunk = self.reveal_hunk.clone();
        let id = cx.entity_id();
        div()
            .on_children_prepainted(move |bounds, _, cx| {
                if index == target_hunk.get() && pending.get() {
                    if let (Some(scroll), Some(target)) = (&scroll, bounds.first()) {
                        if scroll.bounds().size.height > px(0.) {
                            pending.set(false);
                            let offset = scroll.offset();
                            scroll.set_offset(point(
                                offset.x,
                                (offset.y + scroll.bounds().origin.y - target.origin.y + px(8.))
                                    .min(px(0.)),
                            ));
                        }
                        cx.defer(move |cx| cx.notify(id));
                    }
                }
            })
            .debug_selector(move || format!("merge-hunk:{index}"))
            .my_2()
            .rounded(px(8.))
            .border_1()
            .border_color(rgb(p.border))
            .overflow_hidden()
            .flex()
            .flex_col()
            .child(actions)
            .child(
                div()
                    .debug_selector(move || format!("merge-side:{index}:0"))
                    .child(ours),
            )
            .child(
                div()
                    .debug_selector(move || format!("merge-side:{index}:1"))
                    .child(theirs),
            )
    }

    fn preview_text(text: &str) -> &str {
        text.strip_suffix("\r\n")
            .or_else(|| text.strip_suffix('\n'))
            .unwrap_or(text)
    }

    fn context_preview(
        &self,
        index: usize,
        text: &str,
        first: usize,
        has_before: bool,
        has_after: bool,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let trimmed = Self::preview_text(text);
        let lines: Vec<&str> = trimmed.split('\n').collect();
        let top_keep = if has_before {
            CONFLICT_CONTEXT_VISIBLE
        } else {
            0
        };
        let bottom_keep = if has_after {
            CONFLICT_CONTEXT_VISIBLE
        } else {
            0
        };
        let min_fold_len = top_keep + bottom_keep + 2;
        let expansion = self
            .context_expansions
            .get(&index)
            .copied()
            .unwrap_or_default();
        if lines.len() <= min_fold_len || expansion.all {
            let card = self.side_preview(usize::MAX, index, trimmed, cx);
            card.update(cx, |card, cx| card.set_inline_preview(first, None, cx));
            return card.into_any_element();
        }
        let total_hidden = lines.len() - top_keep - bottom_keep;
        if expansion.top.saturating_add(expansion.bottom) >= total_hidden {
            let card = self.side_preview(usize::MAX, index, trimmed, cx);
            card.update(cx, |card, cx| card.set_inline_preview(first, None, cx));
            return card.into_any_element();
        }
        let start = top_keep + expansion.top;
        let end = lines.len() - bottom_keep - expansion.bottom;
        let hidden = end - start;
        let p = self.theme.palette();
        let diff_colors = DiffColors::for_theme(self.theme);
        let mut container = div().flex().flex_col();
        if start > 0 {
            let top_text = lines[..start].join("\n");
            let card = self.side_preview(usize::MAX, index, &top_text, cx);
            card.update(cx, |card, cx| card.set_inline_preview(first, None, cx));
            container = container.child(card);
        }
        let pill = div()
            .id(SharedString::from(format!("conflict-context-fold-{index}")))
            .debug_selector(move || format!("conflict-context-fold-{index}"))
            .h(px(22.))
            .px(px(9.))
            .flex()
            .items_center()
            .rounded(px(6.))
            .border_1()
            .border_color(rgb(diff_colors.expander_border))
            .bg(rgb(p.surface))
            .text_size(px(11.))
            .text_color(rgb(p.text_muted))
            .hover(|s| s.bg(rgb(p.surface_subtle)).text_color(rgb(p.text)))
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, _, cx| {
                this.context_expansions
                    .insert(index, ConflictContextExpansion::ALL);
                cx.notify();
            }))
            .child(format!("+{hidden} 行未冲突"));
        let mut bar = div()
            .my(px(2.))
            .h(if has_before && has_after && hidden > CONFLICT_CONTEXT_STEP {
                px(42.)
            } else {
                px(30.)
            })
            .px(px(12.))
            .flex()
            .items_center()
            .justify_center()
            .gap(px(8.))
            .border_t_1()
            .border_b_1()
            .border_color(rgb(diff_colors.expander_border))
            .bg(rgb(diff_colors.expander_bg))
            .child(pill);
        if hidden > CONFLICT_CONTEXT_STEP {
            let step = CONFLICT_CONTEXT_STEP;
            let step_btn = |kind: &'static str, down: bool| {
                div()
                    .id(SharedString::from(format!(
                        "conflict-context-fold-{index}-{kind}"
                    )))
                    .debug_selector(move || format!("conflict-context-fold-{index}-{kind}"))
                    .h(px(18.))
                    .px(px(7.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(5.))
                    .border_1()
                    .border_color(rgb(diff_colors.expander_border))
                    .bg(rgb(p.surface))
                    .text_size(px(10.))
                    .text_color(rgb(p.text_muted))
                    .hover(|s| s.bg(rgb(p.surface_subtle)).text_color(rgb(p.text)))
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let entry = this.context_expansions.entry(index).or_default();
                        if down {
                            entry.top = entry.top.saturating_add(step);
                        } else {
                            entry.bottom = entry.bottom.saturating_add(step);
                        }
                        cx.notify();
                    }))
                    .child(format!("+{step}"))
            };
            if has_before && has_after {
                bar = bar.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .child(step_btn("top", true))
                        .child(step_btn("bottom", false)),
                );
            } else if has_before {
                bar = bar.child(step_btn("top", true));
            } else if has_after {
                bar = bar.child(step_btn("bottom", false));
            }
        }
        container = container.child(bar);
        if end < lines.len() {
            let bottom_text = lines[end..].join("\n");
            let card = self.side_preview(usize::MAX - 1, index, &bottom_text, cx);
            card.update(cx, |card, cx| {
                card.set_inline_preview(first + end, None, cx);
            });
            container = container.child(card);
        }
        container.into_any_element()
    }

    /// Cached read-only highlighted preview for one hunk side.
    fn side_preview(
        &self,
        index: usize,
        side: usize,
        text: &str,
        cx: &mut Context<Self>,
    ) -> Entity<CodeCard> {
        let cached = self.sides.borrow_mut().get(&(index, side)).cloned();
        if let Some(card) = cached {
            card.update(cx, |card, cx| card.set_theme(self.theme, cx));
            if card.read(cx).content() != text {
                card.update(cx, |card, cx| card.sync_content(text, cx));
            }
            return card;
        }
        let card = cx.new(|cx| {
            CodeCard::new(cx, self.language, text)
                .theme(self.theme)
                .show_header(false)
                .read_only(true)
        });
        self.sides.borrow_mut().insert((index, side), card.clone());
        card
    }

    /// Styled single-line status message.
    fn notice_banner(&self, notice: String) -> gpui::AnyElement {
        let p = self.theme.palette();
        div()
            .px_2()
            .py_1()
            .rounded(px(6.))
            .bg(rgb(p.surface_subtle))
            .text_size(px(12.))
            .child(notice)
            .into_any_element()
    }
}

impl Render for ConflictView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.theme.palette();
        let colors = DiffColors::for_theme(self.theme);
        let (status_label, status_color) = conflict_status_style(self.file.kind(), self.theme);
        let busy = self.task.is_some();
        let text = self.editor.read(cx).content().to_owned();
        let parsed_hunks = crate::merge_conflicts::hunks(&text);
        let has_markers = crate::merge_conflicts::has_markers(&text);
        let remaining = parsed_hunks
            .as_ref()
            .map(|hunks| hunks.len())
            .unwrap_or(self.count);
        let badge = if remaining > 0 {
            format!("{status_label} · {remaining} 处待解决")
        } else if has_markers {
            "冲突标记待检查".to_owned()
        } else {
            "无冲突标记".to_owned()
        };
        let mut row = div()
            .w_full()
            .flex_shrink_0()
            .border_b_1()
            .border_color(rgb(p.border))
            .flex()
            .flex_col()
            .child(
                div()
                    .id("conflict-disclosure")
                    .w_full()
                    .debug_selector(|| "merge-conflict-disclosure".into())
                    .px_3()
                    .pl(px(12. + self.tree_depth.unwrap_or(0) as f32 * 16.))
                    .py_3()
                    .flex()
                    .items_center()
                    .gap_2()
                    .cursor_pointer()
                    .child(Icon::disclosure(13., self.expanded))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(px(12.))
                            .text_color(rgb(status_color))
                            .child(if self.tree_depth.is_some() {
                                self.file
                                    .label
                                    .rsplit('/')
                                    .next()
                                    .unwrap_or(&self.file.label)
                                    .to_owned()
                            } else {
                                self.file.label.clone()
                            }),
                    )
                    .child(
                        div()
                            .px(px(6.))
                            .py(px(2.))
                            .rounded(px(5.))
                            .bg(rgb(p.surface_subtle))
                            .text_size(px(11.))
                            .text_color(rgb(status_color))
                            .flex()
                            .items_center()
                            .gap(px(4.))
                            .child(Icon::GitConflict.render(11.))
                            .child(badge),
                    )
                    .when(self.bridge.is_some(), |row| {
                        row.child(
                            IconButton::new(Icon::Sparkles, "让 Agent 解决此文件冲突")
                                .plain()
                                .theme(self.theme)
                                .render()
                                .debug_selector(|| "agent-resolve-conflict".into())
                                .on_click(cx.listener(|this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.ask_agent(cx);
                                })),
                        )
                    })
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.expanded = !this.expanded;
                        if this.expanded {
                            this.expand_generation = this.expand_generation.wrapping_add(1);
                        }
                        cx.notify();
                    })),
            );
        if self.expanded {
            if let Some(reason) = &self.file.limitation {
                let notice = self.notice.clone();
                return row.child(
                    div()
                        .px_3()
                        .pb_3()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .text_size(px(12.))
                        .text_color(rgb(p.text_muted))
                        .child(reason.clone())
                        .child(div().child("可点击星芒图标让 Agent 按需读取并解决冲突。"))
                        .when_some(notice, |content, notice| {
                            content.child(self.notice_banner(notice))
                        }),
                );
            }
            let mut content = div().px_3().pb_3().flex().flex_col().gap_2();
            match parsed_hunks {
                Ok(ref hunks) => {
                    self.sides.borrow_mut().retain(|(hunk, context), _| {
                        !hunks.is_empty()
                            && (((*hunk == usize::MAX || *hunk == usize::MAX - 1)
                                && *context <= hunks.len())
                                || *hunk < hunks.len())
                    });
                    if hunks.is_empty() && has_markers {
                        content = content
                            .child(self.notice_banner("冲突标记不完整，请手动编辑结果".into()));
                    } else if hunks.is_empty() {
                        content = content.child(
                            div()
                                .debug_selector(|| "merge-resolved".into())
                                .flex()
                                .items_center()
                                .gap_2()
                                .px_2()
                                .py_1()
                                .rounded(px(8.))
                                .bg(rgb(colors.added_row))
                                .text_size(px(12.))
                                .text_color(rgb(colors.added_marker))
                                .child(Icon::CheckCircle.render(13.))
                                .child("已无冲突标记，可保存后手动勾选暂存。"),
                        );
                    } else {
                        let mut offset = 0;
                        let mut first = 1;
                        for (index, hunk) in hunks.iter().enumerate() {
                            if hunk.range.start > offset {
                                let context = &text[offset..hunk.range.start];
                                content = content.child(self.context_preview(
                                    index,
                                    context,
                                    first,
                                    index > 0,
                                    true,
                                    cx,
                                ));
                                first += context.bytes().filter(|b| *b == b'\n').count();
                            }
                            content =
                                content.child(self.hunk_card(index, hunk, &text, first, busy, cx));
                            first += text[hunk.range.clone()]
                                .bytes()
                                .filter(|b| *b == b'\n')
                                .count();
                            offset = hunk.range.end;
                        }
                        if offset < text.len() {
                            content = content.child(self.context_preview(
                                hunks.len(),
                                &text[offset..],
                                first,
                                true,
                                false,
                                cx,
                            ));
                        }
                    }
                }
                Err(ref error) => {
                    content = content.child(self.notice_banner(error.clone()));
                }
            }
            let dirty = !busy && text != self.file.original;
            if !self.standalone {
                let mut result_header = div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .text_size(px(12.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("合并结果"),
                    )
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(rgb(p.text_muted))
                            .child("可选择冲突块或直接编辑合并结果"),
                    );
                if dirty {
                    result_header = result_header.child(div().flex_1()).child(
                        Button::new("重置草稿")
                            .kind(ButtonKind::Plain)
                            .theme(self.theme)
                            .render()
                            .debug_selector(|| "reset-merge-draft".into())
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.editor.update(cx, |editor, cx| {
                                    editor.set_content(this.file.original.clone(), cx)
                                });
                                this.notice = None;
                                cx.notify();
                            })),
                    );
                }
                content = content
                    .child(result_header)
                    .when(!busy, |content| {
                        content.child(
                            div()
                                .debug_selector(|| "merge-result-editor".into())
                                .max_h(px(360.))
                                .rounded(px(8.))
                                .border_1()
                                .border_color(rgb(p.border))
                                .id("merge-result-scroll")
                                .overflow_y_scroll()
                                .track_scroll(&self.result_scroll)
                                .chain_scroll_y(&self.result_scroll)
                                .child(self.editor.clone()),
                        )
                    })
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_end()
                            .gap_2()
                            .child(
                                div()
                                    .flex_1()
                                    .text_size(px(11.))
                                    .text_color(rgb(p.text_muted))
                                    .child(
                                        "当前侧 = ours · 传入侧 = theirs（rebase 时当前侧为变基目标）",
                                    ),
                            )
                            .child(
                                Button::new(if busy {
                                    "正在保存…"
                                } else {
                                    "保存"
                                })
                                .size(ButtonSize::Small)
                                .theme(self.theme)
                                .when(
                                    busy || has_markers,
                                    |button| button.disabled(),
                                )
                                .render()
                                .debug_selector(|| "save-merge-conflict".into())
                                .on_click(cx.listener(|this, _, _, cx| this.save(cx))),
                            ),
                    );
            } else if !busy {
                let mut result_header = div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .text_size(px(12.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("合并结果"),
                    )
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(rgb(p.text_muted))
                            .child(
                                "可选择冲突块或直接编辑下方完整合并结果，保存后请手动勾选暂存。",
                            ),
                    );
                if dirty {
                    result_header = result_header.child(div().flex_1()).child(
                        Button::new("重置草稿")
                            .kind(ButtonKind::Plain)
                            .theme(self.theme)
                            .render()
                            .debug_selector(|| "reset-merge-draft".into())
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.editor.update(cx, |editor, cx| {
                                    editor.set_content(this.file.original.clone(), cx)
                                });
                                this.notice = None;
                                cx.notify();
                            })),
                    );
                }
                content = content.child(result_header).child(
                    div()
                        .debug_selector(|| "merge-result-editor".into())
                        .rounded(px(8.))
                        .border_1()
                        .border_color(rgb(p.border))
                        .child(self.editor.clone()),
                );
            }
            if let Some(notice) = self.notice.clone() {
                content = content.child(self.notice_banner(notice));
            }
            if self.standalone {
                self.editor.update(cx, |editor, cx| {
                    editor.set_conflict_editor(true, cx);
                });
                let hunk_total = parsed_hunks.as_ref().map(|h| h.len()).unwrap_or(0);
                let busy = self.task.is_some();
                let current_hunk = self.reveal_hunk.get().min(hunk_total.saturating_sub(1));
                let pill_bg = if self.theme.is_dark() {
                    gpui::rgba(0x26282deb)
                } else {
                    gpui::rgba(0xf8f9fbeb)
                };
                let pill_border = if self.theme.is_dark() {
                    gpui::rgba(0xffffff1c)
                } else {
                    gpui::rgba(0x00000018)
                };
                let floating_bar = div()
                    .debug_selector(|| "project-conflict-sticky-toolbar".into())
                    .absolute()
                    .top(px(10.))
                    .right(px(16.))
                    .max_w(gpui::relative(0.92))
                    .px(px(10.))
                    .py(px(5.))
                    .rounded(px(10.))
                    .border_1()
                    .border_color(pill_border)
                    .bg(pill_bg)
                    .shadow_lg()
                    .occlude()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_1()
                    .child(
                        div()
                            .text_size(px(12.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(status_color))
                            .flex()
                            .items_center()
                            .gap_1()
                            .child(Icon::GitConflict.render(12.))
                            .child(if hunk_total > 0 {
                                format!("{} / {} 处冲突", current_hunk + 1, hunk_total)
                            } else if has_markers {
                                "存在未匹配冲突标记".into()
                            } else {
                                "冲突已消除".into()
                            }),
                    )
                    .when(hunk_total > 1, |bar| {
                        bar.child(
                            IconButton::new(Icon::ChevronUp, "上一处冲突")
                                .plain()
                                .theme(self.theme)
                                .render()
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.jump_hunk(-1, hunk_total, cx);
                                })),
                        )
                        .child(
                            IconButton::new(Icon::ChevronDown, "下一处冲突")
                                .plain()
                                .theme(self.theme)
                                .render()
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.jump_hunk(1, hunk_total, cx);
                                })),
                        )
                    })
                    .when(hunk_total > 0 && !busy, |bar| {
                        bar.child(
                            Button::new("全部采用当前")
                                .size(ButtonSize::Small)
                                .kind(ButtonKind::Plain)
                                .theme(self.theme)
                                .render()
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.resolve_all_hunks(0, cx);
                                })),
                        )
                        .child(
                            Button::new("全部采用传入")
                                .size(ButtonSize::Small)
                                .kind(ButtonKind::Plain)
                                .theme(self.theme)
                                .render()
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.resolve_all_hunks(1, cx);
                                })),
                        )
                    })
                    .when(self.bridge.is_some(), |bar| {
                        bar.child(
                            Button::new("Agent 解决")
                                .icon(Icon::Sparkles)
                                .size(ButtonSize::Small)
                                .kind(ButtonKind::Plain)
                                .theme(self.theme)
                                .when(busy, |button| button.disabled())
                                .render()
                                .debug_selector(|| "agent-resolve-conflict".into())
                                .on_click(cx.listener(|this, _, _, cx| this.ask_agent(cx))),
                        )
                    })
                    .when(dirty, |bar| {
                        bar.child(
                            Button::new("重置草稿")
                                .size(ButtonSize::Small)
                                .kind(ButtonKind::Plain)
                                .theme(self.theme)
                                .render()
                                .debug_selector(|| "reset-merge-draft".into())
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.editor.update(cx, |editor, cx| {
                                        editor.set_content(this.file.original.clone(), cx)
                                    });
                                    this.notice = None;
                                    cx.notify();
                                })),
                        )
                    })
                    .child(
                        Button::new("保存")
                            .size(ButtonSize::Small)
                            .kind(ButtonKind::Tinted)
                            .theme(self.theme)
                            .when(busy || has_markers, |button| button.disabled())
                            .render()
                            .debug_selector(|| "save-merge-conflict".into())
                            .on_click(cx.listener(|this, _, _, cx| this.save(cx))),
                    );
                return div()
                    .relative()
                    .size_full()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .when_some(self.notice.clone(), |col, notice| {
                        col.child(div().px_3().pt_2().child(self.notice_banner(notice)))
                    })
                    .child(
                        div()
                            .debug_selector(|| "merge-result-editor".into())
                            .flex_1()
                            .min_h_0()
                            .size_full()
                            .child(self.editor.clone()),
                    )
                    .child(floating_bar);
            }
            use gpui::AnimationExt as _;
            let anim_id = SharedString::from(format!(
                "conflict-diff-expand-{}-{}",
                self.file.label, self.expand_generation
            ));
            row = row.child(
                div()
                    .w_full()
                    .overflow_hidden()
                    .child(content)
                    .with_animation(
                        anim_id,
                        gpui::Animation::new(std::time::Duration::from_millis(160))
                            .with_easing(gpui::ease_out_quint()),
                        |el, t| el.opacity(t).mt(px(-6. * (1. - t))),
                    ),
            );
        }
        row
    }
}

