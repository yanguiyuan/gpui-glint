use super::*;

impl Render for ProjectFiles {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.sync_active_symbol_outline(cx);
        let p = self.theme(cx).palette();
        let document_pane = self.render_document_pane(cx);
        let weak = cx.entity().downgrade();
        let segments = SegmentedControl::new([
            SegmentOption::new("")
                .icon(Icon::Folders)
                .tooltip("文件目录")
                .debug_selector("project-directory-segment"),
            SegmentOption::new("")
                .icon(Icon::Search)
                .tooltip("项目搜索")
                .debug_selector("project-search-segment"),
            SegmentOption::new("")
                .icon(Icon::Workflow)
                .tooltip("Git Graph")
                .debug_selector("project-git-graph-segment"),
            SegmentOption::new("")
                .icon(Icon::GitBranch)
                .tooltip("变更")
                .status_dot(self.has_git_changes.then_some(p.accent))
                .debug_selector("project-git-changes-segment"),
        ])
        .id("project-explorer-mode")
        .compact()
        .selected(self.mode.index())
        .theme(self.theme(cx))
        .on_change(move |index, window, cx| {
            let _ = weak.update(cx, |this, cx| match ExplorerMode::from_index(index) {
                ExplorerMode::Search => this.show_search(Some(window), cx),
                ExplorerMode::Graph => this.show_git_graph(cx),
                ExplorerMode::Changes => this.show_changes(cx),
                ExplorerMode::Tree => {
                    this.mode = ExplorerMode::Tree;
                    if this.tree_refresh_pending {
                        this.tree_refresh_pending = false;
                        this.refresh_tree_silent(cx);
                    }
                    if let Some(path) = this
                        .active
                        .and_then(|index| this.documents.get(index))
                        .filter(|doc| matches!(doc.view, DocumentView::File(_)))
                        .map(|doc| doc.path.clone())
                    {
                        this.tree.update(cx, |view, cx| view.set_selected_path(path, cx));
                    }
                    cx.notify();
                }
            });
        })
        .render_with_tooltips(cx);
        let navigation = match self.mode {
            ExplorerMode::Search => Some(self.search_sidebar_panel(cx)),
            ExplorerMode::Graph => self.git_history.clone().map(IntoElement::into_any_element),
            ExplorerMode::Changes => self.changes.clone().map(IntoElement::into_any_element),
            ExplorerMode::Tree => Some(self.tree.clone().into_any_element()),
        };
        let weak = cx.entity().downgrade();
        let islands = self.theme(cx).uses_floating_islands();
        let island_gap = self.theme(cx).island_gap();
        let explorer_width = self
            .explorer_width
            .clamp(EXPLORER_MIN_WIDTH, self.explorer_maximum.get());
        div()
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .min_h_0()
            .min_w_0()
            .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, window, cx| {
                let key = event.keystroke.key.as_str();
                let mods = event.keystroke.modifiers;
                let primary = mods.platform || mods.control;
                if mods.alt && !mods.control && !mods.platform && !mods.shift {
                    if key == "left" {
                        this.navigate_history(false, cx);
                        cx.stop_propagation();
                        return;
                    }
                    if key == "right" {
                        this.navigate_history(true, cx);
                        cx.stop_propagation();
                        return;
                    }
                }
                if primary && !mods.alt && !mods.shift && key.eq_ignore_ascii_case("e") {
                    this.open_recent_files_picker(window, cx);
                    cx.stop_propagation();
                    return;
                }
                if (primary && !mods.alt && !mods.shift && key.eq_ignore_ascii_case("f12"))
                    || (primary && mods.shift && !mods.alt && key.eq_ignore_ascii_case("o"))
                {
                    this.open_symbol_outline_picker(window, cx);
                    cx.stop_propagation();
                    return;
                }
                if !primary && !mods.alt && !mods.shift && key.eq_ignore_ascii_case("f2") {
                    this.trigger_lsp_action_at_cursor(
                        gpui_glint::components::SymbolAction::Rename,
                        Some(window),
                        cx,
                    );
                    cx.stop_propagation();
                    return;
                }
                if mods.alt && !primary && !mods.shift && key == "enter" {
                    this.trigger_lsp_action_at_cursor(
                        gpui_glint::components::SymbolAction::CodeAction,
                        Some(window),
                        cx,
                    );
                    cx.stop_propagation();
                    return;
                }
                if primary && !mods.alt && !mods.shift && key.eq_ignore_ascii_case("q") {
                    this.trigger_lsp_action_at_cursor(
                        gpui_glint::components::SymbolAction::Hover,
                        Some(window),
                        cx,
                    );
                    cx.stop_propagation();
                    return;
                }
                if primary && !mods.alt && !mods.shift && key.eq_ignore_ascii_case("p") {
                    this.trigger_lsp_action_at_cursor(
                        gpui_glint::components::SymbolAction::SignatureHelp,
                        Some(window),
                        cx,
                    );
                    cx.stop_propagation();
                    return;
                }
                if primary && !mods.alt && !mods.shift && key == "space" {
                    this.trigger_lsp_action_at_cursor(
                        gpui_glint::components::SymbolAction::Completion,
                        Some(window),
                        cx,
                    );
                    cx.stop_propagation();
                    return;
                }
                if key == "escape" && this.lsp_view.read(cx).has_active_overlay() {
                    this.lsp_host.servers_menu_open = false;
                    this.lsp_view.update(cx, |view, cx| view.clear_overlays(cx));
                    cx.stop_propagation();
                    cx.notify();
                }
            }))
            .on_mouse_down(
                gpui::MouseButton::Navigate(gpui::NavigationDirection::Back),
                cx.listener(|this, _, _, cx| {
                    this.navigate_history(false, cx);
                    cx.stop_propagation();
                }),
            )
            .on_mouse_down(
                gpui::MouseButton::Navigate(gpui::NavigationDirection::Forward),
                cx.listener(|this, _, _, cx| {
                    this.navigate_history(true, cx);
                    cx.stop_propagation();
                }),
            )
            .on_children_prepainted(move |bounds, _, cx| {
                let available: f32 = bounds
                    .iter()
                    .take(3)
                    .map(|bounds| f32::from(bounds.size.width))
                    .sum();
                let maximum = (available - DOCUMENT_MIN_WIDTH - EXPLORER_DIVIDER_WIDTH)
                    .clamp(EXPLORER_MIN_WIDTH, EXPLORER_MAX_WIDTH);
                let _ = weak.update(cx, |this, cx| {
                    if this.explorer_maximum.replace(maximum) != maximum {
                        let id = cx.entity_id();
                        cx.defer(move |cx| cx.notify(id));
                    }
                });
            })
            .on_mouse_move(cx.listener(|this, event: &gpui::MouseMoveEvent, _, cx| {
                if let Some((start, width)) = this.explorer_resize {
                    if event.dragging() {
                        this.explorer_width = (width + f32::from(event.position.x - start))
                            .clamp(EXPLORER_MIN_WIDTH, this.explorer_maximum.get());
                    } else {
                        this.explorer_resize = None;
                    }
                    cx.stop_propagation();
                    cx.notify();
                } else if let Some((start_y, height)) = this.git_log_resize {
                    if event.dragging() {
                        this.git_log_height = (height - f32::from(event.position.y - start_y))
                            .clamp(GIT_LOG_MIN_HEIGHT, GIT_LOG_MAX_HEIGHT);
                    } else {
                        this.git_log_resize = None;
                    }
                    cx.stop_propagation();
                    cx.notify();
                }
            }))
            .on_mouse_up(
                gpui::MouseButton::Left,
                cx.listener(|this, _, _, _| {
                    this.explorer_resize = None;
                    this.git_log_resize = None;
                }),
            )
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
                    .w_full()
                    .flex()
                    .when(self.show_explorer_panel(), |root| {
                use gpui::AnimationExt as _;
                let dragging = self.explorer_resize.is_some();
                let explorer_open = self.explorer_visible;
                let divider_w = if islands { island_gap } else { EXPLORER_DIVIDER_WIDTH };
                let total_w = explorer_width + divider_w;
                let sidebar = div()
                    .h_full()
                    .min_h_0()
                    .flex_shrink_0()
                    .flex()
                    .child(
                        div()
                            .debug_selector(|| "project-explorer-sidebar".into())
                            .w(px(explorer_width))
                            .h_full()
                            .min_h_0()
                            .flex_shrink_0()
                            .flex()
                            .flex_col()
                            .overflow_hidden()
                            .when(islands, |el| {
                                gpui_glint::components::ThemeSurfaceExt::island_surface(
                                    el,
                                    self.theme(cx),
                                    gpui_glint::components::IslandSurface::Panel,
                                )
                            })
                            .when(!islands, |el| el.rounded_tl(px(15.)).bg(rgb(p.panel)))
                            .child(
                                div()
                                    .h(px(44.))
                                    .flex()
                                    .flex_shrink_0()
                                    .items_center()
                                    .gap_2()
                                    .px_3()
                                    .border_b_1()
                                    .border_color(rgb(if islands {
                                        self.theme(cx).tokens().border_subtle
                                    } else {
                                        p.border
                                    }))
                                    .child(
                                        div()
                                            .debug_selector(|| "project-explorer-title".into())
                                            .flex_1()
                                            .min_w_0()
                                            .truncate()
                                            .text_size(px(13.))
                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                            .text_color(rgb(p.text))
                                            .child(self.mode.title()),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .flex_shrink_0()
                                            .items_center()
                                            .gap_1()
                                            .when(
                                                matches!(
                                                    self.mode,
                                                    ExplorerMode::Graph | ExplorerMode::Changes
                                                ),
                                                |actions| {
                                                    actions.child(
                                                        IconButton::new(Icon::Refresh, "刷新 Git")
                                                            .plain()
                                                            .theme(self.theme(cx))
                                                            .render()
                                                            .debug_selector(|| {
                                                                "project-explorer-refresh".into()
                                                            })
                                                            .on_click(cx.listener(
                                                                |this, _, _, cx| match this.mode {
                                                                    ExplorerMode::Changes => {
                                                                        this.refresh_changes(cx)
                                                                    }
                                                                    _ => this.refresh_graph(cx),
                                                                },
                                                            )),
                                                    )
                                                },
                                            )
                                            .child(segments),
                                    ),
                            )
                            .child(div().flex_1().min_h_0().children(navigation))
                            .when(self.mode == ExplorerMode::Changes, |column| {
                                column
                                    .children(self.stash_section(cx))
                                    .children(self.commit_footer(cx))
                            })
                            .when(islands, |el| el.child(island_corners(self.theme(cx)))),
                    )
                    .child(
                        div()
                            .id("project-explorer-resize")
                            .debug_selector(|| "project-explorer-resize".into())
                            .group("project-explorer-resize-group")
                            .w(px(divider_w))
                            .h_full()
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor(gpui::CursorStyle::ResizeLeftRight)
                            .child(
                                div()
                                    .h_full()
                                    .w(px(if dragging { 2. } else { 1. }))
                                    .when(dragging, |el| el.bg(rgb(p.accent)))
                                    .when(!dragging && !islands, |el| el.bg(rgb(p.border)))
                                    .group_hover("project-explorer-resize-group", move |style| {
                                        style.w(px(2.)).bg(rgb(p.accent))
                                    }),
                            )
                            .on_mouse_down(
                                gpui::MouseButton::Left,
                                cx.listener(move |this, event: &gpui::MouseDownEvent, _, cx| {
                                    this.explorer_resize = Some((event.position.x, explorer_width));
                                    cx.stop_propagation();
                                }),
                            ),
                    );
                root.child(
                    div()
                        .overflow_hidden()
                        .h_full()
                        .flex_shrink_0()
                        .child(sidebar)
                        .with_animation(
                            if explorer_open {
                                "project-explorer-enter"
                            } else {
                                "project-explorer-exit"
                            },
                            gpui::Animation::new(Duration::from_millis(180))
                                .with_easing(gpui::ease_out_quint()),
                            move |view, t| {
                                let factor = if explorer_open { t } else { 1. - t };
                                view.w(px(total_w * factor))
                            },
                        ),
                )
            })
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .relative()
                            .flex_1()
                            .min_h_0()
                            .w_full()
                            .flex()
                            .when(islands, |row| row.gap(px(island_gap)))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .min_h_0()
                                    .h_full()
                                    .when(islands, |el| {
                                        gpui_glint::components::ThemeSurfaceExt::island_surface(
                                            el,
                                            self.theme(cx),
                                            gpui_glint::components::IslandSurface::Workspace,
                                        )
                                    })
                                    .child(document_pane)
                                    .when(islands, |el| el.child(island_corners(self.theme(cx)))),
                            )
                            .children(self.render_split_pane(cx).map(|split| {
                                if islands {
                                    gpui_glint::components::ThemeSurfaceExt::island_surface(
                                        div().flex_1().min_w_0().min_h_0().h_full(),
                                        self.theme(cx),
                                        gpui_glint::components::IslandSurface::Workspace,
                                    )
                                    .child(split)
                                    .child(island_corners(self.theme(cx)))
                                    .into_any_element()
                                } else {
                                    split.into_any_element()
                                }
                            }))
                            .when(self.show_symbol_outline_panel(), |row| {
                                use gpui::AnimationExt as _;
                                let outline_open = self.symbol_outline_open;
                                let reduce_motion = cx.reduce_motion();
                                if self.split_pane.is_none() {
                                    let panel = div()
                                        .w(px(SYMBOL_OUTLINE_WIDTH))
                                        .h_full()
                                        .min_h_0()
                                        .flex_shrink_0()
                                        .overflow_hidden()
                                        .when(islands, |el| {
                                            gpui_glint::components::ThemeSurfaceExt::island_surface(
                                                el,
                                                self.theme(cx),
                                                gpui_glint::components::IslandSurface::Panel,
                                            )
                                        })
                                        .when(!islands, |el| {
                                            el.border_l_1()
                                                .border_color(rgb(p.border))
                                                .bg(rgb(p.panel))
                                        })
                                        .child(self.symbol_outline.clone())
                                        .when(islands, |el| {
                                            el.child(island_corners(self.theme(cx)))
                                        });
                                    let wrapped: gpui::AnyElement = if reduce_motion {
                                        if outline_open {
                                            panel.into_any_element()
                                        } else {
                                            div().into_any_element()
                                        }
                                    } else {
                                        div()
                                            .overflow_hidden()
                                            .h_full()
                                            .flex_shrink_0()
                                            .child(panel)
                                            .with_animation(
                                                if outline_open {
                                                    "project-symbol-outline-enter"
                                                } else {
                                                    "project-symbol-outline-exit"
                                                },
                                                gpui::Animation::new(Duration::from_millis(180))
                                                    .with_easing(gpui::ease_out_quint()),
                                                move |view, t| {
                                                    let factor = if outline_open { t } else { 1. - t };
                                                    view.w(px(SYMBOL_OUTLINE_WIDTH * factor))
                                                },
                                            )
                                            .into_any_element()
                                    };
                                    row.child(wrapped)
                                } else {
                                    let overlay =
                                        gpui_glint::components::ThemeSurfaceExt::glass_overlay(
                                            div()
                                                .absolute()
                                                .top(px(40.))
                                                .right(px(8.))
                                                .bottom(px(8.))
                                                .w(px(236.))
                                                .overflow_hidden(),
                                            self.theme(cx),
                                            gpui_glint::components::OverlaySurface::Popover,
                                            gpui_glint::desktop::reduce_transparency(cx),
                                        )
                                        .shadow_xl()
                                        .occlude()
                                        .child(self.symbol_outline.clone());
                                    let wrapped: gpui::AnyElement = if reduce_motion {
                                        if outline_open {
                                            overlay.into_any_element()
                                        } else {
                                            div().into_any_element()
                                        }
                                    } else {
                                        overlay
                                            .with_animation(
                                                if outline_open {
                                                    "project-symbol-outline-float-enter"
                                                } else {
                                                    "project-symbol-outline-float-exit"
                                                },
                                                gpui::Animation::new(Duration::from_millis(150))
                                                    .with_easing(gpui::ease_out_quint()),
                                                move |view, t| {
                                                    let factor = if outline_open { t } else { 1. - t };
                                                    view.opacity(factor)
                                                        .mr(px(-12. * (1. - factor)))
                                                },
                                            )
                                            .into_any_element()
                                    };
                                    row.child(wrapped)
                                }
                            }),
                    )
                    .when(self.lsp_view.read(cx).is_problems_open(), |el| {
                        el.child(self.lsp_problems.clone())
                    })
                    .children(self.render_notifications_drawer(cx))
                    .children(self.render_test_runner_drawer(cx))
                    .children(self.render_branch_manager_drawer(cx))
                    .children(self.render_local_history_drawer(cx))
                    .children({
                        let terminal = (!self.git_log_bottom)
                            .then(|| self.bottom_panel.take())
                            .flatten();
                        if terminal.is_none() && self.show_bottom_git_log() {
                            self.bottom_git_log_panel(cx).map(IntoElement::into_any_element)
                        } else {
                            terminal
                        }
                    }),
            ),
            )
            .when(!self.external_status_bar, |el| el.child(self.render_status_bar(cx)))
            .children(self.tab_context_menu(window, cx))
            .children(self.editor_tools_overlay(cx))
            .children(self.change_context_menu(window, cx))
            .children(self.stash_context_menu(cx))
            .children(self.change_action_dialog(cx))
            .children(self.render_quick_picker(cx))
            .when(self.lsp_view.read(cx).has_active_overlay(), |el| {
                el.child(self.lsp_view.clone())
            })
    }
}



