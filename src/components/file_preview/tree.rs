use super::*;

impl FilePreview {
    pub(super) fn entry_git_visual(
        &self,
        entry: &FilePreviewEntry,
        sticky: bool,
        theme: ThemePreset,
    ) -> (bool, u32, Option<gpui::AnyElement>) {
        let p = theme.palette();
        let git_status = self.git_statuses.get(&entry.path).copied();
        let is_ignored = git_status == Some(TreeGitStatus::Ignored) || entry.name == ".git";
        let dimmed = if self.git_statuses.is_empty() {
            entry.name.starts_with('.') && entry.path != self.path
        } else {
            is_ignored && entry.path != self.path
        };
        let status_color = git_status.and_then(|status| status.color(theme));
        let text_color = status_color.unwrap_or_else(|| {
            if is_ignored || (!entry.directory && !entry.previewable) {
                p.text_muted
            } else {
                p.text
            }
        });
        let trailing = status_color.and_then(|color| {
            let path = entry.path.clone();
            if entry.directory {
                let mut dot = div()
                    .size(px(6.))
                    .rounded_full()
                    .flex_shrink_0()
                    .mr_1()
                    .bg(rgb(color));
                if !sticky && !path.is_empty() {
                    dot = dot.debug_selector(move || format!("preview-git-status:{path}"));
                }
                Some(dot.into_any_element())
            } else {
                let badge = git_status?.badge()?;
                let mut label = div()
                    .flex_shrink_0()
                    .pr_1()
                    .text_size(px(11.))
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(rgb(color))
                    .child(badge);
                if !sticky && !path.is_empty() {
                    label = label.debug_selector(move || format!("preview-git-status:{path}"));
                }
                Some(label.into_any_element())
            }
        });
        (dimmed, text_color, trailing)
    }

    pub(super) fn directory_list(
        &self,
        entries: &[FilePreviewEntry],
        scroll: &gpui::ScrollHandle,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let theme = crate::theme::resolve_theme(self.theme, cx);
        let p = theme.palette();
        let mut list = div()
            .id("file-preview-directory")
            .h_full()
            .px(px(6.))
            .py_1()
            .overflow_y_scroll()
            .track_scroll(scroll);
        if entries.is_empty() {
            list = list.child(div().p_4().text_color(rgb(p.text_muted)).child("空目录"));
        }
        for entry in entries {
            let path = entry.path.clone();
            let (dimmed, text_color, trailing) = self.entry_git_visual(entry, false, theme);
            list = list.child(
                div()
                    .id(SharedString::from(format!("preview-entry:{path}")))
                    .debug_selector(move || format!("preview-entry:{path}"))
                    .h(px(26.))
                    .flex()
                    .items_center()
                    .gap_2()
                    .rounded(px(6.))
                    .when(entry.path == self.path, |row| row.bg(rgb(p.accent_tint)))
                    .px_3()
                    .when(dimmed, |row| row.opacity(0.55))
                    .text_color(rgb(text_color))
                    .child(file_or_folder_icon(entry.directory, &entry.name))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_ellipsis()
                            .child(entry.name.clone()),
                    )
                    .children(trailing)
                    .when(entry.directory || entry.previewable, |row| {
                        let path = entry.path.clone();
                        row.cursor_pointer()
                            .hover(|s| s.bg(rgb(p.surface_subtle)))
                            .on_click(cx.listener(move |_, _, _, cx| {
                                cx.emit(FilePreviewEvent::OpenRequested(path.clone()))
                            }))
                    }),
            );
        }
        list
    }

    pub fn navigation_path(&self) -> Option<&str> {
        let parent = std::path::Path::new(&self.path).parent()?.to_str()?;
        self.has_navigation_for(parent).then_some(parent)
    }

    pub fn has_navigation_for(&self, directory: &str) -> bool {
        self.navigation
            .as_ref()
            .is_some_and(|(root, _)| root == directory)
            || self
                .folders
                .get(directory)
                .is_some_and(|node| node.entries.is_some())
    }

    pub(super) fn start_folder_animation(&mut self, path: String, opening: bool, cx: &mut Context<Self>) {
        const DURATION: std::time::Duration = std::time::Duration::from_millis(160);
        let generation = self
            .folder_animations
            .get(&path)
            .map_or(0, |(anim, _)| anim.generation)
            .wrapping_add(1);
        let key = path.clone();
        let task = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(DURATION).await;
            let _ = this.update(cx, |this, cx| {
                if this
                    .folder_animations
                    .get(&key)
                    .is_some_and(|(anim, _)| anim.generation == generation)
                {
                    this.folder_animations.remove(&key);
                    cx.notify();
                }
            });
        });
        self.folder_animations.insert(
            path,
            (
                FolderFoldAnimation {
                    opening,
                    generation,
                },
                task,
            ),
        );
    }

    pub(super) fn toggle_folder(&mut self, path: String, cx: &mut Context<Self>) {
        let opening = {
            let node = self.folders.entry(path.clone()).or_default();
            node.expanded = !node.expanded;
            if node.expanded && node.entries.is_none() {
                if let Some(entries) = Self::read_local_directory_entries(&path) {
                    node.entries = Some(entries);
                } else if node.loading.is_none() {
                    self.next_request += 1;
                    node.loading = Some(self.next_request);
                    node.error = None;
                    cx.emit(FilePreviewEvent::DirectoryRequested {
                        path: path.clone(),
                        request: self.next_request,
                    });
                }
            }
            node.expanded
        };
        self.start_folder_animation(path, opening, cx);
        cx.notify();
    }

    pub fn cancel_directory_requests(&mut self, cx: &mut Context<Self>) {
        for node in self.folders.values_mut() {
            if node.loading.take().is_some() {
                node.expanded = false;
            }
        }
        cx.notify();
    }

    pub fn set_directory_children(
        &mut self,
        path: String,
        request: u64,
        result: Result<(Vec<FilePreviewEntry>, bool), String>,
        cx: &mut Context<Self>,
    ) {
        let Some(node) = self
            .folders
            .get_mut(&path)
            .filter(|node| node.loading == Some(request))
        else {
            return;
        };
        node.loading = None;
        match result {
            Ok((mut entries, truncated)) => {
                Self::append_truncation(&mut entries, truncated);
                node.entries = Some(entries.clone());
                node.error = None;
                self.breadcrumb
                    .update(cx, |b, cx| b.set_directory_entries(path.clone(), entries, cx));
            }
            Err(error) => {
                node.error = Some(error.clone());
                self.breadcrumb
                    .update(cx, |b, cx| b.set_directory_error(path.clone(), error, cx));
            }
        }
        cx.notify();
    }

    /// Returns currently expanded, non-loading subdirectories so background
    /// filesystem refreshes only re-read visible folders.
    pub fn expanded_directory_paths(&self) -> Vec<String> {
        self.folders
            .iter()
            .filter(|(_, node)| node.expanded && node.loading.is_none())
            .map(|(path, _)| path.clone())
            .collect()
    }

    /// Silently refreshes the root directory and any expanded subdirectories
    /// without resetting scroll position, showing a loading spinner, or
    /// collapsing open folders.
    pub fn apply_directory_refresh(
        &mut self,
        root_path: &str,
        mut root_entries: Vec<FilePreviewEntry>,
        root_truncated: bool,
        refreshed_folders: Vec<(String, Option<(Vec<FilePreviewEntry>, bool)>)>,
        cx: &mut Context<Self>,
    ) {
        let current_root = self
            .navigation
            .as_ref()
            .map(|(root, _)| root.as_str())
            .unwrap_or(self.path.as_str());
        if current_root != root_path
            && crate::paths::display_path(current_root) != crate::paths::display_path(root_path)
        {
            return;
        }
        Self::append_truncation(&mut root_entries, root_truncated);
        let stored_root = self
            .navigation
            .as_ref()
            .map(|(root, _)| root.clone())
            .unwrap_or_else(|| root_path.to_owned());
        self.navigation = Some((stored_root, root_entries.clone()));
        if matches!(self.page, Page::Directory(_)) {
            self.page = Page::Directory(root_entries);
        }
        for (dir_path, result) in refreshed_folders {
            match result {
                Some((mut entries, truncated)) => {
                    if let Some(node) = self.folders.get_mut(&dir_path)
                        && node.loading.is_none()
                    {
                        Self::append_truncation(&mut entries, truncated);
                        node.entries = Some(entries);
                        node.error = None;
                    }
                }
                None => {
                    self.folders.remove(&dir_path);
                }
            }
        }
        // Invalidate cached entries for collapsed folders so they reload fresh when next opened.
        for node in self.folders.values_mut() {
            if !node.expanded && node.loading.is_none() {
                node.entries = None;
            }
        }
        cx.notify();
    }

    pub(super) fn append_truncation(entries: &mut Vec<FilePreviewEntry>, truncated: bool) {
        if truncated {
            entries.push(FilePreviewEntry {
                name: "仅显示前 1000 项".into(),
                path: String::new(),
                directory: false,
                previewable: false,
            });
        }
    }

    pub(super) fn tree_rows(
        &self,
        entries: &[FilePreviewEntry],
        depth: usize,
        rows: &mut Vec<(FilePreviewEntry, usize)>,
    ) {
        let mut animated = Vec::new();
        self.tree_rows_animated(entries, depth, None, &mut animated);
        rows.extend(animated.into_iter().map(|(entry, depth, _)| (entry, depth)));
    }

    pub(super) fn tree_rows_animated(
        &self,
        entries: &[FilePreviewEntry],
        depth: usize,
        active_anim: Option<FolderFoldAnimation>,
        rows: &mut Vec<(FilePreviewEntry, usize, Option<FolderFoldAnimation>)>,
    ) {
        if depth >= 64 {
            return;
        }
        for entry in entries {
            rows.push((entry.clone(), depth, active_anim));
            let closing = self
                .folder_animations
                .get(&entry.path)
                .is_some_and(|(anim, _)| !anim.opening);
            if let Some(node) = self
                .folders
                .get(&entry.path)
                .filter(|node| entry.directory && (node.expanded || closing))
            {
                let child_anim = self
                    .folder_animations
                    .get(&entry.path)
                    .map(|(anim, _)| *anim)
                    .or(active_anim);
                if let Some(entries) = &node.entries {
                    if entries.is_empty() {
                        rows.push((
                            FilePreviewEntry {
                                name: "空目录".into(),
                                path: String::new(),
                                directory: false,
                                previewable: false,
                            },
                            depth + 1,
                            child_anim,
                        ));
                    } else {
                        self.tree_rows_animated(entries, depth + 1, child_anim, rows);
                    }
                } else {
                    rows.push((
                        FilePreviewEntry {
                            name: node
                                .error
                                .as_ref()
                                .map(|error| format!("读取失败：{error}（收起后展开重试）"))
                                .unwrap_or_else(|| "正在读取…".into()),
                            path: String::new(),
                            directory: false,
                            previewable: false,
                        },
                        depth + 1,
                        child_anim,
                    ));
                }
            }
        }
    }

    pub(super) fn sticky_tree_ancestors(
        rows: &[(FilePreviewEntry, usize)],
        scroll_top: f32,
    ) -> Vec<(FilePreviewEntry, usize)> {
        const ROW_HEIGHT: f32 = 26.;
        const MAX_STICKY_DEPTH: usize = 5;
        if scroll_top <= 0.5 || rows.is_empty() {
            return Vec::new();
        }
        let max_row = rows.len() - 1;
        let ancestors_at = |probe: usize| -> Vec<usize> {
            let mut chain = Vec::new();
            let mut needed_depth = rows[probe].1;
            for idx in (0..probe).rev() {
                if needed_depth == 0 {
                    break;
                }
                let (ref entry, depth) = rows[idx];
                if entry.directory && depth < needed_depth {
                    chain.push(idx);
                    needed_depth = depth;
                }
            }
            chain.reverse();
            if chain.len() > MAX_STICKY_DEPTH {
                chain.truncate(MAX_STICKY_DEPTH);
            }
            chain
        };
        let base_probe = ((scroll_top / ROW_HEIGHT).floor() as usize).min(max_row);
        let mut ancestors = ancestors_at(base_probe);
        while !ancestors.is_empty() {
            let probe = (((scroll_top + ancestors.len() as f32 * ROW_HEIGHT) / ROW_HEIGHT).floor()
                as usize)
                .min(max_row);
            let next = ancestors_at(probe);
            let prev_len = ancestors.len();
            ancestors.retain(|idx| next.contains(idx));
            if ancestors.len() == prev_len {
                break;
            }
        }
        ancestors
            .into_iter()
            .filter_map(|idx| rows.get(idx).cloned())
            .collect()
    }

    pub(super) fn render_tree_row(
        &self,
        entry: FilePreviewEntry,
        depth: usize,
        expanded: bool,
        sticky: bool,
        row_anim: Option<FolderFoldAnimation>,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let theme = crate::theme::resolve_theme(self.theme, cx);
        let p = theme.palette();
        let path = entry.path.clone();
        let id_prefix = if sticky { "tree-sticky" } else { "tree-entry" };
        let anim_key = if entry.path.is_empty() {
            format!("{id_prefix}:{depth}:{}", entry.name)
        } else {
            format!("{id_prefix}:{}", entry.path)
        };

        let (dimmed, text_color, trailing) = self.entry_git_visual(&entry, sticky, theme);
        let row = div()
            .id(SharedString::from(format!("{id_prefix}:{path}")))
            .debug_selector(move || {
                if sticky {
                    format!("preview-sticky-entry:{path}")
                } else {
                    format!("preview-entry:{path}")
                }
            })
            .h(px(26.))
            .w_full()
            .flex()
            .items_center()
            .gap_1()
            .pl(px(8. + depth as f32 * 16.))
            .pr_2()
            .py_1()
            .rounded(px(6.))
            .when(entry.path == self.path, |row| row.bg(rgb(p.accent_tint)))
            .when(dimmed, |row| row.opacity(0.55))
            .when(
                entry.path != self.path
                    && (self.hovered_nav.as_deref() == Some(entry.path.as_str())
                        || self
                            .tree_menu
                            .as_ref()
                            .is_some_and(|menu| menu.path == entry.path))
                    && (entry.directory || entry.previewable || !entry.path.is_empty()),
                |row| row.bg(rgb(p.surface_subtle)),
            )
            .text_color(rgb(text_color))
            .child(
                div()
                    .w(px(14.))
                    .flex_shrink_0()
                    .when(entry.directory, |row| {
                        row.child(Icon::disclosure(12., expanded))
                    }),
            )
            .child(file_or_folder_icon(entry.directory, &entry.name))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_ellipsis()
                    .child(entry.name.clone()),
            )
            .children(trailing)
            .when(entry.directory || entry.previewable, |row| {
                let path = entry.path.clone();
                let hover_path = entry.path.clone();
                row.cursor_pointer()
                    .on_hover(cx.listener(move |this, hovered, _, cx| {
                        let prev = this.hovered_nav.clone();
                        if *hovered {
                            this.hovered_nav = Some(hover_path.clone());
                        } else if this.hovered_nav.as_deref() == Some(hover_path.as_str()) {
                            this.hovered_nav = None;
                        }
                        if prev != this.hovered_nav {
                            cx.notify();
                        }
                    }))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if entry.directory {
                            this.toggle_folder(path.clone(), cx);
                        } else {
                            cx.emit(FilePreviewEvent::OpenRequested(path.clone()));
                        }
                    }))
            })
            .when(!entry.path.is_empty(), |row| {
                let right_path = entry.path.clone();
                let right_name = entry.name.clone();
                let is_directory = entry.directory;
                let is_previewable = entry.previewable;
                row.on_mouse_down(
                    gpui::MouseButton::Right,
                    cx.listener(move |this, event: &gpui::MouseDownEvent, window, cx| {
                        cx.stop_propagation();
                        let focus = cx.focus_handle();
                        focus.focus(window, cx);
                        let state = TreeContextMenu {
                            path: right_path.clone(),
                            name: right_name.clone(),
                            directory: is_directory,
                            previewable: is_previewable,
                            window: window.window_handle().window_id(),
                            position: event.position,
                            focus,
                        };
                        let items = this.tree_menu_entries(&state, cx);
                        this.tree_menu =
                            (!crate::components::open_context_popup(items, event.position, window, cx))
                                .then_some(state);
                        cx.notify();
                    }),
                )
            });
        if let Some(anim) = row_anim.filter(|_| !sticky) {
            use gpui::AnimationExt as _;
            return row
                .with_animation(
                    SharedString::from(format!(
                        "file-tree-row-{}-{}:{anim_key}",
                        if anim.opening { "enter" } else { "exit" },
                        anim.generation
                    )),
                    gpui::Animation::new(std::time::Duration::from_millis(160))
                        .with_easing(gpui::ease_out_quint()),
                    move |el, t| {
                        let opacity = if anim.opening { t } else { 1. - t };
                        el.opacity(opacity)
                    },
                )
                .into_any_element();
        }
        row.into_any_element()
    }

    pub(super) fn relative_tree_path(&self, path: &str) -> Option<String> {
        let (root, _) = self.navigation.as_ref()?;
        let relative = std::path::Path::new(path)
            .strip_prefix(std::path::Path::new(root))
            .ok()?
            .to_string_lossy()
            .into_owned();
        (!relative.is_empty() && relative != path).then_some(relative)
    }

    pub(super) fn tree_menu_entries(
        &self,
        state: &TreeContextMenu,
        cx: &Context<Self>,
    ) -> Vec<crate::components::PopupMenuEntry> {
        use crate::components::{PopupMenuAction, PopupMenuEntry};

        let path = state.path.clone();
        let name = state.name.clone();
        let relative_path = self.relative_tree_path(&path);
        let expanded = state.directory && self.folders.get(&path).is_some_and(|node| node.expanded);
        let mut items = Vec::new();
        if state.directory {
            let toggle_path = path.clone();
            items.push(
                PopupMenuAction::in_context(
                    "tree-menu-toggle-dir",
                    if expanded {
                        "收起目录"
                    } else {
                        "展开目录"
                    },
                    cx,
                    move |this, _, cx| {
                        this.tree_menu = None;
                        this.toggle_folder(toggle_path.clone(), cx);
                    },
                )
                .into(),
            );
        } else if state.previewable {
            let open_path = path.clone();
            items.push(
                PopupMenuAction::in_context(
                    "tree-menu-open-file",
                    "打开文件",
                    cx,
                    move |this, _, cx| {
                        this.tree_menu = None;
                        cx.emit(FilePreviewEvent::OpenRequested(open_path.clone()));
                        cx.notify();
                    },
                )
                .into(),
            );
        }
        if !state.directory && self.reveal_in_project_action {
            let reveal_path = path.clone();
            items.push(
                PopupMenuAction::in_context(
                    "tree-menu-reveal-in-project",
                    "转到项目",
                    cx,
                    move |this, _, cx| {
                        this.tree_menu = None;
                        cx.emit(FilePreviewEvent::RevealInProject {
                            path: reveal_path.clone(),
                        });
                        cx.notify();
                    },
                )
                .into(),
            );
        }
        if !state.directory && self.history_action {
            let history_path = path.clone();
            items.push(
                PopupMenuAction::in_context(
                    "tree-menu-file-history",
                    "查看文件改动历史",
                    cx,
                    move |this, _, cx| {
                        this.tree_menu = None;
                        cx.emit(FilePreviewEvent::HistoryRequested {
                            path: history_path.clone(),
                        });
                        cx.notify();
                    },
                )
                .into(),
            );
        }
        if !items.is_empty() {
            items.push(PopupMenuEntry::Separator);
        }
        let copy_path = path.clone();
        items.push(
            PopupMenuAction::in_context(
                "tree-menu-copy-path",
                if state.directory {
                    "复制目录路径"
                } else {
                    "复制文件路径"
                },
                cx,
                move |this, _, cx| {
                    this.tree_menu = None;
                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(copy_path.clone()));
                    cx.notify();
                },
            )
            .into(),
        );
        if let Some(rel) = relative_path {
            items.push(
                PopupMenuAction::in_context(
                    "tree-menu-copy-relative",
                    "复制相对路径",
                    cx,
                    move |this, _, cx| {
                        this.tree_menu = None;
                        cx.write_to_clipboard(gpui::ClipboardItem::new_string(rel.clone()));
                        cx.notify();
                    },
                )
                .into(),
            );
        }
        items.push(
            PopupMenuAction::in_context(
                "tree-menu-copy-name",
                "复制名称",
                cx,
                move |this, _, cx| {
                    this.tree_menu = None;
                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(name.clone()));
                    cx.notify();
                },
            )
            .into(),
        );
        if !path.starts_with("ssh://") {
            items.push(PopupMenuEntry::Separator);
            let reveal_label = crate::desktop::reveal_in_file_manager_label();
            items.push(
                PopupMenuAction::in_context(
                    "tree-menu-reveal",
                    reveal_label,
                    cx,
                    move |this, _, cx| {
                        this.tree_menu = None;
                        #[cfg(target_os = "macos")]
                        let _ = std::process::Command::new("open")
                            .arg("-R")
                            .arg(&path)
                            .spawn();
                        #[cfg(target_os = "windows")]
                        let _ = std::process::Command::new("explorer")
                            .arg(format!("/select,{path}"))
                            .spawn();
                        #[cfg(not(any(target_os = "macos", target_os = "windows")))]
                        if let Some(parent) = std::path::Path::new(&path).parent() {
                            let _ = std::process::Command::new("xdg-open").arg(parent).spawn();
                        }
                        cx.notify();
                    },
                )
                .into(),
            );
        }
        items
    }

    pub(super) fn tree_context_menu(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<gpui::AnyElement> {
        let state = self.tree_menu.as_ref()?;
        if state.window != window.window_handle().window_id() {
            return None;
        }
        let theme = crate::theme::resolve_theme(self.theme, cx);
        let menu =
            context_menu_surface_with_preferences("file-preview-tree-menu", theme, 212., cx)
                .debug_selector(|| "file-preview-tree-menu".into())
                .track_focus(&state.focus)
                .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                    this.tree_menu = None;
                    cx.notify();
                }))
                .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, _, cx| {
                    if event.keystroke.key == "escape" {
                        this.tree_menu = None;
                        cx.stop_propagation();
                        cx.notify();
                    }
                }))
                .children(
                    self.tree_menu_entries(state, cx)
                        .into_iter()
                        .map(|entry| entry.render(theme)),
                );
        Some(
            gpui::deferred(
                gpui::anchored()
                    .position(state.position)
                    .snap_to_window_with_margin(px(8.))
                    .child(menu),
            )
            .with_priority(40)
            .into_any_element(),
        )
    }

    pub(super) fn navigation_tree(
        &self,
        entries: &[FilePreviewEntry],
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let theme = crate::theme::resolve_theme(self.theme, cx);
        let p = theme.palette();
        let mut rows = Vec::new();
        self.tree_rows_animated(entries, 0, None, &mut rows);
        if rows.is_empty() {
            return div()
                .id("file-preview-tree")
                .h_full()
                .child(div().p_4().child("空目录"));
        }
        let plain_rows = rows
            .iter()
            .map(|(entry, depth, _)| (entry.clone(), *depth))
            .collect::<Vec<_>>();
        let base = &self.navigation_scroll.0.borrow().base_handle;
        let max_y = f32::from(base.max_offset().y).max(0.0);
        let scroll_top = (-f32::from(base.offset().y)).clamp(0.0, max_y);
        let sticky_rows = Self::sticky_tree_ancestors(&plain_rows, scroll_top);
        let rows = std::rc::Rc::new(rows);
        let count = rows.len();
        div()
            .id("file-preview-tree")
            .relative()
            .h_full()
            .min_h_0()
            .px(px(6.))
            .py_1()
            .on_scroll_wheel(cx.listener(|_, _, _, cx| cx.notify()))
            .child(
                gpui::uniform_list(
                    "file-preview-tree-rows",
                    count,
                    cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                        range
                            .map(|index| {
                                let (entry, depth, row_anim) = rows[index].clone();
                                let expanded = this
                                    .folders
                                    .get(&entry.path)
                                    .is_some_and(|node| node.expanded);
                                this.render_tree_row(entry, depth, expanded, false, row_anim, cx)
                            })
                            .collect::<Vec<_>>()
                    }),
                )
                .h_full()
                .w_full()
                .track_scroll(&self.navigation_scroll),
            )
            .when(!sticky_rows.is_empty(), |tree| {
                let sticky_items = sticky_rows
                    .into_iter()
                    .map(|(entry, depth)| {
                        let expanded = self
                            .folders
                            .get(&entry.path)
                            .is_some_and(|node| node.expanded);
                        self.render_tree_row(entry, depth, expanded, true, None, cx)
                    })
                    .collect::<Vec<_>>();
                tree.child(
                    div()
                        .debug_selector(|| "file-preview-tree-sticky".into())
                        .absolute()
                        .top_0()
                        .left_0()
                        .right_0()
                        .px(px(6.))
                        .bg(rgb(p.panel))
                        .border_b_1()
                        .border_color(rgb(p.border))
                        .shadow_sm()
                        .on_mouse_down(
                            gpui::MouseButton::Left,
                            cx.listener(|_, _, _, cx| cx.stop_propagation()),
                        )
                        .children(sticky_items),
                )
            })
    }

    /// Retain the folder independently of the currently previewed file.
    pub fn set_navigation(
        &mut self,
        path: String,
        mut entries: Vec<FilePreviewEntry>,
        truncated: bool,
        cx: &mut Context<Self>,
    ) {
        Self::append_truncation(&mut entries, truncated);
        self.breadcrumb.update(cx, |b, cx| {
            b.set_directory_entries(path.clone(), entries.clone(), cx);
        });
        if let Some((root, _)) = &self.navigation {
            if root != &path && std::path::Path::new(&path).starts_with(root) {
                let node = self.folders.entry(path).or_default();
                node.entries = Some(entries);
                node.expanded = true;
                cx.notify();
                return;
            }
            if root != &path {
                self.folders.clear();
                self.navigation_scroll = Default::default();
            }
        } else {
            self.folders.clear();
            self.navigation_scroll = Default::default();
        }
        self.navigation = Some((path, entries));
        cx.notify();
    }

    pub fn set_directory(
        &mut self,
        path: String,
        parent: Option<String>,
        entries: Vec<FilePreviewEntry>,
        cx: &mut Context<Self>,
    ) {
        self.loading_path = None;
        #[cfg(feature = "markdown")]
        {
            self.markdown_task = None;
            self.markdown = None;
        }
        self.markdown_available = false;
        self.set_navigation(path.clone(), entries.clone(), false, cx);
        self.path = path;
        self.parent = parent;
        self.clear_html();
        self.page = Page::Directory(entries);
        self.sync_breadcrumb_path(cx);
        self.markdown_preview = false;
        self.subscriptions.clear();
        self.scroll = Default::default();
        cx.notify();
    }

    pub(super) fn read_local_directory_entries(dir_path: &str) -> Option<Vec<FilePreviewEntry>> {
        let p = std::path::Path::new(dir_path);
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

    pub(super) fn request_directory_if_needed(&mut self, dir_path: &str, cx: &mut Context<Self>) {
        if self
            .navigation
            .as_ref()
            .is_some_and(|(root, _)| root == dir_path)
        {
            return;
        }
        let node = self.folders.entry(dir_path.to_owned()).or_default();
        if let Some(entries) = node.entries.clone() {
            self.breadcrumb.update(cx, |b, cx| {
                b.set_directory_entries(dir_path.to_owned(), entries, cx);
            });
            return;
        }
        if let Some(entries) = Self::read_local_directory_entries(dir_path) {
            node.entries = Some(entries.clone());
            self.breadcrumb.update(cx, |b, cx| {
                b.set_directory_entries(dir_path.to_owned(), entries, cx);
            });
            return;
        }
        if node.loading.is_none() {
            self.next_request += 1;
            node.loading = Some(self.next_request);
            node.error = None;
            cx.emit(FilePreviewEvent::DirectoryRequested {
                path: dir_path.to_owned(),
                request: self.next_request,
            });
        }
    }

}
