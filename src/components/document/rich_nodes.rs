use super::*;

impl DocumentEditor {
    pub(super) fn render_nodes(&self, nodes: &[Node], cx: &mut Context<Self>) -> gpui::Div {
        self.render_nodes_in_list_item(nodes, false, cx)
    }

    pub(super) fn render_nodes_in_list_item(
        &self,
        nodes: &[Node],
        ordered_item: bool,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        // Debug builds have large GPUI element temporaries. Check before entering
        // the large recursive frame, even for ordinary multi-level skill lists.
        stacker::maybe_grow(512 * 1024, 2 * 1024 * 1024, || {
            self.render_nodes_inner(nodes, ordered_item, cx)
        })
    }

    #[inline(never)]
    pub(super) fn render_nodes_inner(
        &self,
        nodes: &[Node],
        ordered_item: bool,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let theme = self.resolved_theme(cx);
        let mut output = div().w_full().min_w_0().flex().flex_col().gap(px(10.));
        let mut index = 0;
        while let Some(node) = nodes.get(index) {
            if is_inline(node) {
                let start = index;
                while nodes.get(index).is_some_and(is_inline) {
                    index += 1;
                }
                output = output.child(div().w_full().child(self.rich(&nodes[start..index], cx)));
                continue;
            }
            index += 1;
            let element = match node {
                Node::Rule => div().h(px(1.)).my_3().bg(rgba(0x78788025)),
                Node::Element(tag, children) => match tag {
                    Tag::Heading { level, .. } => {
                        let heading_block_id = self.rendering_block;
                        let fold_info = heading_block_id.and_then(|block_id| {
                            let idx = self.index(block_id)?;
                            let child_count = self.heading_child_count(idx);
                            (child_count > 0).then_some((
                                block_id,
                                self.collapsed_headings.contains(&block_id),
                                child_count,
                            ))
                        });
                        let collapsed_state = fold_info.is_some_and(|(_, c, _)| c);
                        let (font_size, line_h): (f32, f32) = if collapsed_state {
                            match *level as u8 {
                                1 => (20., 28.),
                                2 => (16., 24.),
                                3 => (14.5, 22.),
                                _ => (14., 20.),
                            }
                        } else {
                            match *level as u8 {
                                1 => (28., 40.),
                                2 => (22., 32.),
                                3 => (18., 26.),
                                _ => (15., 24.),
                            }
                        };
                        let icon_top_offset = ((line_h - 22.) / 2.).max(0.);
                        let heading = div()
                            .when(!collapsed_state, |el| el.pt(px(8.)))
                            .line_height(px(line_h))
                            .text_size(px(font_size))
                            .font_weight(if collapsed_state {
                                FontWeight::SEMIBOLD
                            } else {
                                FontWeight::BOLD
                            });
                        let p = theme.palette();
                        let t = theme.tokens();
                        let is_row_hovered =
                            heading_block_id.is_some_and(|id| self.hovered == Some(id));
                        let heading_group: Option<SharedString> = heading_block_id
                            .map(|id| SharedString::from(format!("heading-row-{id}")));
                        let show_actions = !self.embedded_preview && heading_block_id.is_some();
                        let send_enabled = self.send_to_agent_enabled;
                        let action_bar = show_actions.then(|| {
                            let block_id = heading_block_id.unwrap();
                            let action_group = heading_group.clone().unwrap();
                            div()
                                .flex_shrink_0()
                                .mt(px(icon_top_offset))
                                .flex()
                                .items_center()
                                .gap(px(2.))
                                .opacity(if is_row_hovered { 1.0 } else { 0.0 })
                                .group_hover(action_group, |s| s.opacity(1.0))
                                .child(
                                    div()
                                        .id(("heading-copy-section", block_id as usize))
                                        .debug_selector(move || {
                                            format!("heading-copy-section-{block_id}")
                                        })
                                        .size(px(22.))
                                        .rounded(px(4.))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .text_color(rgb(p.text_muted))
                                        .cursor_pointer()
                                        .hover(move |s| {
                                            s.bg(rgb(p.surface_subtle)).text_color(rgb(p.text))
                                        })
                                        .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| {
                                            cx.stop_propagation();
                                        })
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            cx.stop_propagation();
                                            if let Some(idx) = this.index(block_id)
                                                && let Some((title, section)) =
                                                    this.section_markdown(idx)
                                            {
                                                cx.write_to_clipboard(
                                                    gpui::ClipboardItem::new_string(section),
                                                );
                                                cx.emit(DocumentEvent::SectionCopied(
                                                    title.into(),
                                                ));
                                            }
                                        }))
                                        .child(Icon::Copy.render(12.)),
                                )
                                .when(send_enabled, |bar| {
                                    bar.child(
                                        div()
                                            .id(("heading-send-agent", block_id as usize))
                                            .debug_selector(move || {
                                                format!("heading-send-agent-{block_id}")
                                            })
                                            .size(px(22.))
                                            .rounded(px(4.))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .text_color(rgb(p.text_muted))
                                            .cursor_pointer()
                                            .hover(move |s| {
                                                s.bg(rgb(p.accent_tint)).text_color(rgb(p.accent))
                                            })
                                            .on_mouse_down(
                                                gpui::MouseButton::Left,
                                                |_, _, cx| {
                                                    cx.stop_propagation();
                                                },
                                            )
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                cx.stop_propagation();
                                                if let Some(idx) = this.index(block_id)
                                                    && let Some((title, section)) =
                                                        this.section_markdown(idx)
                                                {
                                                    cx.emit(DocumentEvent::SendToAgent {
                                                        title: title.into(),
                                                        content: section.into(),
                                                    });
                                                }
                                            }))
                                            .child(Icon::Sparkles.render(12.)),
                                    )
                                })
                        });
                        if let Some((block_id, collapsed, child_count)) = fold_info {
                            let gutter_fold = !self.embedded_preview;
                            let row_group = heading_group.clone().unwrap();
                            let fold_group = row_group.clone();
                            let fold_btn = div()
                                .id(("heading-fold", block_id as usize))
                                .debug_selector(move || format!("heading-fold-{block_id}"))
                                .when(gutter_fold, |btn| {
                                    btn.absolute()
                                        .left(px(-26.))
                                        .top(px(8. + icon_top_offset))
                                })
                                .when(!gutter_fold, |btn| btn.mt(px(icon_top_offset)))
                                .size(px(22.))
                                .flex_shrink_0()
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded(px(4.))
                                .opacity(if collapsed || is_row_hovered {
                                    1.0
                                } else {
                                    0.0
                                })
                                .group_hover(fold_group, |s| s.opacity(1.0))
                                .text_color(rgb(p.text_muted))
                                .cursor_pointer()
                                .hover(move |s| {
                                    s.bg(rgb(if collapsed {
                                        p.surface
                                    } else {
                                        p.surface_subtle
                                    }))
                                    .text_color(rgb(p.text))
                                })
                                .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| {
                                    cx.stop_propagation();
                                })
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.toggle_heading_collapse(block_id, cx);
                                }))
                                .child(
                                    if collapsed {
                                        Icon::ChevronRight
                                    } else {
                                        Icon::ChevronDown
                                    }
                                    .render(14.),
                                );
                            div().w_full().min_w_0().child(
                                heading
                                    .id(("heading-row", block_id as usize))
                                    .group(row_group)
                                    .relative()
                                    .w_full()
                                    .min_w_0()
                                    .flex()
                                    .items_start()
                                    .gap_2()
                                    .when(collapsed, |row| {
                                        row.px_3()
                                            .py_2()
                                            .rounded(px(8.))
                                        .bg(rgb(p.surface_subtle))
                                        .border_1()
                                        .border_color(rgb(t.border_subtle))
                                        .cursor_pointer()
                                        .hover(move |s| {
                                            s.bg(rgb(p.accent_tint)).border_color(rgb(p.border))
                                        })
                                        .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| {
                                            cx.stop_propagation();
                                        })
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            cx.stop_propagation();
                                            this.toggle_heading_collapse(block_id, cx);
                                        }))
                                    })
                                    .child(fold_btn)
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .child(self.rich_leaf(children, !self.preview, cx)),
                                    )
                                    .when(collapsed, |row| {
                                        row.child(
                                            div()
                                                .id(("heading-fold-badge", block_id as usize))
                                                .mt(px(icon_top_offset))
                                                .flex_shrink_0()
                                                .px_2()
                                                .py_0p5()
                                                .rounded(px(999.))
                                                .bg(rgb(p.surface))
                                                .border_1()
                                                .border_color(rgb(t.border_subtle))
                                                .text_size(px(11.))
                                                .line_height(px(16.))
                                                .font_weight(FontWeight::NORMAL)
                                                .text_color(rgb(p.text_muted))
                                                .cursor_pointer()
                                                .hover(move |s| {
                                                    s.border_color(rgb(p.border))
                                                        .text_color(rgb(p.text))
                                                })
                                                .on_mouse_down(
                                                    gpui::MouseButton::Left,
                                                    |_, _, cx| {
                                                        cx.stop_propagation();
                                                    },
                                                )
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    cx.stop_propagation();
                                                    this.toggle_heading_collapse(block_id, cx);
                                                }))
                                                .child(format!("已折叠 {child_count} 项")),
                                        )
                                    })
                                    .children(action_bar),
                            )
                        } else if let Some(actions) = action_bar {
                            heading
                                .when_some(heading_group, |h, g| h.group(g))
                                .w_full()
                                .min_w_0()
                                .flex()
                                .items_start()
                                .gap_2()
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .child(self.rich_leaf(children, !self.preview, cx)),
                                )
                                .child(actions)
                        } else {
                            heading.child(self.rich_leaf(children, !self.preview, cx))
                        }
                    }
                    Tag::BlockQuote(_) => {
                        if let Some(callout) = self.cached_extract_callout(children) {
                            let (header, body_nodes, evidence) = callout.as_ref().clone();
                            self.render_callout_block(header, children, body_nodes, evidence, cx)
                        } else {
                            div()
                                .pl_4()
                                .py_3()
                                .pr_3()
                                .border_l_2()
                                .border_color(rgb(theme.tokens().border_strong))
                                .rounded_r(px(8.))
                                .bg(rgb(if theme.is_dark() {
                                    theme.palette().panel
                                } else {
                                    theme.palette().surface_subtle
                                }))
                                .child(if children.is_empty() && !self.preview {
                                    div().w_full().child(self.rich_leaf(children, true, cx))
                                } else {
                                    self.render_nodes(children, cx)
                                })
                        }
                    }
                    Tag::List(start) => {
                        let mut list = div().flex().flex_col().gap_1();
                        for (index, item) in children.iter().enumerate() {
                            let task = item_task(item);
                            let task_index = task.is_some().then(|| {
                                let i = self.task_cursor.get();
                                self.task_cursor.set(i + 1);
                                i
                            });
                            let content = if let Node::Element(Tag::Item, children) = item {
                                if children.is_empty() {
                                    div().w_full().child(self.rich_leaf(children, true, cx))
                                } else {
                                    self.render_nodes_in_list_item(children, start.is_some(), cx)
                                }
                            } else {
                                self.render_nodes(std::slice::from_ref(item), cx)
                            };
                            let marker = match (task, task_index) {
                                (Some(done), Some(task_index)) => {
                                    self.task_control(self.rendering_block, done, task_index, cx)
                                }
                                _ => match start {
                                    Some(s) => div()
                                        .child(format!("{}.", s + index as u64))
                                        .into_any_element(),
                                    None => div()
                                        .size(px(5.))
                                        .rounded_full()
                                        .bg(rgb(theme.palette().text))
                                        .into_any_element(),
                                },
                            };
                            list = list.child(
                                div()
                                    .flex()
                                    .items_start()
                                    .gap(px(6.))
                                    .child(
                                        div()
                                            .debug_selector(|| {
                                                if start.is_some() {
                                                    "list-number-marker".into()
                                                } else {
                                                    "list-bullet-marker".into()
                                                }
                                            })
                                            .w(px(20.))
                                            .h(px(24.))
                                            .flex_shrink_0()
                                            .flex()
                                            .items_center()
                                            .justify_start()
                                            .child(marker),
                                    )
                                    .child(
                                        div()
                                            .debug_selector(|| {
                                                if start.is_some() {
                                                    "list-number-content".into()
                                                } else {
                                                    "list-bullet-content".into()
                                                }
                                            })
                                            .flex_1()
                                            .w(px(0.))
                                            .min_w_0()
                                            .child(content),
                                    ),
                            );
                        }
                        // Unordered continuations beneath a numbered item share
                        // its marker column; Markdown nesting remains unchanged.
                        if ordered_item && start.is_none() {
                            list.ml(px(-26.))
                        } else {
                            list
                        }
                    }
                    Tag::Paragraph
                        if children.len() == 1
                            && matches!(&children[0], Node::DisplayMath(_))
                            && (self.preview
                                || self.active.is_none()
                                || self.active != self.rendering_block) =>
                    {
                        let Node::DisplayMath(expr) = &children[0] else {
                            unreachable!()
                        };
                        self.cached_math_block(expr, theme)
                    }
                    Tag::Paragraph
                        if children
                            .iter()
                            .any(|node| matches!(node, Node::Element(Tag::Image { .. }, _))) =>
                    {
                        self.render_nodes(children, cx)
                    }
                    Tag::Paragraph
                    | Tag::Item
                    | Tag::DefinitionListTitle
                    | Tag::DefinitionListDefinition => {
                        div().w_full().min_w_0().child(self.rich(children, cx))
                    }
                    Tag::Image {
                        dest_url, title, ..
                    } => div()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(
                            img(dest_url.to_string())
                                .max_w_full()
                                .max_h(px(360.))
                                .object_fit(gpui::ObjectFit::Contain),
                        )
                        .child(
                            div()
                                .text_size(px(11.))
                                .text_color(rgb(theme.tokens().text_muted))
                                .child(self.highlighted_text(
                                    if title.is_empty() {
                                    plain(children)
                                } else {
                                    title.to_string()
                                },
                                cx,
                                )),
                        ),
                    Tag::Table(alignment) => {
                        let text_rows = children
                            .iter()
                            .filter_map(|row| match row {
                                Node::Element(Tag::TableHead | Tag::TableRow, cells) => Some(
                                    cells
                                        .iter()
                                        .map(|cell| {
                                            let nodes = if let Node::Element(
                                                Tag::TableCell,
                                                nodes,
                                            ) = cell
                                            {
                                                nodes.as_slice()
                                            } else {
                                                std::slice::from_ref(cell)
                                            };
                                            plain(nodes)
                                        })
                                        .collect::<Vec<_>>(),
                                ),
                                _ => None,
                            })
                            .collect::<Vec<_>>();
                        let layouts = table_column_layouts(&text_rows);
                        let mut table = div()
                            .w_full()
                            .min_w_0()
                            .rounded(px(8.))
                            .border_1()
                            .border_color(rgb(theme.tokens().border_subtle))
                            .overflow_hidden();
                        for row in children {
                            if let Node::Element(row_tag, cells) = row {
                                let header = matches!(row_tag, Tag::TableHead);
                                let mut line = div().flex().bg(rgb(if header {
                                    theme.tokens().surface_hover
                                } else {
                                    theme.palette().surface
                                }));
                                for (col, cell) in cells.iter().enumerate() {
                                    let (width, flex_grow) =
                                        layouts.get(col).copied().unwrap_or((185., 1.));
                                    let mut item = div().min_w_0();
                                    item = if flex_grow > 0. {
                                        item.flex_grow(flex_grow)
                                            .flex_shrink_1()
                                            .flex_basis(gpui::relative(0.))
                                    } else {
                                        item.flex_grow_0().flex_shrink_1().flex_basis(px(width))
                                    };
                                    item = item
                                        .p_2()
                                        .border_r_1()
                                        .border_b_1()
                                        .border_color(rgb(theme.tokens().surface_muted))
                                        .text_size(px(12.));
                                    if header {
                                        item = item.font_weight(FontWeight::SEMIBOLD);
                                    }
                                    if alignment.get(col) == Some(&Alignment::Right) {
                                        item = item.text_right();
                                    }
                                    let nodes = if let Node::Element(Tag::TableCell, nodes) = cell {
                                        nodes.as_slice()
                                    } else {
                                        std::slice::from_ref(cell)
                                    };
                                    line = line.child(item.child(self.rich(nodes, cx)));
                                }
                                table = table.child(line);
                            }
                        }
                        table
                    }
                    #[cfg(feature = "mermaid")]
                    Tag::CodeBlock(CodeBlockKind::Fenced(info))
                        if info
                            .split_whitespace()
                            .next()
                            .is_some_and(|s| s.eq_ignore_ascii_case("mermaid")) =>
                    {
                        let source = plain(children);
                        let mut diagrams = self.embedded_mermaids.borrow_mut();
                        let diagram = diagrams
                            .entry(source.clone())
                            .or_insert_with(|| {
                                let diagram =
                                    cx.new(|_| crate::components::document::with_opt_theme(MermaidDiagram::new(source), self.theme));
                                cx.subscribe(&diagram, |_, _, event: &MermaidEvent, cx| {
                                    cx.emit(DocumentEvent::Mermaid(event.clone()));
                                })
                                .detach();
                                diagram
                            })
                            .clone();
                        match self.theme {
                            Some(t) => diagram.update(cx, |diagram, cx| diagram.set_theme(t, cx)),
                            None => diagram.update(cx, |diagram, cx| diagram.clear_theme(cx)),
                        }
                        div().child(diagram)
                    }
                    Tag::CodeBlock(CodeBlockKind::Fenced(info))
                        if info
                            .split_whitespace()
                            .next()
                            .is_some_and(|s| {
                                s.eq_ignore_ascii_case("metric")
                                    || s.eq_ignore_ascii_case("metrics")
                            }) =>
                    {
                        let source = plain(children);
                        let key = self.next_fenced_key();
                        let view = self
                            .embedded_metrics
                            .borrow_mut()
                            .entry(key)
                            .or_insert_with(|| {
                                let metric = cx.new(|_| crate::components::document::with_opt_theme(MetricGrid::new(&source), self.theme));
                                cx.subscribe(&metric, |this, _, event: &MetricEvent, cx| {
                                    let MetricEvent::InsertMarkdown(md) = event;
                                    this.emit_card_action(
                                        DocumentCardAction::InsertMarkdown(md.clone()),
                                        cx,
                                    );
                                })
                                .detach();
                                metric
                            })
                            .clone();
                        view.update(cx, |view, cx| {
                            view.set_source(&source, cx);
                            match self.theme {
                            Some(t) => view.set_theme(t, cx),
                            None => view.clear_theme(cx),
                        }
                        });
                        div().child(view)
                    }
                    Tag::CodeBlock(CodeBlockKind::Fenced(info))
                        if info
                            .split_whitespace()
                            .next()
                            .is_some_and(|s| s.eq_ignore_ascii_case("timeline")) =>
                    {
                        let source = plain(children);
                        let key = self.next_fenced_key();
                        let view = self
                            .embedded_timelines
                            .borrow_mut()
                            .entry(key)
                            .or_insert_with(|| {
                                cx.new(|_| crate::components::document::with_opt_theme(TimelineCard::new(&source), self.theme))
                            })
                            .clone();
                        view.update(cx, |view, cx| {
                            view.set_source(&source, cx);
                            match self.theme {
                            Some(t) => view.set_theme(t, cx),
                            None => view.clear_theme(cx),
                        }
                        });
                        div().child(view)
                    }
                    Tag::CodeBlock(CodeBlockKind::Fenced(info))
                        if info
                            .split_whitespace()
                            .next()
                            .is_some_and(|s| {
                                s.eq_ignore_ascii_case("chart")
                                    || s.eq_ignore_ascii_case("charts")
                            }) =>
                    {
                        let source = plain(children);
                        let key = self.next_fenced_key();
                        let view = self
                            .embedded_charts
                            .borrow_mut()
                            .entry(key)
                            .or_insert_with(|| {
                                let chart = cx.new(|_| crate::components::document::with_opt_theme(ChartCard::new(&source), self.theme));
                                cx.subscribe(&chart, |this, _, event: &ChartEvent, cx| {
                                    let ChartEvent::InsertMarkdown(md) = event;
                                    this.emit_card_action(
                                        DocumentCardAction::InsertMarkdown(md.clone()),
                                        cx,
                                    );
                                })
                                .detach();
                                chart
                            })
                            .clone();
                        view.update(cx, |view, cx| {
                            view.set_source(&source, cx);
                            match self.theme {
                            Some(t) => view.set_theme(t, cx),
                            None => view.clear_theme(cx),
                        }
                        });
                        div().child(view)
                    }
                    Tag::CodeBlock(CodeBlockKind::Fenced(info))
                        if info
                            .split_whitespace()
                            .next()
                            .and_then(ExtraCardKind::from_language)
                            .is_some() =>
                    {
                        let lang = info.split_whitespace().next().unwrap_or_default();
                        let kind = ExtraCardKind::from_language(lang).unwrap();
                        let source = plain(children);
                        let cache_key = self.next_fenced_key();
                        let needs_replace = self
                            .embedded_extras
                            .borrow()
                            .get(&cache_key)
                            .is_some_and(|card| card.kind() != kind);
                        if needs_replace {
                            self.embedded_extras.borrow_mut().remove(&cache_key);
                        }
                        let card = self
                            .embedded_extras
                            .borrow_mut()
                            .entry(cache_key)
                            .or_insert_with(|| match kind {
                                ExtraCardKind::Tabs => {
                                    ExtraCard::Tabs(cx.new(|_| crate::components::document::with_opt_theme(TabsCard::new(&source), self.theme)))
                                }
                                ExtraCardKind::FileTree => {
                                    let tree =
                                        cx.new(|_| crate::components::document::with_opt_theme(FileTreeCard::new(&source), self.theme));
                                    cx.subscribe(&tree, |_, _, event: &FileTreeEvent, cx| {
                                        let FileTreeEvent::OpenPath(path) = event;
                                        cx.emit(DocumentEvent::LinkActivated(path.clone()));
                                    })
                                    .detach();
                                    ExtraCard::FileTree(tree)
                                }
                                ExtraCardKind::Steps => {
                                    let steps =
                                        cx.new(|_| crate::components::document::with_opt_theme(StepsCard::new(&source), self.theme));
                                    cx.subscribe(&steps, |this, _, event: &StepsEvent, cx| {
                                        let StepsEvent::RunCommand(cmd) = event;
                                        this.emit_card_action(
                                            DocumentCardAction::RunCommand(cmd.clone()),
                                            cx,
                                        );
                                    })
                                    .detach();
                                    ExtraCard::Steps(steps)
                                }
                                ExtraCardKind::Kv => {
                                    ExtraCard::Kv(cx.new(|_| crate::components::document::with_opt_theme(KvCard::new(&source), self.theme)))
                                }
                                ExtraCardKind::Http => {
                                    let http = cx.new(|_| crate::components::document::with_opt_theme(HttpCard::new(&source), self.theme));
                                    cx.subscribe(&http, |this, _, event: &HttpEvent, cx| {
                                        let HttpEvent::OpenWorkbench { method, url, body } = event;
                                        this.emit_card_action(
                                            DocumentCardAction::OpenHttpRequest {
                                                method: method.clone(),
                                                url: url.clone(),
                                                body: body.clone(),
                                            },
                                            cx,
                                        );
                                    })
                                    .detach();
                                    ExtraCard::Http(http)
                                }
                                ExtraCardKind::Compare => {
                                    let compare =
                                        cx.new(|_| crate::components::document::with_opt_theme(CompareCard::new(&source), self.theme));
                                    cx.subscribe(&compare, |this, _, event: &CompareEvent, cx| {
                                        let CompareEvent::Adopt(name) = event;
                                        this.emit_card_action(
                                            DocumentCardAction::SubmitMessage(
                                                format!("我采纳「{name}」，请按该方案继续推进。")
                                                    .into(),
                                            ),
                                            cx,
                                        );
                                    })
                                    .detach();
                                    ExtraCard::Compare(compare)
                                }
                                ExtraCardKind::Review => {
                                    let review =
                                        cx.new(|_| crate::components::document::with_opt_theme(ReviewCard::new(&source), self.theme));
                                    cx.subscribe(&review, |this, _, event: &ReviewEvent, cx| {
                                        match event {
                                            ReviewEvent::OpenPath(path) => {
                                                cx.emit(DocumentEvent::LinkActivated(path.clone()));
                                            }
                                            ReviewEvent::Submit(md) => {
                                                this.emit_card_action(
                                                    DocumentCardAction::SubmitMessage(md.clone()),
                                                    cx,
                                                );
                                            }
                                        }
                                    })
                                    .detach();
                                    ExtraCard::Review(review)
                                }
                                ExtraCardKind::Heatmap => ExtraCard::Heatmap(
                                    cx.new(|_| crate::components::document::with_opt_theme(HeatmapCard::new(&source), self.theme)),
                                ),
                                ExtraCardKind::Funnel => ExtraCard::Funnel(
                                    cx.new(|_| crate::components::document::with_opt_theme(FunnelCard::new(&source), self.theme)),
                                ),
                                ExtraCardKind::Log => {
                                    let log = cx.new(|_| crate::components::document::with_opt_theme(LogCard::new(&source), self.theme));
                                    cx.subscribe(&log, |_, _, event: &LogEvent, cx| {
                                        let LogEvent::OpenPath(path) = event;
                                        cx.emit(DocumentEvent::LinkActivated(path.clone()));
                                    })
                                    .detach();
                                    ExtraCard::Log(log)
                                }
                                ExtraCardKind::Schema => ExtraCard::Schema(
                                    cx.new(|_| crate::components::document::with_opt_theme(SchemaCard::new(&source), self.theme)),
                                ),
                                ExtraCardKind::Calc => ExtraCard::Calc(
                                    cx.new(|_| crate::components::document::with_opt_theme(CalcCard::new(&source), self.theme)),
                                ),
                                ExtraCardKind::Form => {
                                    let form = cx.new(|_| crate::components::document::with_opt_theme(FormCard::new(&source), self.theme));
                                    cx.subscribe(&form, |this, _, event: &FormEvent, cx| {
                                        let FormEvent::Submit(md) = event;
                                        this.emit_card_action(
                                            DocumentCardAction::SubmitMessage(md.clone()),
                                            cx,
                                        );
                                    })
                                    .detach();
                                    ExtraCard::Form(form)
                                }
                                ExtraCardKind::Kanban => ExtraCard::Kanban(
                                    cx.new(|_| crate::components::document::with_opt_theme(KanbanCard::new(&source), self.theme)),
                                ),
                                ExtraCardKind::BeforeAfter => ExtraCard::BeforeAfter(
                                    cx.new(|_| crate::components::document::with_opt_theme(BeforeAfterCard::new(&source), self.theme)),
                                ),
                            })
                            .clone_handle();
                        card.set_source(&source, cx);
                        match self.theme {
                            Some(t) => card.set_theme(t, cx),
                            None => card.clear_theme(cx),
                        }
                        div().child(card.into_any_element())
                    }
                    Tag::CodeBlock(kind) => {
                        let language = match kind {
                            CodeBlockKind::Fenced(info) => info
                                .split_whitespace()
                                .next()
                                .filter(|s| !s.is_empty())
                                .unwrap_or("text"),
                            CodeBlockKind::Indented => "text",
                        };
                        let raw = plain(children);
                        let source = raw
                            .strip_suffix("\r\n")
                            .or_else(|| raw.strip_suffix('\n'))
                            .unwrap_or(&raw)
                            .to_owned();
                        let key = self.next_fenced_key();
                        let card = self
                            .embedded_codes
                            .borrow_mut()
                            .entry(key)
                            .or_insert_with(|| {
                                cx.new(|cx| {
                                    crate::components::document::with_opt_theme(
                                        CodeCard::new(cx, language.to_owned(), source.clone())
                                            .read_only(true),
                                        self.theme,
                                    )
                                })
                            })
                            .clone();
                        card.update(cx, |card, cx| {
                            card.set_language(language.to_owned(), cx);
                            card.reload_content(source, cx);
                            match self.theme {
                            Some(t) => card.set_theme(t, cx),
                            None => card.clear_theme(cx),
                        }
                        });
                        div().child(card)
                    }
                    Tag::FootnoteDefinition(label) => div()
                        .text_size(px(12.))
                        .child(self.highlighted_text(format!("[{label}] {}", plain(children)), cx)),
                    Tag::MetadataBlock(_) => {
                        let raw = plain(children);
                        let p = theme.palette();
                        let t = theme.tokens();
                        let mut rows: Vec<(String, String)> = Vec::new();
                        for line in raw.lines() {
                            let trimmed = line.trim();
                            if trimmed.is_empty() {
                                continue;
                            }
                            if !line.starts_with(char::is_whitespace)
                                && let Some((k, v)) = line.split_once(':')
                            {
                                let key = k.trim();
                                if !key.is_empty() {
                                    rows.push((key.to_owned(), v.trim().to_owned()));
                                    continue;
                                }
                            }
                            if let Some((_, last_val)) = rows.last_mut() {
                                if !last_val.is_empty() {
                                    last_val.push('\n');
                                }
                                last_val.push_str(trimmed);
                            } else {
                                rows.push((String::new(), trimmed.to_owned()));
                            }
                        }
                        let mut card = div()
                            .w_full()
                            .min_w_0()
                            .px_3()
                            .py_2p5()
                            .rounded(px(8.))
                            .border_1()
                            .border_color(rgb(t.border_subtle))
                            .bg(rgb(p.surface_subtle))
                            .flex()
                            .flex_col()
                            .gap(px(6.))
                            .child(
                                div()
                                    .text_size(px(11.))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(rgb(p.text_muted))
                                    .child("文档属性"),
                            );
                        if rows.is_empty() {
                            card = card.child(
                                div()
                                    .text_size(px(12.))
                                    .line_height(px(18.))
                                    .font_family(crate::code_font::family())
                                    .text_color(rgb(p.text_muted))
                                    .child(raw.trim().to_owned()),
                            );
                        } else {
                            for (key, value) in rows {
                                card = card.child(
                                    div()
                                        .w_full()
                                        .min_w_0()
                                        .flex()
                                        .items_start()
                                        .gap_3()
                                        .text_size(px(12.))
                                        .line_height(px(20.))
                                        .when(!key.is_empty(), |row| {
                                            row.child(
                                                div()
                                                    .w(px(136.))
                                                    .flex_shrink_0()
                                                    .font_family(crate::code_font::family())
                                                    .text_color(rgb(p.text_muted))
                                                    .child(self.highlighted_text(key, cx)),
                                            )
                                        })
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .text_color(rgb(p.text))
                                                .child(self.highlighted_text(value, cx)),
                                        ),
                                );
                            }
                        }
                        card
                    }
                    _ => self.render_nodes(children, cx),
                },
                Node::DisplayMath(expr)
                    if self.preview
                        || self.active.is_none()
                        || self.active != self.rendering_block =>
                {
                    self.cached_math_block(expr, theme)
                }
                _ => div().child(self.rich(std::slice::from_ref(node), cx)),
            };
            output = output.child(element);
        }
        output
    }
}
