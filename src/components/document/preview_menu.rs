use super::*;

impl DocumentEditor {
    pub(super) fn render_preview_context_menu(&self, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        let (position, active_submenu) = self.context_menu?;
        let theme = self.resolved_theme(cx);
        let p = theme.palette();
        let current_width = self.content_width;
        let current_toc_style = self.toc_style;
        let width_open = active_submenu == Some(PreviewSubmenu::ContentWidth);
        let toc_open = active_submenu == Some(PreviewSubmenu::TocStyle);
        let submenu_mouse_down: Rc<Cell<Option<gpui::Bounds<gpui::Pixels>>>> =
            Rc::new(Cell::new(None));

        let width_row = div()
            .id("document-context-width-trigger")
            .debug_selector(|| "document-context-width-trigger".into())
            .h(px(30.))
            .px(px(10.))
            .rounded(px(6.))
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            .text_size(px(12.))
            .cursor_pointer()
            .when(width_open, |el| {
                el.bg(rgb(p.accent)).text_color(rgb(0xffffff))
            })
            .when(!width_open, |el| {
                el.text_color(rgb(p.text))
                    .hover(|s| s.bg(rgb(p.surface_subtle)))
            })
            .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                if *hovered
                    && let Some((pos, open)) = this.context_menu
                    && open != Some(PreviewSubmenu::ContentWidth)
                {
                    this.context_menu = Some((pos, Some(PreviewSubmenu::ContentWidth)));
                    cx.notify();
                }
            }))
            .on_click(cx.listener(|this, _, _, cx| {
                cx.stop_propagation();
                if let Some((pos, open)) = this.context_menu {
                    let next = if open == Some(PreviewSubmenu::ContentWidth) {
                        None
                    } else {
                        Some(PreviewSubmenu::ContentWidth)
                    };
                    this.context_menu = Some((pos, next));
                    cx.notify();
                }
            }))
            .child("正文宽度")
            .child(Icon::ChevronRight.render(12.));

        let toc_row = div()
            .id("document-context-toc-trigger")
            .debug_selector(|| "document-context-toc-trigger".into())
            .h(px(30.))
            .px(px(10.))
            .rounded(px(6.))
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            .text_size(px(12.))
            .cursor_pointer()
            .when(toc_open, |el| {
                el.bg(rgb(p.accent)).text_color(rgb(0xffffff))
            })
            .when(!toc_open, |el| {
                el.text_color(rgb(p.text))
                    .hover(|s| s.bg(rgb(p.surface_subtle)))
            })
            .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                if *hovered
                    && let Some((pos, open)) = this.context_menu
                    && open != Some(PreviewSubmenu::TocStyle)
                {
                    this.context_menu = Some((pos, Some(PreviewSubmenu::TocStyle)));
                    cx.notify();
                }
            }))
            .on_click(cx.listener(|this, _, _, cx| {
                cx.stop_propagation();
                if let Some((pos, open)) = this.context_menu {
                    let next = if open == Some(PreviewSubmenu::TocStyle) {
                        None
                    } else {
                        Some(PreviewSubmenu::TocStyle)
                    };
                    this.context_menu = Some((pos, next));
                    cx.notify();
                }
            }))
            .child("目录形态")
            .child(Icon::ChevronRight.render(12.));

        let mut submenu = match active_submenu {
            Some(PreviewSubmenu::ContentWidth) => {
                let mut panel = crate::components::context_menu_surface_with_preferences(
                    "document-context-width-submenu",
                    theme,
                    132.,
                    cx,
                )
                .flex()
                .flex_col()
                .gap(px(2.))
                .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation());
                for preset in DocumentContentWidth::ALL.iter().copied() {
                    let checked = current_width == preset;
                    let id_str = format!("document-width-{preset:?}").to_lowercase();
                    let debug_id = id_str.clone();
                    panel = panel.child(
                        div()
                            .id(SharedString::from(id_str))
                            .debug_selector(move || debug_id.clone())
                            .h(px(28.))
                            .px(px(8.))
                            .rounded(px(5.))
                            .flex()
                            .items_center()
                            .gap_2()
                            .text_size(px(12.))
                            .text_color(rgb(p.text))
                            .cursor_pointer()
                            .hover(|s| s.bg(rgb(p.surface_subtle)))
                            .child(div().w(px(14.)).flex().items_center().justify_center().when(
                                checked,
                                |slot| {
                                    slot.child(Icon::Check.render(12.).text_color(rgb(p.accent)))
                                },
                            ))
                            .child(preset.label())
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.context_menu = None;
                                this.set_content_width(preset, cx);
                                cx.emit(DocumentEvent::ContentWidthChanged(preset));
                            })),
                    );
                }
                Some(panel)
            }
            Some(PreviewSubmenu::TocStyle) => {
                let mut panel = crate::components::context_menu_surface_with_preferences(
                    "document-context-toc-submenu",
                    theme,
                    132.,
                    cx,
                )
                .flex()
                .flex_col()
                .gap(px(2.))
                .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation());
                for style in DocumentTocStyle::ALL.iter().copied() {
                    let checked = current_toc_style == style;
                    let id_str = format!("document-toc-style-{style:?}").to_lowercase();
                    let debug_id = id_str.clone();
                    panel = panel.child(
                        div()
                            .id(SharedString::from(id_str))
                            .debug_selector(move || debug_id.clone())
                            .h(px(28.))
                            .px(px(8.))
                            .rounded(px(5.))
                            .flex()
                            .items_center()
                            .gap_2()
                            .text_size(px(12.))
                            .text_color(rgb(p.text))
                            .cursor_pointer()
                            .hover(|s| s.bg(rgb(p.surface_subtle)))
                            .child(div().w(px(14.)).flex().items_center().justify_center().when(
                                checked,
                                |slot| {
                                    slot.child(Icon::Check.render(12.).text_color(rgb(p.accent)))
                                },
                            ))
                            .child(style.label())
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.context_menu = None;
                                this.set_toc_style(style, cx);
                                cx.emit(DocumentEvent::TocStyleChanged(style));
                            })),
                    );
                }
                Some(panel)
            }
            None => None,
        };

        let copy_shortcut = if cfg!(target_os = "macos") {
            "⌘C"
        } else {
            "Ctrl+C"
        };
        let select_all_shortcut = if cfg!(target_os = "macos") {
            "⌘A"
        } else {
            "Ctrl+A"
        };

        let has_foldable = self.has_foldable_headings();
        let any_collapsed = !self.collapsed_headings.is_empty();
        let split_sync = self.split_sync_scroll;
        let menu = crate::components::context_menu_surface_with_preferences(
            "document-preview-context-menu",
            theme,
            168.,
            cx,
        )
        .flex()
        .flex_col()
        .gap(px(2.))
        .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(
            div()
                .id("document-context-copy")
                .h(px(30.))
                .px(px(10.))
                .rounded(px(6.))
                .flex()
                .items_center()
                .justify_between()
                .text_size(px(12.))
                .text_color(rgb(p.text))
                .cursor_pointer()
                .hover(|s| s.bg(rgb(p.surface_subtle)))
                .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                    if *hovered
                        && let Some((pos, Some(_))) = this.context_menu
                    {
                        this.context_menu = Some((pos, None));
                        cx.notify();
                    }
                }))
                .on_click(cx.listener(|this, _, _, cx| {
                    cx.stop_propagation();
                    this.context_menu = None;
                    this.copy_selection_or_all(cx);
                    cx.notify();
                }))
                .child("复制")
                .child(
                    div()
                        .text_size(px(11.))
                        .text_color(rgb(p.text_muted))
                        .child(copy_shortcut),
                ),
        )
        .child(
            div()
                .id("document-context-select-all")
                .h(px(30.))
                .px(px(10.))
                .rounded(px(6.))
                .flex()
                .items_center()
                .justify_between()
                .text_size(px(12.))
                .text_color(rgb(p.text))
                .cursor_pointer()
                .hover(|s| s.bg(rgb(p.surface_subtle)))
                .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                    if *hovered
                        && let Some((pos, Some(_))) = this.context_menu
                    {
                        this.context_menu = Some((pos, None));
                        cx.notify();
                    }
                }))
                .on_click(cx.listener(|this, _, _, cx| {
                    cx.stop_propagation();
                    this.context_menu = None;
                    this.select_all_blocks(cx);
                }))
                .child("全选")
                .child(
                    div()
                        .text_size(px(11.))
                        .text_color(rgb(p.text_muted))
                        .child(select_all_shortcut),
                ),
        )
        .when(has_foldable, |menu| {
            menu.child(crate::components::menu_separator(theme))
                .child(
                    div()
                        .id("document-context-collapse-all")
                        .debug_selector(|| "document-context-collapse-all".into())
                        .h(px(30.))
                        .px(px(10.))
                        .rounded(px(6.))
                        .flex()
                        .items_center()
                        .justify_between()
                        .text_size(px(12.))
                        .text_color(rgb(p.text))
                        .cursor_pointer()
                        .hover(move |s| s.bg(rgb(p.surface_subtle)))
                        .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                            if *hovered
                                && let Some((pos, Some(_))) = this.context_menu
                            {
                                this.context_menu = Some((pos, None));
                                cx.notify();
                            }
                        }))
                        .on_click(cx.listener(|this, _, _, cx| {
                            cx.stop_propagation();
                            this.context_menu = None;
                            this.collapse_all_headings(cx);
                        }))
                        .child("折叠全部"),
                )
                .child(
                    div()
                        .id("document-context-expand-all")
                        .debug_selector(|| "document-context-expand-all".into())
                        .h(px(30.))
                        .px(px(10.))
                        .rounded(px(6.))
                        .flex()
                        .items_center()
                        .justify_between()
                        .text_size(px(12.))
                        .text_color(rgb(if any_collapsed { p.text } else { p.text_muted }))
                        .when(any_collapsed, |row| {
                            row.cursor_pointer().hover(move |s| s.bg(rgb(p.surface_subtle)))
                        })
                        .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                            if *hovered
                                && let Some((pos, Some(_))) = this.context_menu
                            {
                                this.context_menu = Some((pos, None));
                                cx.notify();
                            }
                        }))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.context_menu = None;
                            if any_collapsed {
                                this.expand_all_headings(cx);
                            } else {
                                cx.notify();
                            }
                        }))
                        .child("展开全部"),
                )
        })
        .when_some(split_sync, |menu, enabled| {
            menu.child(crate::components::menu_separator(theme)).child(
                div()
                    .id("document-context-sync-scroll")
                    .debug_selector(|| "document-context-sync-scroll".into())
                    .h(px(30.))
                    .px(px(10.))
                    .rounded(px(6.))
                    .flex()
                    .items_center()
                    .justify_between()
                    .text_size(px(12.))
                    .text_color(rgb(p.text))
                    .cursor_pointer()
                    .hover(move |s| s.bg(rgb(p.surface_subtle)))
                    .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                        if *hovered
                            && let Some((pos, Some(_))) = this.context_menu
                        {
                            this.context_menu = Some((pos, None));
                            cx.notify();
                        }
                    }))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        let next = !enabled;
                        this.split_sync_scroll = Some(next);
                        this.context_menu = None;
                        cx.emit(DocumentEvent::SyncScrollToggled(next));
                        cx.notify();
                    }))
                    .child("同步滚动")
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(rgb(if enabled { p.accent } else { p.text_muted }))
                            .child(if enabled { "✓" } else { "" }),
                    ),
            )
        })
        .child(crate::components::menu_separator(theme))
        .child(
            div()
                .relative()
                .w_full()
                .child(width_row)
                .children(if width_open {
                    submenu.take().map(|panel| {
                        crate::components::menu_submenu_panel(
                            panel,
                            "preview-submenu:width",
                            cx.reduce_motion(),
                            submenu_mouse_down.clone(),
                        )
                    })
                } else {
                    None
                }),
        )
        .child(
            div()
                .relative()
                .w_full()
                .child(toc_row)
                .children(if toc_open {
                    submenu.take().map(|panel| {
                        crate::components::menu_submenu_panel(
                            panel,
                            "preview-submenu:toc",
                            cx.reduce_motion(),
                            submenu_mouse_down.clone(),
                        )
                    })
                } else {
                    None
                }),
        );

        let container = div()
            .on_mouse_down_out(cx.listener(move |this, event: &gpui::MouseDownEvent, _, cx| {
                if submenu_mouse_down
                    .get()
                    .is_some_and(|bounds| bounds.contains(&event.position))
                {
                    return;
                }
                if this.context_menu.take().is_some() {
                    cx.notify();
                }
            }))
            .child(menu);

        Some(
            gpui::deferred(
                gpui::anchored()
                    .position(position)
                    .snap_to_window_with_margin(px(8.))
                    .child(container),
            )
            .with_priority(60)
            .into_any_element(),
        )
    }
}
