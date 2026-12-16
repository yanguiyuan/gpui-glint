use std::{path::PathBuf, rc::Rc};

use gpui::{App, ElementId, Entity, SharedString, Window, div, prelude::*, px, rgb};

use super::{Icon, Popover, PopupMenuAction, PopupMenuEntry, SearchInput, TextEntry};
use crate::theme::ThemePreset;

pub struct ProjectOption {
    pub path: PathBuf,
    pub label: String,
    pub icon: Icon,
    pub selected: bool,
    pub default_space: bool,
}

/// Project navigation shared by topbars and the composer. The host supplies
/// the project catalog, selection behavior, and actions below the list.
pub struct ProjectSelector {
    id: ElementId,
    trigger_selector: &'static str,
    label: String,
    icon: Icon,
    open: bool,
    projects: Vec<ProjectOption>,
    search: Option<Entity<TextEntry>>,
    empty_label: SharedString,
    theme: ThemePreset,
}

impl ProjectSelector {
    pub fn new(
        id: impl Into<ElementId>,
        trigger_selector: &'static str,
        label: String,
        icon: Icon,
        projects: Vec<ProjectOption>,
        theme: ThemePreset,
    ) -> Self {
        Self {
            id: id.into(),
            trigger_selector,
            label,
            icon,
            open: false,
            projects,
            search: None,
            empty_label: "暂无项目".into(),
            theme,
        }
    }

    pub fn open(mut self, open: bool) -> Self {
        self.open = open;
        self
    }

    pub fn search(mut self, entry: Entity<TextEntry>) -> Self {
        self.search = Some(entry);
        self
    }

    pub fn empty_label(mut self, label: impl Into<SharedString>) -> Self {
        self.empty_label = label.into();
        self
    }

    /// Share the project actions between the AppKit menu and GPUI popover.
    pub fn menu(
        mut self,
        actions: Vec<PopupMenuEntry>,
        on_select: impl Fn(&std::path::Path, &mut Window, &mut App) + 'static,
    ) -> Popover {
        let on_select = Rc::new(on_select);
        let mut native = vec![PopupMenuEntry::Heading("切换项目".into())];
        if self.projects.is_empty() {
            native.push(PopupMenuEntry::Heading("暂无项目".into()));
        }
        native.extend(self.projects.iter().map(|project| {
            let path = project.path.clone();
            let select = on_select.clone();
            let title = if project.default_space {
                format!("{} · 默认空间", project.label)
            } else {
                project.label.clone()
            };
            PopupMenuAction::new("choose-project", title, {
                let path = path.clone();
                move |window, cx| select(&path, window, cx)
            })
            .detail(crate::paths::display_path(&path))
            .icon(project.icon)
            .checked(project.selected)
            .into()
        }));
        if !actions.is_empty() {
            native.push(PopupMenuEntry::Separator);
            native.extend(actions.iter().cloned());
        }

        let theme = self.theme;
        let mut fallback = div().flex().flex_col();
        if self.open {
            fallback = fallback.children(actions.into_iter().map(|entry| entry.render(theme)));
        } else {
            self.projects.clear();
        }

        self.popover(fallback, move |path, window, cx| {
            on_select(path, window, cx)
        })
        .native_menu(native)
    }

    pub fn popover(
        self,
        actions: impl IntoElement,
        on_select: impl Fn(&std::path::Path, &mut Window, &mut App) + 'static,
    ) -> Popover {
        let p = self.theme.palette();
        let selector = self.trigger_selector;
        let trigger = div()
            .debug_selector(move || selector.into())
            .h(px(28.))
            .flex()
            .items_center()
            .gap_2()
            .px_2()
            .rounded(px(6.))
            .hover(|style| style.bg(rgb(p.surface_subtle)))
            .child(self.icon.render(15.).text_color(rgb(p.text_muted)))
            .child(div().max_w(px(168.)).truncate().child(self.label))
            .child(Icon::disclosure(12., self.open).text_color(rgb(p.text_muted)));
        let on_select = Rc::new(on_select);
        let empty_label = self.empty_label;
        let list = div()
            .id("project-picker-list")
            .max_h(px(220.))
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap(px(2.))
            .when(self.projects.is_empty(), |list| {
                list.child(
                    div()
                        .px_2()
                        .py_2()
                        .text_color(rgb(p.text_muted))
                        .child(empty_label),
                )
            })
            .children(self.projects.into_iter().map(|project| {
                let select = on_select.clone();
                let selector = format!("choose-project:{}", project.path.display());
                div()
                    .id(SharedString::from(selector.clone()))
                    .debug_selector(move || selector.clone())
                    .h(px(40.))
                    .flex_shrink_0()
                    .px_2()
                    .flex()
                    .items_center()
                    .gap_2()
                    .rounded(px(5.))
                    .cursor_pointer()
                    .when(project.selected, |row| row.bg(rgb(p.accent_tint)))
                    .hover(|style| style.bg(rgb(p.accent_tint)))
                    .child(
                        project
                            .icon
                            .render(15.)
                            .flex_shrink_0()
                            .text_color(rgb(p.text_muted)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .child(div().truncate().child(project.label))
                            .child(
                                div()
                                    .text_size(px(10.))
                                    .text_color(rgb(p.text_muted))
                                    .truncate()
                                    .child(crate::paths::display_path(&project.path)),
                            ),
                    )
                    .when(project.default_space, |row| {
                        row.child(
                            div()
                                .text_size(px(9.))
                                .text_color(rgb(p.text_muted))
                                .child("默认空间"),
                        )
                    })
                    .when(project.selected, |row| {
                        row.child(
                            Icon::CheckCircle
                                .render(14.)
                                .flex_shrink_0()
                                .text_color(rgb(p.accent)),
                        )
                    })
                    .on_click(move |_, window, cx| select(&project.path, window, cx))
            }));
        let content = div()
            .flex()
            .flex_col()
            .child(
                div()
                    .px_2()
                    .pt_2()
                    .pb_1()
                    .text_size(px(10.))
                    .text_color(rgb(p.text_muted))
                    .child("切换项目"),
            )
            .when_some(self.search, |col, entry| {
                col.child(
                    div()
                        .debug_selector(|| "project-picker-search".into())
                        .px_1()
                        .pb_1p5()
                        .child(
                            SearchInput::new("搜索项目…")
                                .theme(self.theme)
                                .full_width()
                                .control(entry)
                                .render(),
                        ),
                )
            })
            .child(list)
            .child(div().h(px(1.)).mx_2().my_1().bg(rgb(p.border)))
            .child(actions);
        Popover::new(self.id, trigger, content)
            .open(self.open)
            .trigger_height(28.)
            .width(316.)
            .padding(6.)
            .theme(self.theme)
    }
}
