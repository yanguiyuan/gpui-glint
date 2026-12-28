use super::*;

impl DocumentEditor {
    pub(super) fn popup(&self, id: u64, slash: bool, cx: &mut Context<Self>) -> gpui::Div {
        let theme = self.resolved_theme(cx);
        let p = theme.palette();
        if slash {
            let mut popup = div()
                .id(("document-popup", id as usize))
                .debug_selector(|| "document-block-popup".into())
                .w(px(230.))
                .max_h(px(460.))
                .overflow_y_scroll()
                .p(px(6.))
                .rounded(px(10.))
                .border_1()
                .border_color(rgb(theme.tokens().border_subtle))
                .bg(rgb(p.surface))
                .shadow_lg()
                .flex()
                .flex_col()
                .gap(px(2.))
                .on_scroll_wheel(|_, _, cx| cx.stop_propagation())
                .on_mouse_down(
                    gpui::MouseButton::Left,
                    cx.listener(|_, _, _, cx| cx.stop_propagation()),
                )
                .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                    this.menu = None;
                    this.block_menu_submenu = None;
                    this.close_commands(cx);
                    cx.notify();
                }));
            popup = popup.child(
                div()
                    .px_2()
                    .py_1()
                    .text_size(px(11.))
                    .text_color(rgb(theme.tokens().text_muted))
                    .child("插入块 · ↑↓ 选择 · Enter 确认"),
            );
            let commands = self.commands();
            if commands.is_empty() {
                popup = popup.child(div().p_2().child("没有匹配的块"));
            }
            for (index, command) in commands.into_iter().enumerate() {
                popup = popup.child(
                    div()
                        .id(("slash-command", index))
                        .debug_selector(move || format!("document-slash-command-{index}"))
                        .px_2()
                        .py_1()
                        .rounded(px(5.))
                        .bg(if index == self.slash_index {
                            rgba(0x007aff16)
                        } else {
                            rgba(0xffffff00)
                        })
                        .flex()
                        .items_center()
                        .gap_2()
                        .cursor_pointer()
                        .hover(move |s| s.bg(rgba(0x007aff16)))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.convert(id, command, cx);
                        }))
                        .child(command.icon().render(14.))
                        .child(command.label()),
                );
            }
            return div().child(popup);
        }

        let block_kind = self.index(id).map(|i| self.blocks[i].kind());
        let is_table = block_kind == Some(DocumentBlockKind::Table);
        let active_submenu = self.block_menu_submenu;
        let reduce_motion = cx.reduce_motion();
        let submenu_mouse_down: Rc<Cell<Option<gpui::Bounds<gpui::Pixels>>>> =
            Rc::new(Cell::new(None));
        let shortcut_mod = if cfg!(target_os = "macos") {
            "⌘"
        } else {
            "Ctrl+"
        };

        let mut submenu_panel: Option<gpui::AnyElement> = match active_submenu {
            Some(BlockMenuSubmenu::Paragraph) => {
                let mut panel = crate::components::context_menu_surface_with_preferences(
                    "document-block-submenu-paragraph-panel",
                    theme,
                    184.,
                    cx,
                )
                .flex()
                .flex_col()
                .gap(px(2.))
                .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation());

                for (level, label) in [
                    (1u8, "一级标题"),
                    (2, "二级标题"),
                    (3, "三级标题"),
                    (4, "四级标题"),
                    (5, "五级标题"),
                    (6, "六级标题"),
                ] {
                    let checked = block_kind == Some(DocumentBlockKind::Heading(level));
                    let item_id = format!("document-block-heading-{level}");
                    let debug_id = item_id.clone();
                    panel = panel.child(
                        crate::components::menu_check_item(
                            SharedString::from(item_id),
                            label,
                            Some(SharedString::from(format!("{shortcut_mod}{level}"))),
                            checked,
                            false,
                            theme,
                        )
                        .debug_selector(move || debug_id.clone())
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.convert_heading_level(id, level, cx);
                        })),
                    );
                }
                panel = panel
                    .child(crate::components::menu_separator(theme))
                    .child(
                        crate::components::menu_check_item(
                            "document-block-heading-0",
                            "段落",
                            Some(SharedString::from(format!("{shortcut_mod}0"))),
                            block_kind == Some(DocumentBlockKind::Paragraph),
                            false,
                            theme,
                        )
                        .debug_selector(|| "document-block-heading-0".into())
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.convert_heading_level(id, 0, cx);
                        })),
                    );
                Some(crate::components::menu_submenu_panel(
                    panel,
                    "document-block-submenu-paragraph-anim",
                    reduce_motion,
                    submenu_mouse_down.clone(),
                ))
            }
            Some(BlockMenuSubmenu::Convert) => {
                let mut panel = crate::components::context_menu_surface_with_preferences(
                    "document-block-submenu-convert-panel",
                    theme,
                    168.,
                    cx,
                )
                .flex()
                .flex_col()
                .gap(px(2.))
                .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation());

                for &command in Command::CORE_CONVERT {
                    let checked = match command {
                        Command::Quote => block_kind == Some(DocumentBlockKind::Quote),
                        Command::Bullet | Command::Ordered | Command::Task => {
                            block_kind == Some(DocumentBlockKind::List)
                        }
                        Command::Code => block_kind == Some(DocumentBlockKind::Code),
                        Command::Table => block_kind == Some(DocumentBlockKind::Table),
                        Command::Divider => block_kind == Some(DocumentBlockKind::Divider),
                        _ => false,
                    };
                    let item_id = format!("document-block-convert-{:?}", command).to_lowercase();
                    let debug_id = item_id.clone();
                    panel = panel.child(
                        crate::components::menu_check_item(
                            SharedString::from(item_id),
                            command.label(),
                            None,
                            checked,
                            false,
                            theme,
                        )
                        .debug_selector(move || debug_id.clone())
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.convert(id, command, cx);
                        })),
                    );
                }
                Some(crate::components::menu_submenu_panel(
                    panel,
                    "document-block-submenu-convert-anim",
                    reduce_motion,
                    submenu_mouse_down.clone(),
                ))
            }
            Some(BlockMenuSubmenu::Cards) => {
                let mut panel = crate::components::context_menu_surface_with_preferences(
                    "document-block-submenu-cards-panel",
                    theme,
                    176.,
                    cx,
                )
                .debug_selector(|| "document-block-submenu-cards-panel".into())
                .max_h(px(340.))
                .overflow_y_scroll()
                .flex()
                .flex_col()
                .gap(px(2.))
                .on_scroll_wheel(|_, _, cx| cx.stop_propagation())
                .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation());

                for &command in Command::CARD_CONVERT {
                    let item_id = format!("document-block-card-{:?}", command).to_lowercase();
                    let debug_id = item_id.clone();
                    panel = panel.child(
                        div()
                            .id(SharedString::from(item_id))
                            .debug_selector(move || debug_id.clone())
                            .h(px(28.))
                            .px(px(10.))
                            .rounded(px(6.))
                            .text_size(px(12.))
                            .text_color(rgb(p.text))
                            .flex()
                            .items_center()
                            .gap_2()
                            .cursor_pointer()
                            .hover(move |s| s.bg(rgb(p.surface_subtle)))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.convert(id, command, cx);
                            }))
                            .child(command.icon().render(13.))
                            .child(command.label()),
                    );
                }
                Some(crate::components::menu_submenu_panel(
                    panel,
                    "document-block-submenu-cards-anim",
                    reduce_motion,
                    submenu_mouse_down.clone(),
                ))
            }
            Some(BlockMenuSubmenu::Insert) => {
                let mut panel = crate::components::context_menu_surface_with_preferences(
                    "document-block-submenu-insert-panel",
                    theme,
                    164.,
                    cx,
                )
                .flex()
                .flex_col()
                .gap(px(2.))
                .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation());

                for &command in Command::QUICK_INSERT {
                    let item_id = format!("document-block-insert-{:?}", command).to_lowercase();
                    let debug_id = item_id.clone();
                    panel = panel.child(
                        div()
                            .id(SharedString::from(item_id))
                            .debug_selector(move || debug_id.clone())
                            .h(px(28.))
                            .px(px(10.))
                            .rounded(px(6.))
                            .text_size(px(12.))
                            .text_color(rgb(p.text))
                            .flex()
                            .items_center()
                            .gap_2()
                            .cursor_pointer()
                            .hover(move |s| s.bg(rgb(p.surface_subtle)))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.insert_block_command(id, command, cx);
                            }))
                            .child(command.icon().render(13.))
                            .child(command.label()),
                    );
                }
                Some(crate::components::menu_submenu_panel(
                    panel,
                    "document-block-submenu-insert-anim",
                    reduce_motion,
                    submenu_mouse_down.clone(),
                ))
            }
            Some(BlockMenuSubmenu::Table) if is_table => {
                let mut panel = crate::components::context_menu_surface_with_preferences(
                    "document-block-submenu-table-panel",
                    theme,
                    144.,
                    cx,
                )
                .flex()
                .flex_col()
                .gap(px(2.))
                .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation());

                for (action, label) in [("row", "新增行"), ("column", "新增列")] {
                    let item_id = format!("document-block-table-{action}");
                    let debug_id = item_id.clone();
                    panel = panel.child(
                        div()
                            .id(SharedString::from(item_id))
                            .debug_selector(move || debug_id.clone())
                            .h(px(28.))
                            .px(px(10.))
                            .rounded(px(6.))
                            .text_size(px(12.))
                            .text_color(rgb(p.text))
                            .flex()
                            .items_center()
                            .cursor_pointer()
                            .hover(move |s| s.bg(rgb(p.surface_subtle)))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.table_action(id, action, cx);
                                this.menu = None;
                                this.block_menu_submenu = None;
                            }))
                            .child(label),
                    );
                }
                panel = panel.child(crate::components::menu_separator(theme));
                for (action, label) in [("remove-row", "删除末行"), ("remove-column", "删除末列")] {
                    let item_id = format!("document-block-table-{action}");
                    let debug_id = item_id.clone();
                    panel = panel.child(
                        div()
                            .id(SharedString::from(item_id))
                            .debug_selector(move || debug_id.clone())
                            .h(px(28.))
                            .px(px(10.))
                            .rounded(px(6.))
                            .text_size(px(12.))
                            .text_color(rgb(theme.tokens().danger_hover))
                            .flex()
                            .items_center()
                            .cursor_pointer()
                            .hover(move |s| s.bg(rgb(p.surface_subtle)))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.table_action(id, action, cx);
                                this.menu = None;
                                this.block_menu_submenu = None;
                            }))
                            .child(label),
                    );
                }
                Some(crate::components::menu_submenu_panel(
                    panel,
                    "document-block-submenu-table-anim",
                    reduce_motion,
                    submenu_mouse_down.clone(),
                ))
            }
            _ => None,
        };

        let mut primary = crate::components::context_menu_surface_with_preferences(
            ("document-popup", id as usize),
            theme,
            208.,
            cx,
        )
        .debug_selector(|| "document-block-popup".into())
        .flex()
        .flex_col()
        .gap(px(2.))
        .on_scroll_wheel(|_, _, cx| cx.stop_propagation())
        .on_mouse_down(
            gpui::MouseButton::Left,
            cx.listener(|_, _, _, cx| cx.stop_propagation()),
        );

        for (action, label, icon) in [
            ("edit", "编辑块", Icon::Pencil),
            ("source", "编辑 Markdown 源码", Icon::Code),
            ("copy", "复制块", Icon::Copy),
            ("duplicate", "创建副本", Icon::Copy),
            ("up", "上移", Icon::ArrowUp),
            ("down", "下移", Icon::ChevronDown),
        ] {
            primary = primary.child(
                div()
                    .id(action)
                    .debug_selector(move || format!("document-block-action-{action}"))
                    .h(px(30.))
                    .px(px(10.))
                    .rounded(px(6.))
                    .text_size(px(12.))
                    .text_color(rgb(p.text))
                    .flex()
                    .items_center()
                    .gap_2()
                    .cursor_pointer()
                    .hover(move |s| s.bg(rgb(p.surface_subtle)))
                    .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                        if *hovered && this.block_menu_submenu.is_some() {
                            this.block_menu_submenu = None;
                            cx.notify();
                        }
                    }))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.block_menu_submenu = None;
                        this.block_action(id, action, cx);
                    }))
                    .child(icon.render(14.))
                    .child(label),
            );
        }

        primary = primary.child(crate::components::menu_separator(theme));

        let mut make_trigger_row =
            |trigger_id: &'static str, label: &'static str, icon: Icon, target: BlockMenuSubmenu| {
                let open = active_submenu == Some(target);
                let trigger = crate::components::menu_submenu_trigger(
                    trigger_id,
                    label,
                    Some(icon),
                    open,
                    theme,
                )
                .debug_selector(move || trigger_id.into())
                .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                    if *hovered && this.block_menu_submenu != Some(target) {
                        this.block_menu_submenu = Some(target);
                        cx.notify();
                    }
                }))
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.block_menu_submenu = if this.block_menu_submenu == Some(target) {
                        None
                    } else {
                        Some(target)
                    };
                    cx.notify();
                }));
                let row_submenu = if open { submenu_panel.take() } else { None };
                div()
                    .relative()
                    .w_full()
                    .child(trigger)
                    .children(row_submenu)
            };

        primary = primary
            .child(make_trigger_row(
                "document-block-submenu-paragraph",
                "段落",
                Icon::Text,
                BlockMenuSubmenu::Paragraph,
            ))
            .child(make_trigger_row(
                "document-block-submenu-convert",
                "转换为",
                Icon::Shuffle,
                BlockMenuSubmenu::Convert,
            ))
            .child(make_trigger_row(
                "document-block-submenu-cards",
                "扩展卡片",
                Icon::Puzzle,
                BlockMenuSubmenu::Cards,
            ))
            .child(make_trigger_row(
                "document-block-submenu-insert",
                "插入",
                Icon::Plus,
                BlockMenuSubmenu::Insert,
            ));

        if is_table {
            primary = primary.child(make_trigger_row(
                "document-block-submenu-table",
                "表格",
                Icon::Table,
                BlockMenuSubmenu::Table,
            ));
        }

        primary = primary
            .child(crate::components::menu_separator(theme))
            .child(
                div()
                    .id("delete")
                    .debug_selector(|| "document-block-action-delete".into())
                    .h(px(30.))
                    .px(px(10.))
                    .rounded(px(6.))
                    .text_size(px(12.))
                    .text_color(rgb(theme.tokens().danger_hover))
                    .flex()
                    .items_center()
                    .gap_2()
                    .cursor_pointer()
                    .hover(move |s| s.bg(rgb(p.surface_subtle)))
                    .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                        if *hovered && this.block_menu_submenu.is_some() {
                            this.block_menu_submenu = None;
                            cx.notify();
                        }
                    }))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.block_menu_submenu = None;
                        this.block_action(id, "delete", cx);
                    }))
                    .child(Icon::Trash.render(14.))
                    .child("删除块"),
            );

        div()
            .on_mouse_down_out(cx.listener(move |this, event: &gpui::MouseDownEvent, _, cx| {
                if submenu_mouse_down
                    .get()
                    .is_some_and(|bounds| bounds.contains(&event.position))
                {
                    return;
                }
                this.menu = None;
                this.block_menu_submenu = None;
                cx.notify();
            }))
            .child(primary)
    }
}
