//! Row element rendering helpers for [`ChangeNavigation`].

use super::*;

impl ChangeNavigation {
    pub fn group_element(title: &str, count: usize, conflict: bool) -> gpui::Div {
        div()
            .h(px(ROW_HEIGHT))
            .flex_shrink_0()
            .w_full()
            .px(px(6.))
            .flex()
            .items_center()
            .gap_2()
            .font_weight(gpui::FontWeight::SEMIBOLD)
            .text_size(px(12.))
            .when(conflict, |row| row.child(Icon::GitConflict.render(13.)))
            .child(format!("{title} · {count}"))
    }

    pub(super) fn group_row(
        &self,
        title: String,
        count: usize,
        staged: Option<bool>,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let mut row = Self::group_element(&title, count, title == "待解决冲突");
        if self.stage_controls
            && let Some(staged) = staged
        {
            let checked = if self.stage_intents.is_empty() {
                staged
            } else {
                let mut files = self
                    .rows
                    .iter()
                    .filter_map(|row| match row {
                        ChangeRow::File {
                            path,
                            staged: layer,
                            status: Some(status),
                            ..
                        } if *layer == staged && *status != ChangeStatus::Conflict => {
                            Some(self.stage_intents.get(path).copied().unwrap_or(staged))
                        }
                        _ => None,
                    })
                    .peekable();
                if files.peek().is_some() {
                    files.all(|checked| checked)
                } else {
                    staged
                }
            };
            row = row.child(div().flex_1()).child(self.stage_checkbox(
                format!("stage-group:{staged}"),
                checked,
                self.available_groups[usize::from(staged)],
                ChangeNavigationEvent::StageGroup {
                    layer: staged,
                    staged: !checked,
                },
                cx,
            ));
        }
        row
    }

    pub fn directory_element(
        selector: String,
        label: String,
        depth: usize,
        count: usize,
        collapsed: bool,
        theme: ThemePreset,
    ) -> gpui::Stateful<gpui::Div> {
        let p = theme.palette();
        div()
            .id(SharedString::from(selector.clone()))
            .debug_selector(move || selector.clone())
            .h(px(ROW_HEIGHT))
            .flex_shrink_0()
            .w_full()
            .pr_2()
            .pl(px(6. + depth as f32 * 16.))
            .rounded(px(6.))
            .flex()
            .items_center()
            .gap_2()
            .cursor_pointer()
            .text_size(px(12.))
            .hover(|style| style.bg(rgb(p.surface_subtle)))
            .child(Icon::disclosure(12., !collapsed))
            .child(Icon::Folder.render(14.))
            .child(div().flex_1().min_w_0().truncate().child(label))
            .child(
                div()
                    .text_size(px(10.))
                    .text_color(rgb(p.text_muted))
                    .child(count.to_string()),
            )
    }

    pub(super) fn directory_row(
        &self,
        path: String,
        label: String,
        depth: usize,
        count: usize,
        collapsed: bool,
        staged: Option<bool>,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let selector = match staged {
            Some(layer) => format!("change-directory:{path}:{layer}"),
            None => format!("change-directory:{path}"),
        };
        let theme = crate::theme::resolve_theme(self.theme, cx);
        let mut row = Self::directory_element(selector, label, depth, count, collapsed, theme);
        if self.stage_controls
            && let Some(layer) = staged
        {
            row = row.child(self.stage_checkbox(
                format!("stage-directory:{path}:{layer}"),
                layer,
                self.available_directories[usize::from(layer)].contains(&path),
                ChangeNavigationEvent::StageDirectory {
                    path: path.clone(),
                    layer,
                    staged: !layer,
                },
                cx,
            ));
        }
        let menu_path = path.clone();
        row.on_mouse_down(
            gpui::MouseButton::Right,
            cx.listener(move |_, event: &gpui::MouseDownEvent, _, cx| {
                cx.stop_propagation();
                cx.emit(ChangeNavigationEvent::DirectoryMenu {
                    path: menu_path.clone(),
                    staged,
                    position: event.position,
                });
            }),
        )
        .on_click(cx.listener(move |_, _, _, cx| {
            cx.emit(ChangeNavigationEvent::ToggleDirectory {
                path: path.clone(),
                staged,
            });
        }))
    }

    pub(super) fn file_row(
        &self,
        path: String,
        label: String,
        depth: usize,
        status: Option<ChangeStatus>,
        staged: bool,
        additions: Option<usize>,
        deletions: Option<usize>,
        binary: bool,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let theme = crate::theme::resolve_theme(self.theme, cx);
        let p = theme.palette();
        let color = status.map_or(p.text, |status| status.color(theme));
        let conflict = status == Some(ChangeStatus::Conflict);
        let icon = if conflict {
            Icon::GitConflict
        } else {
            Icon::for_file_name(&label)
        };
        let selector = format!("change-file:{path}:{staged}");
        let marker = format!("selected-conflict-file:{path}");
        let active = self
            .selected
            .as_ref()
            .is_some_and(|(selected, layer)| selected == &path && *layer == staged);
        let mut row = div()
            .id(SharedString::from(selector.clone()))
            .debug_selector(move || selector.clone())
            .relative()
            .h(px(ROW_HEIGHT))
            .flex_shrink_0()
            .w_full()
            .pr_2()
            .pl(px(18. + depth as f32 * 14.))
            .rounded(px(6.))
            .flex()
            .items_center()
            .gap_1p5()
            .cursor_pointer()
            .text_size(px(12.))
            .when(active, |row| row.bg(rgb(p.accent_tint)))
            .when(active && conflict, |row| {
                row.child(
                    div()
                        .absolute()
                        .left_0()
                        .top(px(6.))
                        .bottom(px(6.))
                        .w(px(3.))
                        .rounded(px(2.))
                        .bg(rgb(p.accent))
                        .debug_selector(move || marker.clone()),
                )
            })
            .when(!active, |row| row.hover(|row| row.bg(rgb(p.surface_subtle))))
            .child(icon.render(14.).text_color(rgb(color)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_color(rgb(color))
                    .child(label),
            )
            .when_some(status, |row, status| {
                row.child(
                    div()
                        .flex_shrink_0()
                        .w(px(12.))
                        .text_align(gpui::TextAlign::Center)
                        .font_family(crate::code_font::family())
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_size(px(10.5))
                        .text_color(rgb(color))
                        .child(status.short_label()),
                )
            });
        if binary && !conflict && status != Some(ChangeStatus::Untracked) {
            row = row.child(
                div()
                    .debug_selector(|| "change-file-binary".into())
                    .flex_shrink_0()
                    .text_size(px(10.))
                    .text_color(rgb(p.text_muted))
                    .child("二进制"),
            );
        }
        let add = additions.filter(|&n| n > 0);
        let del = deletions.filter(|&n| n > 0);
        if add.is_some() || del.is_some() {
            let mut stats = div()
                .flex_shrink_0()
                .flex()
                .items_center()
                .gap_1()
                .font_family(crate::code_font::family())
                .text_size(px(10.));
            if let Some(count) = add {
                stats = stats.child(
                    div()
                        .text_color(rgb(theme.tokens().success))
                        .child(format!("+{count}")),
                );
            }
            if let Some(count) = del {
                stats = stats.child(
                    div()
                        .text_color(rgb(theme.tokens().danger))
                        .child(format!("−{count}")),
                );
            }
            row = row.child(stats);
        }
        if self.stage_controls && status.is_some() {
            let checked = self.stage_intents.get(&path).copied().unwrap_or(staged);
            row = row.child(self.stage_checkbox(
                format!("stage-file:{path}:{staged}"),
                checked,
                !self.blocked_files.contains(&path),
                ChangeNavigationEvent::Stage {
                    paths: vec![path.clone()],
                    staged: !checked,
                },
                cx,
            ));
        }
        let menu_path = path.clone();
        row.on_mouse_down(
            MouseButton::Right,
            cx.listener(move |_, event: &gpui::MouseDownEvent, _, cx| {
                cx.stop_propagation();
                cx.emit(ChangeNavigationEvent::Menu {
                    path: menu_path.clone(),
                    position: event.position,
                });
            }),
        )
        .on_click(cx.listener(move |this, event: &gpui::ClickEvent, window, cx| {
            window.focus(&this.focus, cx);
            this.selected = Some((path.clone(), staged));
            if event.click_count() >= 2 {
                cx.emit(ChangeNavigationEvent::Open { path: path.clone() });
            } else {
                cx.emit(ChangeNavigationEvent::Select {
                    path: path.clone(),
                    staged,
                });
            }
            cx.notify();
        }))
    }

    fn stage_checkbox(
        &self,
        selector: String,
        checked: bool,
        available: bool,
        event: ChangeNavigationEvent,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let mut checkbox = Checkbox::new("").checked(checked).theme(crate::theme::resolve_theme(self.theme, cx));
        if available {
            let weak = cx.entity().downgrade();
            checkbox = checkbox.on_change(move |_, _, cx| {
                cx.stop_propagation();
                let _ = weak.update(cx, |_, cx| cx.emit(event.clone()));
            });
        }
        div()
            .id(SharedString::from(selector.clone()))
            .debug_selector(move || selector.clone())
            .flex_shrink_0()
            .p_1()
            .when(!available, |row| row.opacity(0.4))
            .child(checkbox.render())
            .on_click(|_, _, cx| cx.stop_propagation())
    }

    pub(super) fn row(&self, index: usize, cx: &mut Context<Self>) -> gpui::AnyElement {
        let Some(row) = self.rows.get(index).cloned() else {
            return div().into_any_element();
        };
        match row {
            ChangeRow::Group {
                title,
                count,
                staged,
            } => self.group_row(title, count, staged, cx).into_any_element(),
            ChangeRow::Directory {
                path,
                label,
                depth,
                count,
                collapsed,
                staged,
            } => self
                .directory_row(path, label, depth, count, collapsed, staged, cx)
                .into_any_element(),
            ChangeRow::File {
                path,
                label,
                depth,
                status,
                staged,
                additions,
                deletions,
                binary,
            } => self
                .file_row(
                    path, label, depth, status, staged, additions, deletions, binary, cx,
                )
                .into_any_element(),
        }
    }
}

pub(super) fn row_key(row: &ChangeRow) -> Option<(String, bool)> {
    match row {
        ChangeRow::File { path, staged, .. } => Some((path.clone(), *staged)),
        _ => None,
    }
}
