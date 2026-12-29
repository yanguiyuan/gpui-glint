//! Grouped change rows shared by the project explorer and the diff sidebar.
//! The host owns all Git I/O, tree building and staging; this only renders rows
//! and reports what the user did with them.
use super::{Checkbox, Icon, Scrollbar, ScrollbarState, Skeleton};
use crate::theme::ThemePreset;
use gpui::{
    App, Context, EventEmitter, FocusHandle, Focusable, ListAlignment, ListOffset, ListState,
    MouseButton, Render, SharedString, Window, div, prelude::*, px, rgb,
};
use std::collections::{HashMap, HashSet};

const ROW_HEIGHT: f32 = 34.;

mod render;
#[cfg(test)]
mod tests;

use render::row_key;

const SKELETON_ROWS: usize = 5;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChangeStatus {
    Added,
    Modified,
    Deleted,
    Renamed,
    Untracked,
    Conflict,
}

impl ChangeStatus {
    pub fn short_label(self) -> &'static str {
        match self {
            Self::Added => "A",
            Self::Modified => "M",
            Self::Deleted => "D",
            Self::Renamed => "R",
            Self::Untracked => "U",
            Self::Conflict => "!",
        }
    }

    pub fn color(self, theme: ThemePreset) -> u32 {
        match self {
            Self::Added => theme.tokens().success,
            Self::Deleted | Self::Conflict => theme.tokens().danger,
            Self::Renamed => theme.tokens().accent,
            Self::Modified => theme.tokens().warning,
            Self::Untracked => theme.palette().text_muted,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ChangeRow {
    /// Group header, e.g. `已暂存 · 3`. `staged` drives the batch checkbox.
    Group {
        title: String,
        count: usize,
        staged: Option<bool>,
    },
    Directory {
        path: String,
        label: String,
        depth: usize,
        count: usize,
        collapsed: bool,
        /// Staging layer, if this directory belongs to a staging group.
        staged: Option<bool>,
    },
    File {
        path: String,
        label: String,
        depth: usize,
        status: Option<ChangeStatus>,
        /// Layer the row belongs to; it also drives the staging checkbox.
        staged: bool,
        /// Counts from `git diff --numstat`. `None` only means this layer has no
        /// numstat row, which is also how unknown-but-not-yet-loaded stats look,
        /// so it must never be rendered as if the file were binary.
        additions: Option<usize>,
        deletions: Option<usize>,
        /// The host loaded stats and still found no numstat row, i.e. Git inline
        /// data reported the file as binary. Only then is `二进制` shown.
        binary: bool,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ChangeNavigationEvent {
    Select {
        path: String,
        staged: bool,
    },
    /// Double-click on a file row: open the file itself (preview page).
    Open {
        path: String,
    },
    ToggleDirectory {
        path: String,
        staged: Option<bool>,
    },
    /// Stage or unstage these files; the host resolves them against its own sources.
    Stage {
        paths: Vec<String>,
        staged: bool,
    },
    StageGroup {
        layer: bool,
        staged: bool,
    },
    StageDirectory {
        path: String,
        layer: bool,
        staged: bool,
    },
    Menu {
        path: String,
        position: gpui::Point<gpui::Pixels>,
    },
    DirectoryMenu {
        path: String,
        staged: Option<bool>,
        position: gpui::Point<gpui::Pixels>,
    },
}

pub struct ChangeNavigation {
    rows: Vec<ChangeRow>,
    theme: Option<ThemePreset>,
    selected: Option<(String, bool)>,
    /// Staging is only offered where the host can actually move files between layers.
    stage_controls: bool,
    blocked_files: HashSet<String>,
    stage_intents: HashMap<String, bool>,
    available_groups: [bool; 2],
    available_directories: [HashSet<String>; 2],
    background_visible: bool,
    empty_label: &'static str,
    error: Option<String>,
    loading: bool,
    focus: FocusHandle,
    state: ListState,
    bar: ScrollbarState,
}

impl EventEmitter<ChangeNavigationEvent> for ChangeNavigation {}

impl ChangeNavigation {
    pub fn new(cx: &mut Context<Self>) -> Self {
        Self {
            rows: Vec::new(),
            theme: None,
            selected: None,
            stage_controls: false,
            blocked_files: HashSet::new(),
            stage_intents: HashMap::new(),
            available_groups: [true; 2],
            available_directories: Default::default(),
            background_visible: true,
            empty_label: "工作区没有未提交的变更",
            error: None,
            loading: false,
            focus: cx.focus_handle(),
            state: ListState::new(0, ListAlignment::Top, px(ROW_HEIGHT)),
            bar: ScrollbarState::default(),
        }
    }

    /// Files currently in the index, so a host footer can offer a commit.
    pub fn staged_count(&self) -> usize {
        self.rows
            .iter()
            .filter(|row| matches!(row, ChangeRow::File { staged: true, .. }))
            .count()
    }

    pub fn stage_controls(mut self, enabled: bool) -> Self {
        self.stage_controls = enabled;
        self
    }

    pub fn background_visible(mut self, visible: bool) -> Self {
        self.background_visible = visible;
        self
    }

    pub fn empty_label(mut self, label: &'static str) -> Self {
        self.empty_label = label;
        self
    }

    pub fn has_conflicts(&self) -> bool {
        self.rows.iter().any(|row| {
            matches!(
                row,
                ChangeRow::File {
                    status: Some(ChangeStatus::Conflict),
                    ..
                }
            )
        })
    }

    pub fn conflict_label(&self, path: &str) -> Option<&str> {
        self.rows.iter().find_map(|row| match row {
            ChangeRow::File {
                path: row_path,
                label,
                status: Some(ChangeStatus::Conflict),
                ..
            } if row_path == path => Some(label.as_str()),
            _ => None,
        })
    }

    /// Group availability also accounts for files in collapsed directories.
    pub fn set_stage_availability(
        &mut self,
        blocked_files: HashSet<String>,
        available_groups: [bool; 2],
        cx: &mut Context<Self>,
    ) {
        if self.blocked_files != blocked_files || self.available_groups != available_groups {
            self.blocked_files = blocked_files;
            self.available_groups = available_groups;
            cx.notify();
        }
    }

    pub fn set_stage_intents(&mut self, intents: HashMap<String, bool>, cx: &mut Context<Self>) {
        if self.stage_intents != intents {
            self.stage_intents = intents;
            cx.notify();
        }
    }

    pub fn set_stage_directory_availability(
        &mut self,
        available: [HashSet<String>; 2],
        cx: &mut Context<Self>,
    ) {
        if self.available_directories != available {
            self.available_directories = available;
            cx.notify();
        }
    }

    pub fn set_theme(&mut self, theme: ThemePreset, cx: &mut Context<Self>) {
        if self.theme != Some(theme) {
            self.theme = Some(theme);
            cx.notify();
        }
    }

    pub fn clear_theme(&mut self, cx: &mut Context<Self>) {
        if self.theme.take().is_some() {
            cx.notify();
        }
    }

    /// Replace the rows. Common prefixes and suffixes reuse their list items so
    /// a background refresh does not jump the viewport.
    pub fn set_rows(&mut self, rows: Vec<ChangeRow>, cx: &mut Context<Self>) {
        if self.rows == rows && !self.loading && self.error.is_none() {
            return;
        }
        let old_count = self.rows.len();
        let new_count = rows.len();
        if old_count != new_count {
            let common = self
                .rows
                .iter()
                .zip(rows.iter())
                .take_while(|(old, new)| old == new)
                .count();
            let suffix = self
                .rows
                .iter()
                .rev()
                .zip(rows.iter().rev())
                .take_while(|(old, new)| old == new)
                .count()
                .min(old_count.min(new_count).saturating_sub(common));
            let top = self.state.logical_scroll_top();
            let anchor = top
                .item_ix
                .checked_sub(common)
                .and_then(|index| self.rows.get(index))
                .and_then(|key| rows.iter().position(|candidate| candidate == key));
            if old_count == 0 {
                self.state.reset(new_count);
            } else {
                self.state.splice(
                    common..old_count.saturating_sub(suffix),
                    new_count.saturating_sub(common + suffix),
                );
            }
            self.state.clone().with_uniform_item_height(px(ROW_HEIGHT));
            if let Some(index) = anchor {
                self.state.scroll_to(ListOffset {
                    item_ix: index,
                    offset_in_item: top.offset_in_item,
                });
            }
        }
        if self
            .selected
            .as_ref()
            .is_some_and(|key| !rows.iter().any(|row| row_key(row).as_ref() == Some(key)))
        {
            self.selected = None;
        }
        self.rows = rows;
        self.error = None;
        self.loading = false;
        cx.notify();
    }

    pub fn set_selected(&mut self, selected: Option<(String, bool)>, cx: &mut Context<Self>) {
        if self.selected != selected {
            self.selected = selected;
            cx.notify();
        }
    }

    pub fn set_loading(&mut self, cx: &mut Context<Self>) {
        self.loading = true;
        self.error = None;
        cx.notify();
    }

    pub fn set_error(&mut self, error: String, cx: &mut Context<Self>) {
        self.error = Some(error);
        self.loading = false;
        cx.notify();
    }

    pub fn reset(&mut self, cx: &mut Context<Self>) {
        self.rows.clear();
        self.stage_intents.clear();
        self.selected = None;
        self.error = None;
        self.loading = true;
        self.state = ListState::new(0, ListAlignment::Top, px(ROW_HEIGHT));
        cx.notify();
    }

    pub fn scroll_to_row(&self, index: usize, cx: &mut Context<Self>) {
        self.state.scroll_to(ListOffset {
            item_ix: index,
            offset_in_item: px(0.),
        });
        cx.notify();
    }

    fn file_rows(&self) -> Vec<(usize, &ChangeRow)> {
        self.rows
            .iter()
            .enumerate()
            .filter(|(_, row)| matches!(row, ChangeRow::File { .. }))
            .collect()
    }

    fn step(&mut self, forward: bool, cx: &mut Context<Self>) {
        let files = self.file_rows();
        if files.is_empty() {
            return;
        }
        let current = self.selected.as_ref().and_then(|key| {
            files
                .iter()
                .position(|(_, row)| row_key(row).as_ref() == Some(key))
        });
        let next = match (current, forward) {
            (Some(current), true) => (current + 1).min(files.len() - 1),
            (Some(current), false) => current.saturating_sub(1),
            (None, _) => 0,
        };
        let (index, row) = files[next];
        if let Some((path, staged)) = row_key(row) {
            self.selected = Some((path.clone(), staged));
            self.state.scroll_to_reveal_item(index);
            cx.emit(ChangeNavigationEvent::Select { path, staged });
            cx.notify();
        }
    }

}

impl Focusable for ChangeNavigation {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for ChangeNavigation {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = crate::theme::resolve_theme(self.theme, cx);
        let p = theme.palette();
        let count = self.rows.len();
        let state = self.state.clone();
        let list = gpui::list(
            state.clone(),
            cx.processor(|this: &mut Self, index: usize, _, cx| this.row(index, cx)),
        )
        .flex_1()
        .min_h_0()
        .w_full();
        div()
            .id("change-navigation-panel")
            .debug_selector(|| "change-navigation".into())
            .size_full()
            .min_w_0()
            .flex()
            .flex_col()
            .text_size(px(12.))
            .text_color(rgb(p.text))
            .when(self.background_visible, |panel| panel.bg(rgb(p.surface)))
            .track_focus(&self.focus)
            .tab_index(0)
            .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, _, cx| {
                match event.keystroke.key.as_str() {
                    "up" => {
                        this.step(false, cx);
                        cx.stop_propagation();
                    }
                    "down" => {
                        this.step(true, cx);
                        cx.stop_propagation();
                    }
                    _ => {}
                }
            }))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .relative()
                    .flex()
                    .flex_col()
                    .children(self.error.as_ref().map(|error| {
                        div()
                            .debug_selector(|| "change-navigation-error".into())
                            .m_2()
                            .p_2()
                            .rounded(px(8.))
                            .border_1()
                            .border_color(rgb(theme.tokens().danger_tint_hover))
                            .bg(rgb(theme.tokens().danger_tint))
                            .text_size(px(11.5))
                            .text_color(rgb(theme.tokens().danger))
                            .child(error.clone())
                    }))
                    .when(self.loading && count == 0, |body| {
                        body.child(div().p_2().flex().flex_col().gap_3().children(
                            (0..SKELETON_ROWS).map(|index| {
                                Skeleton::new(("change-navigation-loading", index))
                                    .height(10.)
                                    .theme(theme)
                            }),
                        ))
                    })
                    .when(
                        count == 0 && !self.loading && self.error.is_none(),
                        |body| {
                            body.child(
                                div()
                                    .p_3()
                                    .text_size(px(11.5))
                                    .text_color(rgb(p.text_muted))
                                    .child(self.empty_label),
                            )
                        },
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_h_0()
                            .w_full()
                            .px(px(6.))
                            .py_1()
                            .flex()
                            .flex_col()
                            .child(list),
                    )
                    .child(
                        Scrollbar::vertical_list(&state, &self.bar)
                            .theme(theme)
                            .render()
                            .absolute()
                            .right_0()
                            .top_0(),
                    ),
            )
    }
}
