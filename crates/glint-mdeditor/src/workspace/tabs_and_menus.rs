use super::*;

impl MarkdownWorkspace {
    pub(super) fn sidebar_context_menu(&self, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        let state = self.sidebar_menu.as_ref()?;
        let path = state.path.clone();
        let is_workspace = path.starts_with(&self.root);
        let reveal_label = gpui_glint::desktop::reveal_in_file_manager_label();
        let open_path = path.clone();
        let pin_path = path.clone();
        let rename_path = path.clone();
        let copy_path = path.clone();
        let copy_file_path = path.clone();
        let send_path = path.clone();
        let reveal_path = path.clone();
        let remove_path = path.clone();
        let is_pinned = self.pinned.iter().any(|p| p == &path);
        let confirm_delete = state.confirm_delete;
        let can_send = self.send_to_agent.is_some();
        let weak_dismiss = cx.entity().downgrade();
        let mut menu = gpui_glint::components::ContextMenu::new(
            "markdown-sidebar-menu",
            state.position,
        )
        .width(196.)
        .theme(self.theme(cx))
        .priority(80)
        .debug_selector("markdown-sidebar-menu")
        .on_dismiss(move |_, cx| {
            let _ = weak_dismiss.update(cx, |this, cx| {
                this.sidebar_menu = None;
                cx.notify();
            });
        })
        .child(
            MenuItem::new("sidebar-menu-open", "打开")
                .icon(Icon::Text)
                .theme(self.theme(cx))
                .render()
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.sidebar_menu = None;
                    this.open_path(open_path.clone(), cx);
                })),
        )
        .child(
            MenuItem::new(
                "sidebar-menu-pin",
                if is_pinned {
                    "取消置顶"
                } else {
                    "置顶文档"
                },
            )
            .icon(Icon::Star)
            .theme(self.theme(cx))
            .render()
            .debug_selector(|| "sidebar-menu-pin".into())
            .on_click(cx.listener(move |this, _, _, cx| {
                this.sidebar_menu = None;
                this.toggle_pin(&pin_path, cx);
            })),
        );
        if is_workspace {
            menu = menu.child(
                MenuItem::new("sidebar-menu-rename", "重命名")
                    .icon(Icon::Pencil)
                    .theme(self.theme(cx))
                    .render()
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.sidebar_menu = None;
                        this.rename_document_at(rename_path.clone(), window, cx);
                    })),
            );
        }
        menu = menu
            .child(
                MenuItem::new("sidebar-menu-copy", "复制 Markdown")
                    .icon(Icon::Copy)
                    .theme(self.theme(cx))
                    .render()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.sidebar_menu = None;
                        this.copy_document_markdown(&copy_path, cx);
                    })),
            )
            .child(
                MenuItem::new("sidebar-menu-copy-path", "复制路径")
                    .icon(Icon::Copy)
                    .theme(self.theme(cx))
                    .render()
                    .debug_selector(|| "sidebar-menu-copy-path".into())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.sidebar_menu = None;
                        this.copy_document_path(&copy_file_path, cx);
                    })),
            );
        if can_send {
            menu = menu.child(
                MenuItem::new("sidebar-menu-send", "发给 Agent")
                    .icon(Icon::Sparkles)
                    .theme(self.theme(cx))
                    .render()
                    .debug_selector(|| "sidebar-menu-send-to-agent".into())
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.sidebar_menu = None;
                        this.send_path_to_agent(&send_path, window, cx);
                    })),
            );
        }
        menu = menu
            .child(menu_separator(self.theme(cx)))
            .child(
                MenuItem::new("sidebar-menu-reveal", reveal_label)
                    .icon(Icon::FolderOpen)
                    .theme(self.theme(cx))
                    .render()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.sidebar_menu = None;
                        cx.reveal_path(&reveal_path);
                        cx.notify();
                    })),
            )
            .child(menu_separator(self.theme(cx)))
            .child(if is_workspace {
                MenuItem::new(
                    "sidebar-menu-delete",
                    if confirm_delete {
                        "确认删除？"
                    } else {
                        "删除文档"
                    },
                )
                .icon(Icon::Trash)
                .theme(self.theme(cx))
                .render()
                .when(confirm_delete, |row| {
                    let p = self.theme(cx).palette();
                    row.bg(rgb(if self.theme(cx).is_dark() {
                        0x492b2d
                    } else {
                        0xffe9e7
                    }))
                    .text_color(rgb(p.text))
                })
                .debug_selector(|| "sidebar-menu-delete".into())
                .on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(menu) = this.sidebar_menu.as_mut()
                        && !menu.confirm_delete
                    {
                        menu.confirm_delete = true;
                        cx.notify();
                        return;
                    }
                    this.sidebar_menu = None;
                    this.delete_document(&remove_path, cx);
                }))
            } else {
                MenuItem::new("sidebar-menu-remove", "从列表移除")
                    .icon(Icon::Close)
                    .theme(self.theme(cx))
                    .render()
                    .debug_selector(|| "sidebar-menu-remove".into())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.sidebar_menu = None;
                        this.remove_from_recent(&remove_path, cx);
                    }))
            });
        Some(menu.render(cx))
    }

    pub(super) fn tab_context_menu(&self, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        let state = self.tab_menu.as_ref()?;
        let anchor_id = state.doc_id;
        let anchor_index = self.documents.iter().position(|d| d.id == anchor_id)?;
        let has_left = anchor_index > 0;
        let has_right = anchor_index + 1 < self.documents.len();
        let has_others = self.documents.len() > 1;
        let weak_dismiss = cx.entity().downgrade();
        let weak_action = cx.entity().downgrade();
        Some(
            gpui_glint::components::TabContextMenu::new("markdown-tab-menu", state.position)
                .theme(self.theme(cx))
                .availability(has_left, has_right, has_others)
                .debug_selector("markdown-tab-menu")
                .on_dismiss(move |_, cx| {
                    let _ = weak_dismiss.update(cx, |this, cx| {
                        this.tab_menu = None;
                        cx.notify();
                    });
                })
                .on_action(move |action, _, cx| {
                    let _ = weak_action.update(cx, |this, cx| {
                        this.tab_menu = None;
                        match action {
                            gpui_glint::components::TabContextAction::CloseCurrent => {
                                this.close_document(anchor_id, cx);
                            }
                            gpui_glint::components::TabContextAction::CloseLeft => {
                                this.close_documents_to_left(anchor_id, cx);
                            }
                            gpui_glint::components::TabContextAction::CloseRight => {
                                this.close_documents_to_right(anchor_id, cx);
                            }
                            gpui_glint::components::TabContextAction::CloseOthers => {
                                this.close_other_documents(anchor_id, cx);
                            }
                        }
                    });
                })
                .render(cx),
        )
    }

    pub(super) fn tabs_overflow_context_menu(&self, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        let pos = self.tabs_overflow_menu?;
        let weak_dismiss = cx.entity().downgrade();
        let mut menu = gpui_glint::components::ContextMenu::new(
            "markdown-tabs-overflow-menu",
            pos,
        )
        .width(224.)
        .max_height(320.)
        .theme(self.theme(cx))
        .priority(80)
        .debug_selector("markdown-tabs-overflow-menu")
        .on_dismiss(move |_, cx| {
            let _ = weak_dismiss.update(cx, |this, cx| {
                this.tabs_overflow_menu = None;
                cx.notify();
            });
        });
        for (idx, doc) in self.documents.iter().enumerate() {
            let doc_id = doc.id;
            let is_active = self.active == Some(doc_id);
            let title = storage::title(&doc.path);
            menu = menu.child(
                MenuItem::new(("tabs-overflow-item", doc_id), title)
                    .icon(if is_active {
                        Icon::CheckCircle
                    } else {
                        Icon::Text
                    })
                    .theme(self.theme(cx))
                    .render()
                    .debug_selector(move || format!("tabs-overflow-item:{idx}"))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.tabs_overflow_menu = None;
                        this.activate_document(doc_id, cx);
                    })),
            );
        }
        Some(menu.render(cx))
    }

    pub(super) fn animate_tabs_scroll_to(&mut self, target_x: f32, cx: &mut Context<Self>) {
        let max_x = f32::from(self.tabs_scroll.max_offset().x).max(0.);
        let target_x = target_x.clamp(-max_x, 0.);
        let start_x = f32::from(self.tabs_scroll.offset().x);
        if (target_x - start_x).abs() < 0.5 {
            self.tabs_scroll_anim = None;
            self.tabs_scroll.set_offset(gpui::point(px(target_x), px(0.)));
            cx.notify();
            return;
        }
        let duration = std::time::Duration::from_millis(180);
        let frame = std::time::Duration::from_millis(16);
        let started = std::time::Instant::now();
        self.tabs_scroll_anim = Some(cx.spawn(async move |weak, cx| {
            loop {
                cx.background_executor().timer(frame).await;
                let progress = (started.elapsed().as_secs_f32() / duration.as_secs_f32()).clamp(0., 1.);
                let eased = 1.0 - (1.0 - progress).powi(3);
                let next_x = start_x + (target_x - start_x) * eased;
                let keep_going = weak
                    .update(cx, |this, cx| {
                        let max_now = f32::from(this.tabs_scroll.max_offset().x).max(0.);
                        let clamped = next_x.clamp(-max_now, 0.);
                        this.tabs_scroll.set_offset(gpui::point(px(clamped), px(0.)));
                        if progress >= 1.0 {
                            this.tabs_scroll_anim = None;
                        }
                        cx.notify();
                        progress < 1.0
                    })
                    .unwrap_or(false);
                if !keep_going {
                    break;
                }
            }
        }));
    }

    pub(super) fn scroll_tabs_by_step(&mut self, direction: f32, cx: &mut Context<Self>) {
        let max_x = f32::from(self.tabs_scroll.max_offset().x).max(0.);
        if max_x <= 1.0 {
            return;
        }
        let viewport_w = f32::from(self.tabs_scroll.bounds().size.width).max(160.);
        let step = (viewport_w * 0.72).clamp(140., 420.);
        let cur_x = f32::from(self.tabs_scroll.offset().x);
        let mut target = (cur_x + direction * step).clamp(-max_x, 0.);
        if target > -28. {
            target = 0.;
        } else if target < -(max_x - 28.) {
            target = -max_x;
        }
        self.animate_tabs_scroll_to(target, cx);
    }

    pub(super) fn activate_document(&mut self, id: u64, cx: &mut Context<Self>) {
        if !self.documents.iter().any(|d| d.id == id) {
            return;
        }
        self.pending_reveal_tab.set(Some(id));
        if self.active == Some(id) {
            cx.notify();
            return;
        }
        self.active = Some(id);
        if self.doc_search_open {
            self.sync_doc_search(false, cx);
        }
        self.persist_session_async(cx);
        cx.notify();
    }

    pub(super) fn close_document(&mut self, id: u64, cx: &mut Context<Self>) {
        if !self.save(id) {
            cx.notify();
            return;
        }
        if let Some(index) = self.documents.iter().position(|d| d.id == id) {
            self.documents.remove(index);
            if self.active == Some(id) {
                self.active = self
                    .documents
                    .get(index.min(self.documents.len().saturating_sub(1)))
                    .map(|d| d.id);
            }
        }
        self.refresh_search(cx);
        self.persist_session(cx);
        cx.notify();
    }

    pub(super) fn close_documents(&mut self, ids: Vec<u64>, fallback_active: Option<u64>, cx: &mut Context<Self>) {
        if ids.is_empty() {
            return;
        }
        let mut closed_any = false;
        for id in ids {
            if !self.save(id) {
                continue;
            }
            if let Some(index) = self.documents.iter().position(|d| d.id == id) {
                self.documents.remove(index);
                closed_any = true;
            }
        }
        if let Some(active) = self.active
            && !self.documents.iter().any(|d| d.id == active)
        {
            self.active = fallback_active
                .filter(|id| self.documents.iter().any(|d| d.id == *id))
                .or_else(|| self.documents.last().map(|d| d.id));
        }
        if closed_any {
            if self.doc_search_open {
                self.sync_doc_search(false, cx);
            }
            self.refresh_search(cx);
            self.persist_session(cx);
        }
        cx.notify();
    }

    pub(super) fn close_documents_to_left(&mut self, anchor_id: u64, cx: &mut Context<Self>) {
        let Some(index) = self.documents.iter().position(|d| d.id == anchor_id) else {
            return;
        };
        let ids: Vec<u64> = self.documents[..index].iter().map(|d| d.id).collect();
        self.close_documents(ids, Some(anchor_id), cx);
    }

    pub(super) fn close_documents_to_right(&mut self, anchor_id: u64, cx: &mut Context<Self>) {
        let Some(index) = self.documents.iter().position(|d| d.id == anchor_id) else {
            return;
        };
        let ids: Vec<u64> = self.documents[index + 1..].iter().map(|d| d.id).collect();
        self.close_documents(ids, Some(anchor_id), cx);
    }

    pub(super) fn close_other_documents(&mut self, keep_id: u64, cx: &mut Context<Self>) {
        let ids: Vec<u64> = self
            .documents
            .iter()
            .filter(|d| d.id != keep_id)
            .map(|d| d.id)
            .collect();
        self.close_documents(ids, Some(keep_id), cx);
        if self.documents.iter().any(|d| d.id == keep_id) {
            self.active = Some(keep_id);
            self.persist_session_async(cx);
            cx.notify();
        }
    }
}
