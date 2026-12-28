use std::collections::HashMap;
use std::path::Path;

use gpui::{
    App, Context, EventEmitter, IntoElement, ParentElement, Render, SharedString, Styled, Window,
    div, prelude::*, px, rgb,
};

use crate::theme::ThemePreset;

use super::file_preview::{
    BreadcrumbSegment, ELLIPSIS_BREADCRUMB_INDEX, FilePreviewEntry,
    calculate_visible_breadcrumb_start, split_breadcrumbs,
};
use super::{Icon, Popover};

#[derive(Clone, Debug)]
pub enum PathBreadcrumbEvent {
    OpenPath(String),
    DirectoryRequested(String),
}

#[derive(Default, Clone)]
struct FolderState {
    expanded: bool,
    loading: bool,
    entries: Option<Vec<FilePreviewEntry>>,
    error: Option<String>,
}

/// Interactive file/directory breadcrumb bar with sibling switcher dropdowns.
///
/// Shared between `FilePreview`'s header (downward popover) and bottom
/// `WorkspaceStatusBar` footers (upward popover via `.above(true)`).
pub struct PathBreadcrumb {
    path: String,
    is_leaf_file: bool,
    root_prefix: Option<String>,
    theme: Option<ThemePreset>,
    above: bool,
    leading_chevron: bool,
    compact: bool,
    default_width: f32,
    open_breadcrumb: Option<usize>,
    breadcrumb_scroll: gpui::ScrollHandle,
    breadcrumb_width: Option<f32>,
    folders: HashMap<String, FolderState>,
    external_entries: HashMap<String, Vec<FilePreviewEntry>>,
}

impl EventEmitter<PathBreadcrumbEvent> for PathBreadcrumb {}

impl PathBreadcrumb {
    pub fn new(path: impl Into<String>) -> Self {
        let path = path.into();
        let is_leaf_file = !path.is_empty() && !Path::new(&path).is_dir();
        Self {
            path,
            is_leaf_file,
            root_prefix: None,
            theme: None,
            above: false,
            leading_chevron: false,
            compact: false,
            default_width: 420.0,
            open_breadcrumb: None,
            breadcrumb_scroll: gpui::ScrollHandle::new(),
            breadcrumb_width: None,
            folders: HashMap::new(),
            external_entries: HashMap::new(),
        }
    }

    pub fn theme(mut self, theme: ThemePreset) -> Self {
        self.theme = Some(theme);
        self
    }

    pub fn above(mut self, above: bool) -> Self {
        self.above = above;
        self
    }

    pub fn leading_chevron(mut self, leading: bool) -> Self {
        self.leading_chevron = leading;
        self
    }

    pub fn compact(mut self, compact: bool) -> Self {
        self.compact = compact;
        self
    }

    pub fn default_width(mut self, width: f32) -> Self {
        self.default_width = width;
        self
    }

    pub fn root_prefix(mut self, root: Option<String>) -> Self {
        self.root_prefix = root;
        self
    }

    pub fn path(&self) -> &str {
        &self.path
    }

    pub fn set_path(&mut self, path: impl Into<String>, is_leaf_file: bool, cx: &mut Context<Self>) {
        let next = path.into();
        if self.path != next || self.is_leaf_file != is_leaf_file {
            self.path = next;
            self.is_leaf_file = is_leaf_file;
            self.open_breadcrumb = None;
            cx.notify();
        }
    }

    pub fn set_root_prefix(&mut self, root: Option<String>, cx: &mut Context<Self>) {
        if self.root_prefix != root {
            self.root_prefix = root;
            self.open_breadcrumb = None;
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

    pub fn set_default_width(&mut self, width: f32, cx: &mut Context<Self>) {
        if (self.default_width - width).abs() >= 1.0 {
            self.default_width = width;
            self.breadcrumb_width = None;
            cx.notify();
        }
    }

    pub fn set_breadcrumb_width_for_test(&mut self, width: Option<f32>, cx: &mut Context<Self>) {
        self.breadcrumb_width = width;
        cx.notify();
    }

    pub fn open_breadcrumb(&self) -> Option<usize> {
        self.open_breadcrumb
    }

    pub fn set_open_breadcrumb(&mut self, idx: Option<usize>, cx: &mut Context<Self>) {
        if self.open_breadcrumb != idx {
            self.open_breadcrumb = idx;
            if let Some(i) = idx
                && i != ELLIPSIS_BREADCRUMB_INDEX
            {
                let segments = self.visible_segments();
                if let Some(seg) = segments.get(i) {
                    let dir_path = seg.dir_path.clone();
                    self.request_directory_if_needed(&dir_path, cx);
                }
            }
            cx.notify();
        }
    }

    pub fn close_popover(&mut self, cx: &mut Context<Self>) {
        if self.open_breadcrumb.is_some() {
            self.open_breadcrumb = None;
            cx.notify();
        }
    }

    pub fn set_directory_entries(
        &mut self,
        dir_path: impl Into<String>,
        entries: Vec<FilePreviewEntry>,
        cx: &mut Context<Self>,
    ) {
        let dir_path = dir_path.into();
        self.external_entries.insert(dir_path.clone(), entries.clone());
        let node = self.folders.entry(dir_path).or_default();
        node.loading = false;
        node.error = None;
        node.entries = Some(entries);
        cx.notify();
    }

    pub fn set_directory_error(
        &mut self,
        dir_path: impl Into<String>,
        error: impl Into<String>,
        cx: &mut Context<Self>,
    ) {
        let node = self.folders.entry(dir_path.into()).or_default();
        node.loading = false;
        node.error = Some(error.into());
        cx.notify();
    }

    pub fn clear_directory_cache(&mut self) {
        self.folders.clear();
        self.external_entries.clear();
    }

    fn visible_segments(&self) -> Vec<BreadcrumbSegment> {
        let segments = split_breadcrumbs(&self.path, self.is_leaf_file);
        let Some(root) = &self.root_prefix else {
            return segments;
        };
        let norm_root = crate::paths::comparable_path_key(root);
        if norm_root.is_empty() {
            return segments;
        }
        if let Some(idx) = segments
            .iter()
            .position(|seg| crate::paths::comparable_path_key(&seg.path) == norm_root)
        {
            return segments[idx..].to_vec();
        }
        segments
    }

    fn read_local_directory_entries(dir_path: &str) -> Option<Vec<FilePreviewEntry>> {
        if dir_path.starts_with("ssh://") {
            return None;
        }
        let p = Path::new(dir_path);
        if !p.is_dir() {
            return None;
        }
        let read_dir = std::fs::read_dir(p).ok()?;
        let mut entries = Vec::new();
        for item in read_dir.flatten() {
            let name = item.file_name().to_string_lossy().into_owned();
            if name == ".DS_Store" || name == ".git" {
                continue;
            }
            let item_path = item.path();
            let is_dir = item_path.is_dir();
            entries.push(FilePreviewEntry {
                name,
                path: item_path.to_string_lossy().into_owned(),
                directory: is_dir,
                previewable: true,
            });
        }
        entries.sort_by(|a, b| match (a.directory, b.directory) {
            (true, false) => std::cmp::Ordering::Less,
            (false, true) => std::cmp::Ordering::Greater,
            _ => a.name.to_lowercase().cmp(&b.name.to_lowercase()),
        });
        Some(entries)
    }

    fn request_directory_if_needed(&mut self, dir_path: &str, cx: &mut Context<Self>) {
        if self.external_entries.contains_key(dir_path) {
            return;
        }
        if let Some(node) = self.folders.get(dir_path)
            && (node.entries.is_some() || node.loading)
        {
            return;
        }
        if let Some(local) = Self::read_local_directory_entries(dir_path) {
            let node = self.folders.entry(dir_path.to_owned()).or_default();
            node.entries = Some(local);
            node.loading = false;
            node.error = None;
            return;
        }
        let node = self.folders.entry(dir_path.to_owned()).or_default();
        node.loading = true;
        node.error = None;
        cx.emit(PathBreadcrumbEvent::DirectoryRequested(dir_path.to_owned()));
    }

    fn toggle_folder(&mut self, dir_path: String, cx: &mut Context<Self>) {
        let expanded = {
            let node = self.folders.entry(dir_path.clone()).or_default();
            node.expanded = !node.expanded;
            node.expanded
        };
        if expanded {
            self.request_directory_if_needed(&dir_path, cx);
        }
        cx.notify();
    }

    fn tree_rows(
        &self,
        entries: &[FilePreviewEntry],
        depth: usize,
        rows: &mut Vec<(FilePreviewEntry, usize)>,
    ) {
        for entry in entries {
            rows.push((entry.clone(), depth));
            if entry.directory
                && let Some(folder) = self.folders.get(&entry.path)
                && folder.expanded
            {
                if let Some(children) = &folder.entries {
                    if children.is_empty() {
                        rows.push((
                            FilePreviewEntry {
                                name: "空目录".into(),
                                path: String::new(),
                                directory: false,
                                previewable: false,
                            },
                            depth + 1,
                        ));
                    } else {
                        self.tree_rows(children, depth + 1, rows);
                    }
                } else if folder.loading {
                    rows.push((
                        FilePreviewEntry {
                            name: "正在加载…".into(),
                            path: String::new(),
                            directory: false,
                            previewable: false,
                        },
                        depth + 1,
                    ));
                }
            }
        }
    }

    fn dropdown(&self, idx: usize, seg: &BreadcrumbSegment, cx: &mut Context<Self>) -> gpui::Div {
        let theme = crate::theme::resolve_theme(self.theme, cx);
        let p = theme.palette();
        let folder_name = Path::new(&seg.dir_path)
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| {
                if seg.dir_path.is_empty() || seg.dir_path == "/" {
                    "根目录".to_owned()
                } else {
                    seg.name.clone()
                }
            });

        let dir_path_clone = seg.dir_path.clone();
        let header = div()
            .id("breadcrumb-dropdown-header")
            .debug_selector(|| "breadcrumb-dropdown-header".into())
            .flex()
            .items_center()
            .gap_2()
            .px(px(8.))
            .py(px(4.))
            .rounded(px(6.))
            .bg(rgb(p.surface_subtle))
            .cursor_pointer()
            .hover(|el| el.bg(rgb(p.workspace)))
            .child(Icon::Folder.render(13.).text_color(rgb(p.text_muted)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_ellipsis()
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_size(px(12.))
                    .text_color(rgb(p.text))
                    .child(folder_name),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.open_breadcrumb = None;
                cx.emit(PathBreadcrumbEvent::OpenPath(dir_path_clone.clone()));
                cx.notify();
            }));

        let node = self.folders.get(&seg.dir_path);
        let entries = self
            .external_entries
            .get(&seg.dir_path)
            .cloned()
            .or_else(|| node.and_then(|n| n.entries.clone()))
            .or_else(|| Self::read_local_directory_entries(&seg.dir_path));

        let is_loading = node.is_some_and(|n| n.loading) && entries.is_none();
        let error_msg = node.and_then(|n| n.error.clone());

        let body: gpui::AnyElement = if is_loading {
            div()
                .flex()
                .items_center()
                .gap_2()
                .px(px(8.))
                .py(px(6.))
                .text_size(px(12.))
                .text_color(rgb(p.text_muted))
                .child(Icon::Spinner.render(12.).text_color(rgb(p.text_muted)))
                .child("正在加载…")
                .into_any_element()
        } else if let Some(err) = error_msg {
            div()
                .px(px(8.))
                .py(px(6.))
                .text_size(px(12.))
                .text_color(rgb(0xef4444))
                .child(err)
                .into_any_element()
        } else if let Some(entries) = entries {
            if entries.is_empty() {
                div()
                    .px(px(8.))
                    .py(px(6.))
                    .text_size(px(12.))
                    .text_color(rgb(p.text_muted))
                    .child("空目录")
                    .into_any_element()
            } else {
                let mut rows = Vec::new();
                self.tree_rows(&entries, 0, &mut rows);

                let current_norm = crate::paths::comparable_path_key(&self.path);
                let mut list = div()
                    .id(SharedString::from(format!("breadcrumb-entries-list-{idx}")))
                    .flex()
                    .flex_col()
                    .gap(px(1.))
                    .max_h(px(260.))
                    .overflow_y_scroll();

                for (entry, depth) in rows {
                    let entry_path = entry.path.clone();
                    let is_active = !entry.path.is_empty()
                        && crate::paths::comparable_path_key(&entry.path) == current_norm;
                    let is_placeholder = entry.path.is_empty();

                    let is_folder_expanded = if entry.directory {
                        self.folders.get(&entry.path).is_some_and(|n| n.expanded)
                    } else {
                        false
                    };

                    let icon = if entry.directory {
                        if is_folder_expanded {
                            Icon::FolderOpen
                                .render(13.)
                                .text_color(rgb(p.text_muted))
                                .into_any_element()
                        } else {
                            Icon::Folder
                                .render(13.)
                                .text_color(rgb(p.text_muted))
                                .into_any_element()
                        }
                    } else if is_placeholder {
                        div().w(px(13.)).into_any_element()
                    } else {
                        let file_icon = Icon::for_file_name(&entry.name);
                        let icon_color = Icon::color_for_file_name(&entry.name);
                        let svg = file_icon.render(13.);
                        if let Some(c) = icon_color {
                            svg.text_color(rgb(c))
                        } else {
                            svg.text_color(rgb(p.text))
                        }
                        .into_any_element()
                    };

                    let entry_click_path = entry.path.clone();
                    let is_dir = entry.directory;

                    let mut entry_row = div()
                        .id(SharedString::from(format!(
                            "breadcrumb-entry-{}-{}",
                            depth,
                            if entry.path.is_empty() {
                                &entry.name
                            } else {
                                &entry.path
                            }
                        )))
                        .debug_selector(move || format!("breadcrumb-entry:{}", entry_path))
                        .relative()
                        .flex()
                        .items_center()
                        .gap_2()
                        .pl(px(8. + depth as f32 * 16.))
                        .pr(px(8.))
                        .py(px(4.))
                        .rounded(px(4.))
                        .when(
                            is_active || (is_dir && is_folder_expanded && depth == 0),
                            |el| el.bg(rgb(p.surface_subtle)),
                        )
                        .hover(|el| el.bg(rgb(p.surface_subtle)))
                        .when(!is_placeholder, |el| el.cursor_pointer());

                    for d in 1..=depth {
                        entry_row = entry_row.child(
                            div()
                                .absolute()
                                .left(px(8. + (d - 1) as f32 * 16. + 6.))
                                .top_0()
                                .bottom_0()
                                .w(px(1.))
                                .bg(rgb(p.border)),
                        );
                    }

                    entry_row = entry_row.child(icon).child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_ellipsis()
                            .text_size(px(12.))
                            .text_color(if is_active {
                                rgb(p.accent)
                            } else if is_placeholder {
                                rgb(p.text_muted)
                            } else {
                                rgb(p.text)
                            })
                            .child(entry.name),
                    );

                    if is_dir {
                        entry_row = entry_row.on_click(cx.listener(move |this, _, _, cx| {
                            this.toggle_folder(entry_click_path.clone(), cx);
                        }));
                    } else if !is_placeholder {
                        entry_row = entry_row.on_click(cx.listener(move |this, _, _, cx| {
                            this.open_breadcrumb = None;
                            cx.emit(PathBreadcrumbEvent::OpenPath(entry_click_path.clone()));
                            cx.notify();
                        }));
                    }

                    list = list.child(entry_row);
                }
                list.into_any_element()
            }
        } else {
            div()
                .flex()
                .items_center()
                .gap_2()
                .px(px(8.))
                .py(px(6.))
                .text_size(px(12.))
                .text_color(rgb(p.text_muted))
                .child(Icon::Spinner.render(12.).text_color(rgb(p.text_muted)))
                .child("正在加载…")
                .into_any_element()
        };

        div()
            .flex()
            .flex_col()
            .gap_1()
            .w_full()
            .child(header)
            .child(div().h(px(1.)).bg(rgb(p.border)).my(px(2.)))
            .child(body)
    }

    fn ellipsis_dropdown(
        &self,
        hidden_segments: &[BreadcrumbSegment],
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let theme = crate::theme::resolve_theme(self.theme, cx);
        let p = theme.palette();
        let weak = cx.entity().downgrade();

        let mut list = div()
            .id("breadcrumb-ellipsis-list")
            .flex()
            .flex_col()
            .gap(px(1.))
            .max_h(px(240.))
            .overflow_y_scroll();

        for (i, seg) in hidden_segments.iter().enumerate() {
            let seg_clone = seg.clone();
            let target_path = seg.path.clone();
            let weak_item = weak.clone();
            let icon = if seg.is_file {
                let file_icon = Icon::for_file_name(&seg.name);
                let icon_color = Icon::color_for_file_name(&seg.name);
                let svg = file_icon.render(13.);
                if let Some(color) = icon_color {
                    svg.text_color(rgb(color))
                } else {
                    svg.text_color(rgb(p.text))
                }
            } else {
                Icon::Folder.render(13.).text_color(rgb(p.text_muted))
            };

            list = list.child(
                div()
                    .id(SharedString::from(format!(
                        "breadcrumb-ellipsis-item-{}-{}",
                        i, seg.name
                    )))
                    .debug_selector(move || format!("breadcrumb-ellipsis-item:{}", seg_clone.name))
                    .flex()
                    .items_center()
                    .gap_2()
                    .px(px(8.))
                    .py(px(4.))
                    .rounded(px(4.))
                    .cursor_pointer()
                    .hover(|el| el.bg(rgb(p.surface_subtle)))
                    .child(icon)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_ellipsis()
                            .text_size(px(12.))
                            .text_color(rgb(p.text))
                            .child(seg.name.clone()),
                    )
                    .on_click(move |_, _, cx: &mut App| {
                        let target_path = target_path.clone();
                        let _ = weak_item.update(cx, |this, cx| {
                            this.open_breadcrumb = None;
                            cx.emit(PathBreadcrumbEvent::OpenPath(target_path));
                            cx.notify();
                        });
                    }),
            );
        }

        list.into_any_element()
    }
}

impl Render for PathBreadcrumb {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let segments = self.visible_segments();
        let theme = crate::theme::resolve_theme(self.theme, cx);
        let p = theme.palette();
        let font_size = if self.compact { 11. } else { 12. };
        let trigger_h = if self.compact { 20. } else { 24. };

        let available_width = self.breadcrumb_width.unwrap_or(self.default_width);
        let start_idx = calculate_visible_breadcrumb_start(&segments, available_width);

        let weak = cx.entity().downgrade();
        let scroll_handle = self.breadcrumb_scroll.clone();

        let mut row = div()
            .on_children_prepainted(move |_, _, cx| {
                let width = f32::from(scroll_handle.bounds().size.width);
                if width > 0.0 {
                    let _ = weak.update(cx, |this, cx| {
                        if this
                            .breadcrumb_width
                            .map_or(true, |w| (w - width).abs() >= 8.0)
                        {
                            this.breadcrumb_width = Some(width);
                            let id = cx.entity_id();
                            cx.defer(move |cx| cx.notify(id));
                        }
                    });
                }
            })
            .id("breadcrumb-segments-bar")
            .track_scroll(&self.breadcrumb_scroll)
            .flex_1()
            .min_w_0()
            .flex()
            .items_center()
            .gap(px(2.))
            .overflow_x_hidden();

        let mut need_sep = self.leading_chevron;

        if start_idx > 0 {
            if need_sep {
                row = row.child(
                    div()
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .text_color(rgb(p.text_muted))
                        .child(Icon::ChevronRight.render(10.)),
                );
            }
            need_sep = true;

            let is_ellipsis_open = self.open_breadcrumb == Some(ELLIPSIS_BREADCRUMB_INDEX);
            let ellipsis_trigger = div()
                .id("breadcrumb-seg-ellipsis")
                .debug_selector(|| "breadcrumb-seg:ellipsis".into())
                .cursor_pointer()
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_center()
                .px(px(5.))
                .py(px(if self.compact { 1. } else { 2. }))
                .rounded(px(4.))
                .text_size(px(font_size))
                .text_color(if is_ellipsis_open {
                    rgb(p.accent)
                } else {
                    rgb(p.text_muted)
                })
                .hover(|el| el.bg(rgb(p.surface_subtle)).text_color(rgb(p.text)))
                .child("…");

            let weak_ell = cx.entity().downgrade();
            let ellipsis_content = if is_ellipsis_open {
                let hidden_segments = segments[0..start_idx].to_vec();
                self.ellipsis_dropdown(&hidden_segments, cx)
            } else {
                div().into_any_element()
            };
            let mut ellipsis_popover = Popover::new(
                "breadcrumb-popover-ellipsis",
                ellipsis_trigger,
                ellipsis_content,
            )
            .open(is_ellipsis_open)
            .align_left()
            .width(220.)
            .trigger_height(trigger_h)
            .gap(4.)
            .padding(6.)
            .theme(crate::theme::resolve_theme(self.theme, cx))
            .on_open_change(move |open, _window, cx| {
                let _ = weak_ell.update(cx, |this, cx| {
                    if open {
                        this.open_breadcrumb = Some(ELLIPSIS_BREADCRUMB_INDEX);
                    } else if this.open_breadcrumb == Some(ELLIPSIS_BREADCRUMB_INDEX) {
                        this.open_breadcrumb = None;
                    }
                    cx.notify();
                });
            });
            if self.above {
                ellipsis_popover = ellipsis_popover.above_trigger();
            }

            row = row.child(ellipsis_popover);
        }

        for idx in start_idx..segments.len() {
            let seg = &segments[idx];
            let is_last = idx == segments.len() - 1;
            if need_sep {
                row = row.child(
                    div()
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .text_color(rgb(p.text_muted))
                        .child(Icon::ChevronRight.render(10.)),
                );
            }
            need_sep = true;

            let is_open = self.open_breadcrumb == Some(idx);
            let seg_clone = seg.clone();
            let seg_dir_path = seg.dir_path.clone();

            let trigger_btn = div()
                .id(SharedString::from(format!("breadcrumb-seg-{idx}")))
                .debug_selector(move || format!("breadcrumb-seg:{}", seg_clone.name))
                .cursor_pointer()
                .when(!is_last, |el| el.flex_shrink_0())
                .when(is_last, |el| el.flex_shrink_1().min_w_0())
                .flex()
                .items_center()
                .gap(px(4.))
                .px(px(4.))
                .py(px(if self.compact { 1. } else { 2. }))
                .rounded(px(4.))
                .text_size(px(font_size))
                .when(is_open, |el| el.bg(rgb(p.surface_subtle)))
                .text_color(if is_open {
                    rgb(p.accent)
                } else if is_last || !self.compact {
                    rgb(p.text)
                } else {
                    rgb(p.text_muted)
                })
                .hover(|el| el.bg(rgb(p.surface_subtle)).text_color(rgb(p.text)))
                .when(seg.is_file, |el| {
                    let file_icon = Icon::for_file_name(&seg.name);
                    let icon_color = Icon::color_for_file_name(&seg.name);
                    let svg = file_icon.render(if self.compact { 12. } else { 13. });
                    let svg = if let Some(color) = icon_color {
                        svg.text_color(rgb(color))
                    } else {
                        svg.text_color(rgb(p.text))
                    };
                    el.child(svg)
                })
                .child(
                    div()
                        .when(!is_last, |el| el.whitespace_nowrap())
                        .when(is_last, |el| el.min_w_0().truncate())
                        .child(seg.name.clone()),
                );

            let weak = cx.entity().downgrade();
            let dropdown_content = if is_open {
                self.dropdown(idx, seg, cx).into_any_element()
            } else {
                div().into_any_element()
            };
            let mut popover = Popover::new(
                SharedString::from(format!("breadcrumb-popover-{idx}")),
                trigger_btn,
                dropdown_content,
            )
            .open(is_open)
            .align_left()
            .width(240.)
            .trigger_height(trigger_h)
            .gap(4.)
            .padding(6.)
            .theme(crate::theme::resolve_theme(self.theme, cx))
            .on_open_change(move |open, _window, cx| {
                let _ = weak.update(cx, |this, cx| {
                    if open {
                        this.open_breadcrumb = Some(idx);
                        this.request_directory_if_needed(&seg_dir_path, cx);
                    } else if this.open_breadcrumb == Some(idx) {
                        this.open_breadcrumb = None;
                    }
                    cx.notify();
                });
            });
            if self.above {
                popover = popover.above_trigger();
            }

            row = row.child(popover);
        }

        row
    }
}
