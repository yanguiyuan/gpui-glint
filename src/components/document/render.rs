use super::*;

impl Render for DocumentEditor {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.file_preview_list.is_some() {
            return self.render_file_preview(cx);
        }
        stacker::maybe_grow(512 * 1024, 2 * 1024 * 1024, || {
            self.render_document(window, cx).into_any_element()
        })
    }
}

impl DocumentEditor {
    pub(super) fn render_file_preview(&mut self, cx: &mut Context<Self>) -> gpui::AnyElement {
        if self.applied_theme != self.theme {
            self.sync_child_themes(cx);
        }
        let list = self.file_preview_list.as_ref().unwrap().clone();
        let entity = cx.entity();
        let theme = self.resolved_theme(cx);
        let selected_blocks = self
            .ordered_selection()
            .and_then(|(start, end)| Some((self.index(start.block)?, self.index(end.block)?)));
        let mut toc_items = Vec::new();
        let mut first_heading = None;
        for (index, block) in self.blocks.iter().enumerate() {
            if let DocumentBlockKind::Heading(level) = block.kind() {
                if first_heading.is_none() {
                    first_heading = Some(block.id);
                }
                if let Some(rendered) = self.render_blocks.get(&block.id) {
                    toc_items.push((block.id, level, index, rendered.label.clone()));
                }
            }
        }
        let hidden_flags = self.hidden_block_flags();
        let visible_indices: Rc<Vec<usize>> = Rc::new(
            (0..self.blocks.len())
                .filter(|&i| !hidden_flags[i])
                .collect(),
        );
        if list.item_count() != visible_indices.len() {
            list.reset(visible_indices.len());
            list.clone().with_uniform_item_height(px(52.));
        }
        let has_headings = !toc_items.is_empty();
        let top_slot = list.logical_scroll_top().item_ix;
        let top_index = visible_indices
            .get(top_slot)
            .copied()
            .unwrap_or(self.blocks.len());
        let scrolled_heading = toc_items
            .iter()
            .rev()
            .find(|(_, _, idx, _)| *idx <= top_index)
            .map(|(hid, _, _, _)| *hid);
        let active_heading = self
            .reveal_block
            .filter(|id| toc_items.iter().any(|(hid, _, _, _)| hid == id))
            .or(scrolled_heading)
            .or(first_heading);
        let viewport = list.clone();
        let document = entity.clone();
        let row_indices = visible_indices.clone();
        let rows = gpui::list(list, move |slot, _, cx| {
            let Some(&index) = row_indices.get(slot) else {
                return div().into_any_element();
            };
            let total_rows = row_indices.len();
            entity.update(cx, |this, cx| {
                let block = this.render_blocks[&this.blocks[index].id].clone();
                this.ensure_block_view(&block, cx);
                div()
                    .w_full()
                    .pt(px(if slot == 0 { 8. } else { 12. }))
                    .when(slot + 1 == total_rows, |row| row.pb(px(8.)))
                    .child(this.render_block(&block, index, selected_blocks, cx))
                    .into_any_element()
            })
        })
        .size_full();
        let scroll_pane = div()
            .on_children_prepainted(move |_, _, cx| {
                let width = viewport.viewport_bounds().size.width;
                document.update(cx, |this, cx| {
                    if width > px(0.) && this.layout_width != width {
                        this.layout_width = width;
                        // GPUI clears unknown row heights on width changes. Seed them
                        // after layout so wheel travel still reflects the full file.
                        viewport.clone().with_uniform_item_height(px(52.));
                        let id = cx.entity_id();
                        cx.defer(move |cx| cx.notify(id));
                    }
                });
            })
            .id("glass-document-scroll-preview")
            .debug_selector(|| "glass-document-scroll-preview".into())
            .flex_1()
            .h_full()
            .min_w_0()
            .min_h_0()
            .text_size(px(14.))
            .line_height(px(24.))
            .text_color(rgb(theme.tokens().text))
            .child(rows);
        div()
            .relative()
            .size_full()
            .min_w_0()
            .min_h_0()
            .flex()
            .on_mouse_down(
                gpui::MouseButton::Right,
                cx.listener(|this, event: &gpui::MouseDownEvent, _, cx| {
                    this.context_menu = Some((event.position, None));
                    cx.stop_propagation();
                    cx.notify();
                }),
            )
            .when(
                self.toc_style == DocumentTocStyle::Classic && !self.toc_collapsed && has_headings,
                |row| row.child(self.render_classic_toc_panel(&toc_items, cx)),
            )
            .when(
                self.toc_style == DocumentTocStyle::Floating && self.toc_pinned && has_headings,
                |row| row.child(self.render_floating_toc_docked(&toc_items, active_heading, cx)),
            )
            .child(scroll_pane)
            .when(
                self.toc_style == DocumentTocStyle::Classic && self.toc_collapsed && has_headings,
                |row| row.child(self.render_classic_toc_expand_button(cx)),
            )
            .when(
                self.toc_style == DocumentTocStyle::Floating && !self.toc_pinned && has_headings,
                |row| row.child(self.render_floating_toc(&toc_items, active_heading, cx)),
            )
            .children(self.render_back_to_top(cx))
            .children(self.render_preview_context_menu(cx))
            .into_any_element()
    }

    #[inline(never)]
    pub(super) fn render_document(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let theme = self.resolved_theme(cx);
        // new() builds the initial child entities before the builder can set a
        // theme. Synchronize those existing views once, before their first paint.
        if self.applied_theme != self.theme {
            self.sync_child_themes(cx);
        }
        self.ensure_views(cx);
        if self.focus_root {
            window.focus(&self.focus, cx);
            self.focus_root = false;
        }
        if let Some(id) = self.pending_focus.take()
            && let Some(view) = self.views.get(&id)
        {
            if view.mode.1 {
                if let Some(cell) = self.pending_leaf.take()
                    && let Some(editor) = view.cell_editors.get(cell)
                {
                    window.focus(&editor.focus_handle(cx), cx);
                } else {
                    window.focus(&self.focus, cx);
                }
            } else {
                let leaf = self.pending_leaf.take().unwrap_or(0);
                let editor = view
                    .inline
                    .get(leaf)
                    .or_else(|| view.inline.first())
                    .unwrap_or(&view.source);
                window.focus(&editor.focus_handle(cx), cx);
            }
        }
        let mut toc = div()
            .w(px(185.))
            .flex_shrink_0()
            .overflow_hidden()
            .p_4()
            .flex()
            .flex_col()
            .gap_2()
            .text_size(px(11.))
            .text_color(rgb(theme.tokens().text_muted))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .mb_2()
                    .child(div().font_weight(FontWeight::SEMIBOLD).child("目录"))
                    .child(
                        div()
                            .id("document-collapse-toc")
                            .debug_selector(|| "document-collapse-toc".into())
                            .size(px(24.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(4.))
                            .text_size(px(16.))
                            .cursor_pointer()
                            .hover(move |s| s.bg(rgba(0x78788012)))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.toc_collapsed = true;
                                this.toc_anim_version = this.toc_anim_version.wrapping_add(1);
                                cx.notify();
                            }))
                            .child("«"),
                    ),
            );
        let paint_offset = self.scroll.offset();
        let document = cx.entity();
        let mut paper = div()
            .on_children_prepainted(move |_, _, cx| {
                document.update(cx, |this, cx| {
                    let width = this.scroll.bounds().size.width;
                    if this.layout_width != width {
                        this.layout_width = width;
                        this.layout_measure_passes = 2;
                    }
                    // Content height is only known after layout, so the tail
                    // follow lands here rather than in the sync call.
                    if this.tail_follow_pending {
                        this.tail_follow_pending = false;
                        this.scroll.scroll_to_bottom();
                    }
                    if this.layout_measure_passes > 0 {
                        this.layout_measure_passes -= 1;
                        let id = cx.entity_id();
                        cx.defer(move |cx| cx.notify(id));
                    } else if this.scroll.offset() != paint_offset {
                        let id = cx.entity_id();
                        cx.defer(move |cx| cx.notify(id));
                    }
                });
            })
            .id("document-paper")
            .debug_selector(|| "document-paper".into())
            .min_w_0()
            .when(!self.embedded_preview, |paper| {
                paper
                    .flex_1()
                    .w(px(0.))
                    .h_full()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .chain_scroll_y(&self.scroll)
                    .pt(px(if self.scrollable_preview { 8. } else { 32. }))
                    .pb(px(if self.scrollable_preview { 8. } else { 32. }))
            })
            .when(self.embedded_preview, |paper| {
                paper.w_full().flex_shrink_0()
            })
            .text_size(px(14.))
            .line_height(px(24.))
            .text_color(rgb(theme.tokens().text))
            .flex()
            .flex_col()
            .gap(px(12.))
            .bg(if self.embedded_preview || self.scrollable_preview {
                rgba(0x00000000)
            } else {
                rgb(theme.palette().surface)
            });
        if let Some(title) = &self.title {
            let mut heading = div()
                .w_full()
                .when_some(self.content_width.max_width(), |h, w| h.max_w(px(w)))
                .mx_auto()
                .when(!self.embedded_preview, |h| h.pl(px(54.)).pr_5())
                .mb_4()
                .h(px(48.))
                .flex_shrink_0()
                .font_weight(FontWeight::BOLD)
                .text_size(px(28.))
                .text_color(rgb(theme.palette().text));
            if self.preview || !self.title_editable {
                let title: SharedString = if title.is_empty() {
                    "未命名文档".into()
                } else {
                    title.clone()
                };
                heading = heading.child(self.highlighted_text(title, cx));
            } else {
                heading = heading.child(self.title_input.clone());
            }
            paper = paper.child(heading);
        }
        let blocks: Vec<_> = self
            .blocks
            .iter()
            .map(|block| self.render_blocks[&block.id].clone())
            .collect();
        let mut has_headings = false;
        let mut toc_items = Vec::new();
        let mut first_heading = None;
        let mut active_heading = None;
        let collect_toc = self.toc_style == DocumentTocStyle::Floating || !self.toc_collapsed;
        self.rendered_blocks.clear();
        let viewport = self.scroll.bounds();
        let offset = self.scroll.offset().y;
        let title_offset = usize::from(self.title.is_some());
        let can_clip = !self.embedded_preview
            && self.layout_measure_passes == 0
            && viewport.size.height > px(0.);
        let selected_blocks = self
            .ordered_selection()
            .and_then(|(start, end)| Some((self.index(start.block)?, self.index(end.block)?)));
        let hidden_flags = self.hidden_block_flags();
        let mut visible_slot = 0usize;
        for (index, block) in blocks.iter().enumerate() {
            let id = block.id;
            let kind = block.kind();
            let is_hidden = hidden_flags.get(index).copied().unwrap_or(false);
            let bounds = if is_hidden {
                None
            } else {
                self.scroll.bounds_for_item(visible_slot + title_offset)
            };
            if let DocumentBlockKind::Heading(level) = kind {
                has_headings = true;
                first_heading.get_or_insert(id);
                if bounds.is_some_and(|b| b.top() + offset <= viewport.top() + px(48.)) {
                    active_heading = Some(id);
                }
                if collect_toc {
                    toc_items.push((id, level, index, block.label.clone()));
                }
            }
            if is_hidden {
                continue;
            }
            visible_slot += 1;
            let nearby = bounds.is_none_or(|bounds| {
                bounds.bottom() + offset >= viewport.top() - px(500.)
                    && bounds.top() + offset <= viewport.bottom() + px(500.)
            });
            if can_clip
                && !nearby
                && self.active != Some(id)
                && self.menu != Some(id)
                && self.slash != Some(id)
                && self.reveal_block != Some(id)
            {
                // Preserve exact measured height and child order for scroll and TOC anchors.
                paper = paper.child(
                    div()
                        .id(("document-block", id as usize))
                        .w_full()
                        .h(bounds.unwrap().size.height)
                        .flex_shrink_0(),
                );
                continue;
            }
            if can_clip {
                self.ensure_block_view(block, cx);
            }
            paper = paper.child(self.render_block(block, index, selected_blocks, cx));
        }
        let active_heading = active_heading.or(first_heading);
        if self.toc_style == DocumentTocStyle::Classic && !self.toc_collapsed {
            let query = self.toc_filter.read(cx).value().trim().to_lowercase();
            let classic_items: Vec<_> = toc_items
                .iter()
                .filter(|(_, _, _, label)| query.is_empty() || label.to_lowercase().contains(&query))
                .cloned()
                .collect();
            let first_match = classic_items.first().map(|(id, _, idx, _)| (*id, *idx));
            toc = toc
                .child(self.render_toc_filter_input(first_match, cx))
                .child(
                    gpui::uniform_list(
                        "document-toc-items",
                        classic_items.len(),
                        cx.processor(move |this, range: Range<usize>, _, cx| {
                            range
                                .map(|item| {
                                    let (id, level, index, label) = &classic_items[item];
                                    let (id, level, index) = (*id, *level, *index);
                                    let collapsed = this.collapsed_headings.contains(&id);
                                    div()
                                        .id(("toc", id as usize))
                                        .w_full()
                                        .h(px(24.))
                                        .flex()
                                        .items_center()
                                        .gap(px(4.))
                                        .pl(px((level.saturating_sub(1) as f32) * 10.))
                                        .pr(px(4.))
                                        .overflow_hidden()
                                        .rounded(px(4.))
                                        .cursor_pointer()
                                        .hover(move |s| s.bg(rgba(0x78788010)))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.jump_to_toc_block(id, index, cx);
                                        }))
                                        .when(collapsed, |row| {
                                            row.child(div().text_size(px(10.)).child("▸"))
                                        })
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .truncate()
                                                .child(label.clone()),
                                        )
                                })
                                .collect::<Vec<_>>()
                        }),
                    )
                    .flex_1()
                    .min_h_0(),
                );
        }
        self.reveal_block = None;
        let last = self.blocks.last().map(|b| b.id).unwrap_or(0);
        paper = paper.when(!self.preview, |paper| {
            paper.child(
                div()
                    .id("append-document-block")
                    .when_some(self.content_width.max_width(), |el, w| el.max_w(px(w)))
                    .w_full()
                    .mx_auto()
                    .pl(px(54.))
                    .pr_5()
                    .py_3()
                    .text_color(rgb(theme.tokens().text_muted))
                    .text_size(px(12.))
                    .cursor_pointer()
                    .on_drop(cx.listener(|this, drag: &BlockDrag, _, cx| {
                        if !this.preview && drag.owner == cx.entity_id() {
                            this.move_block(drag.id, None, cx);
                        }
                    }))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if !this.preview {
                            this.insert_after(last, "", cx);
                        }
                    }))
                    .child("＋ 添加块"),
            )
        });
        if self.scrollable_preview {
            return div()
                .id("glass-document-scroll-preview")
                .debug_selector(|| "glass-document-scroll-preview".into())
                .size_full()
                .min_w_0()
                .min_h_0()
                .flex()
                .child(paper);
        }
        if self.embedded_preview {
            return div()
                .id("glass-document-preview")
                .debug_selector(|| "glass-document-preview".into())
                .w_full()
                .min_w_0()
                .flex()
                .flex_col()
                .flex_shrink_0()
                .child(paper);
        }
        div()
            .size_full()
            .min_w_0()
            .overflow_hidden()
            .when(self.rounded_corners, |root| root.rounded(px(12.)))
            .flex()
            .flex_col()
            .bg(if theme.is_dark() {
                rgba(0x00000000)
            } else {
                rgb(theme.palette().canvas)
            })
            .id("glass-document-editor")
            .key_context("GlassDocumentEditor")
            .track_focus(&self.focus)
            .capture_key_down(cx.listener(Self::selection_key))
            .on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(|this, event: &gpui::MouseDownEvent, _, cx| {
                    if !event.modifiers.shift {
                        this.clear_selection(cx);
                    }
                }),
            )
            .on_mouse_down(
                gpui::MouseButton::Right,
                cx.listener(|this, event: &gpui::MouseDownEvent, _, cx| {
                    this.context_menu = Some((event.position, None));
                    cx.stop_propagation();
                    cx.notify();
                }),
            )
            .on_mouse_move(cx.listener(Self::selection_move))
            .on_mouse_up(gpui::MouseButton::Left, cx.listener(Self::selection_up))
            .on_mouse_up_out(gpui::MouseButton::Left, cx.listener(Self::selection_up))
            .on_action(cx.listener(|this, _: &DocumentUndo, _, cx| this.undo(cx)))
            .on_action(cx.listener(|this, _: &DocumentRedo, _, cx| this.redo(cx)))
            .child(
                div()
                    .flex_1()
                    .h(px(0.))
                    .min_h_0()
                    .min_w_0()
                    .flex()
                    .relative()
                    .when(
                        self.toc_style == DocumentTocStyle::Classic
                            && !self.toc_collapsed
                            && has_headings,
                        |row| {
                            if self.toc_anim_version > 0 && !cx.reduce_motion() {
                                row.child(
                                    toc.with_animation(
                                        SharedString::from(format!(
                                            "document-toc-classic:{}",
                                            self.toc_anim_version
                                        )),
                                        Animation::new(Duration::from_millis(200))
                                            .with_easing(|delta| 1. - (1. - delta).powi(3)),
                                        |el, delta| {
                                            el.w(px(145. + 40. * delta))
                                                .ml(px(-10. * (1. - delta)))
                                                .opacity(0.35 + 0.65 * delta)
                                        },
                                    ),
                                )
                            } else {
                                row.child(toc)
                            }
                        },
                    )
                    .when(
                        self.toc_style == DocumentTocStyle::Floating
                            && self.toc_pinned
                            && has_headings,
                        |row| {
                            row.child(self.render_floating_toc_docked(
                                &toc_items,
                                active_heading,
                                cx,
                            ))
                        },
                    )
                    .child(paper)
                    .when(
                        self.toc_style == DocumentTocStyle::Classic
                            && self.toc_collapsed
                            && has_headings,
                        |row| {
                            row.child(
                                div()
                                    .id("document-expand-toc")
                                    .debug_selector(|| "document-expand-toc".into())
                                    .absolute()
                                    .top(px(8.))
                                    .left(px(8.))
                                    .px_2()
                                    .py_1()
                                    .rounded(px(5.))
                                    .bg(rgb(theme.palette().canvas))
                                    .text_size(px(11.))
                                    .text_color(rgb(theme.tokens().text_muted))
                                    .cursor_pointer()
                                    .hover(move |s| s.bg(rgba(0x78788012)))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.toc_collapsed = false;
                                        this.toc_anim_version =
                                            this.toc_anim_version.wrapping_add(1);
                                        cx.notify();
                                    }))
                                    .child("» 目录"),
                            )
                        },
                    )
                    .when(
                        self.toc_style == DocumentTocStyle::Floating
                            && !self.toc_pinned
                            && has_headings,
                        |row| row.child(self.render_floating_toc(&toc_items, active_heading, cx)),
                    )
                    .children(self.render_back_to_top(cx)),
            )
            .when(self.status_bar_visible, |editor| {
                let status = self
                    .status_message
                    .as_ref()
                    .filter(|msg| !msg.is_empty())
                    .cloned();
                editor.child(
                    div()
                        .h(px(28.))
                        .flex_shrink_0()
                        .px_4()
                        .flex()
                        .items_center()
                        .gap_2()
                        .text_size(px(10.))
                        .text_color(rgb(theme.tokens().text_muted))
                        .child(format!("{} 个块", self.blocks.len()))
                        .child(div().flex_1())
                        .when_some(status, |bar, message| {
                            bar.child(
                                div()
                                    .min_w_0()
                                    .max_w(px(300.))
                                    .text_ellipsis()
                                    .child(message),
                            )
                            .child("·")
                        })
                        .child(format!("{} 字符 · UTF-8 · Markdown", self.character_count)),
                )
            })
            .children(self.render_preview_context_menu(cx))
    }
}

