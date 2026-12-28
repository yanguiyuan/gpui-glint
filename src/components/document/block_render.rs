use super::*;

impl DocumentEditor {
    pub(super) fn render_block(
        &mut self,
        block: &RenderBlock,
        index: usize,
        selected_blocks: Option<(usize, usize)>,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let id = block.id;
        let kind = block.kind();
        let active = self.active == Some(id) && !self.preview;
        let theme = self.resolved_theme(cx);
        if self.block_needs_view(block) {
            self.ensure_block_view(block, cx);
        }
        if self.file_preview_list.is_none() {
            self.rendered_blocks.insert(id);
        }
        let mut content = div()
            .flex_1()
            .min_w_0()
            .max_w_full()
            .w(px(0.))
            .flex()
            .flex_col();
        if kind == DocumentBlockKind::Code && self.source_mode != Some(id) {
            self.views[&id]
                .source
                .update(cx, |editor, cx| editor.set_read_only(self.preview, cx));
            let (language, source) = block.code.as_ref().expect("cached code block").clone();
            let is_metric = language.eq_ignore_ascii_case("metric")
                || language.eq_ignore_ascii_case("metrics");
            let is_timeline = language.eq_ignore_ascii_case("timeline");
            let is_chart = language.eq_ignore_ascii_case("chart")
                || language.eq_ignore_ascii_case("charts");
            let extra_kind = ExtraCardKind::from_language(&language);
            #[cfg(feature = "mermaid")]
            let is_mermaid = language.eq_ignore_ascii_case("mermaid");
            #[cfg(not(feature = "mermaid"))]
            let is_mermaid = false;

            if let Some(ekind) = extra_kind {
                let source_editor = self.views[&id].source.clone();
                let view = self.views.get_mut(&id).unwrap();
                #[cfg(feature = "mermaid")]
                {
                    view.mermaid = None;
                }
                view.metric = None;
                view.timeline = None;
                view.chart = None;
                if view.extra.as_ref().is_some_and(|e| e.kind() != ekind) {
                    view.extra = None;
                }
                let card = view
                    .extra
                    .get_or_insert_with(|| match ekind {
                        ExtraCardKind::Tabs => ExtraCard::Tabs(cx.new(|_| {
                            crate::components::document::with_opt_theme(TabsCard::new(source.clone()), self.theme)
                                .source_editor(source_editor)
                        })),
                        ExtraCardKind::FileTree => {
                            let tree = cx.new(|_| {
                                crate::components::document::with_opt_theme(FileTreeCard::new(source.clone()), self.theme)
                                    .source_editor(source_editor)
                            });
                            cx.subscribe(&tree, |_, _, event: &FileTreeEvent, cx| {
                                let FileTreeEvent::OpenPath(path) = event;
                                cx.emit(DocumentEvent::LinkActivated(path.clone()));
                            })
                            .detach();
                            ExtraCard::FileTree(tree)
                        }
                        ExtraCardKind::Steps => {
                            let steps = cx.new(|_| {
                                crate::components::document::with_opt_theme(StepsCard::new(source.clone()), self.theme)
                                    .source_editor(source_editor)
                            });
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
                        ExtraCardKind::Kv => ExtraCard::Kv(cx.new(|_| {
                            crate::components::document::with_opt_theme(KvCard::new(source.clone()), self.theme)
                                .source_editor(source_editor)
                        })),
                        ExtraCardKind::Http => {
                            let http = cx.new(|_| {
                                crate::components::document::with_opt_theme(HttpCard::new(source.clone()), self.theme)
                                    .source_editor(source_editor)
                            });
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
                            let compare = cx.new(|_| {
                                crate::components::document::with_opt_theme(CompareCard::new(source.clone()), self.theme)
                                    .source_editor(source_editor)
                            });
                            cx.subscribe(&compare, |this, _, event: &CompareEvent, cx| {
                                let CompareEvent::Adopt(name) = event;
                                this.emit_card_action(
                                    DocumentCardAction::SubmitMessage(
                                        format!("我采纳「{name}」，请按该方案继续推进。").into(),
                                    ),
                                    cx,
                                );
                            })
                            .detach();
                            ExtraCard::Compare(compare)
                        }
                        ExtraCardKind::Review => {
                            let review = cx.new(|_| {
                                crate::components::document::with_opt_theme(ReviewCard::new(source.clone()), self.theme)
                                    .source_editor(source_editor)
                            });
                            cx.subscribe(&review, |this, _, event: &ReviewEvent, cx| match event {
                                ReviewEvent::OpenPath(path) => {
                                    cx.emit(DocumentEvent::LinkActivated(path.clone()));
                                }
                                ReviewEvent::Submit(md) => {
                                    this.emit_card_action(
                                        DocumentCardAction::SubmitMessage(md.clone()),
                                        cx,
                                    );
                                }
                            })
                            .detach();
                            ExtraCard::Review(review)
                        }
                        ExtraCardKind::Heatmap => ExtraCard::Heatmap(cx.new(|_| {
                            crate::components::document::with_opt_theme(HeatmapCard::new(source.clone()), self.theme)
                                .source_editor(source_editor)
                        })),
                        ExtraCardKind::Funnel => ExtraCard::Funnel(cx.new(|_| {
                            crate::components::document::with_opt_theme(FunnelCard::new(source.clone()), self.theme)
                                .source_editor(source_editor)
                        })),
                        ExtraCardKind::Log => {
                            let log = cx.new(|_| {
                                crate::components::document::with_opt_theme(LogCard::new(source.clone()), self.theme)
                                    .source_editor(source_editor)
                            });
                            cx.subscribe(&log, |_, _, event: &LogEvent, cx| {
                                let LogEvent::OpenPath(path) = event;
                                cx.emit(DocumentEvent::LinkActivated(path.clone()));
                            })
                            .detach();
                            ExtraCard::Log(log)
                        }
                        ExtraCardKind::Schema => ExtraCard::Schema(cx.new(|_| {
                            crate::components::document::with_opt_theme(SchemaCard::new(source.clone()), self.theme)
                                .source_editor(source_editor)
                        })),
                        ExtraCardKind::Calc => ExtraCard::Calc(cx.new(|_| {
                            crate::components::document::with_opt_theme(CalcCard::new(source.clone()), self.theme)
                                .source_editor(source_editor)
                        })),
                        ExtraCardKind::Form => {
                            let form = cx.new(|_| {
                                crate::components::document::with_opt_theme(FormCard::new(source.clone()), self.theme)
                                    .source_editor(source_editor)
                            });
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
                        ExtraCardKind::Kanban => ExtraCard::Kanban(cx.new(|_| {
                            crate::components::document::with_opt_theme(KanbanCard::new(source.clone()), self.theme)
                                .source_editor(source_editor)
                        })),
                        ExtraCardKind::BeforeAfter => ExtraCard::BeforeAfter(cx.new(|_| {
                            crate::components::document::with_opt_theme(BeforeAfterCard::new(source.clone()), self.theme)
                                .source_editor(source_editor)
                        })),
                    })
                    .clone_handle();
                card.set_source(&source, cx);
                match self.theme {
                    Some(t) => card.set_theme(t, cx),
                    None => card.clear_theme(cx),
                }
                content = content.child(card.into_any_element());
            } else if is_metric {
                let source_editor = self.views[&id].source.clone();
                let view = self.views.get_mut(&id).unwrap();
                #[cfg(feature = "mermaid")]
                {
                    view.mermaid = None;
                }
                view.timeline = None;
                view.chart = None;
                view.extra = None;
                let metric = view
                    .metric
                    .get_or_insert_with(|| {
                        let metric = cx.new(|_| {
                            crate::components::document::with_opt_theme(MetricGrid::new(source.clone()), self.theme)
                                .source_editor(source_editor)
                        });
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
                metric.update(cx, |metric, cx| {
                    metric.set_source(&source, cx);
                    match self.theme {
                        Some(t) => metric.set_theme(t, cx),
                        None => metric.clear_theme(cx),
                    }
                });
                content = content.child(metric);
            } else if is_timeline {
                let source_editor = self.views[&id].source.clone();
                let view = self.views.get_mut(&id).unwrap();
                #[cfg(feature = "mermaid")]
                {
                    view.mermaid = None;
                }
                view.metric = None;
                view.chart = None;
                view.extra = None;
                let timeline = view
                    .timeline
                    .get_or_insert_with(|| {
                        cx.new(|_| {
                            crate::components::document::with_opt_theme(TimelineCard::new(source.clone()), self.theme)
                                .source_editor(source_editor)
                        })
                    })
                    .clone();
                timeline.update(cx, |timeline, cx| {
                    timeline.set_source(&source, cx);
                    match self.theme {
                        Some(t) => timeline.set_theme(t, cx),
                        None => timeline.clear_theme(cx),
                    }
                });
                content = content.child(timeline);
            } else if is_chart {
                let source_editor = self.views[&id].source.clone();
                let view = self.views.get_mut(&id).unwrap();
                #[cfg(feature = "mermaid")]
                {
                    view.mermaid = None;
                }
                view.metric = None;
                view.timeline = None;
                view.extra = None;
                let chart = view
                    .chart
                    .get_or_insert_with(|| {
                        let chart = cx.new(|_| {
                            crate::components::document::with_opt_theme(ChartCard::new(source.clone()), self.theme)
                                .source_editor(source_editor)
                        });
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
                chart.update(cx, |chart, cx| {
                    chart.set_source(&source, cx);
                    match self.theme {
                        Some(t) => chart.set_theme(t, cx),
                        None => chart.clear_theme(cx),
                    }
                });
                content = content.child(chart);
            } else if is_mermaid {
                #[cfg(feature = "mermaid")]
                {
                    let source_editor = self.views[&id].source.clone();
                    let view = self.views.get_mut(&id).unwrap();
                    view.metric = None;
                    view.timeline = None;
                    view.chart = None;
                    view.extra = None;
                    let diagram = view
                        .mermaid
                        .get_or_insert_with(|| {
                            let diagram = cx.new(|_| {
                                crate::components::document::with_opt_theme(MermaidDiagram::new(source.clone()), self.theme)
                                    .source_editor(source_editor)
                            });
                            cx.subscribe(&diagram, |_, _, event: &MermaidEvent, cx| {
                                cx.emit(DocumentEvent::Mermaid(event.clone()));
                            })
                            .detach();
                            diagram
                        })
                        .clone();
                    diagram.update(cx, |diagram, cx| {
                        diagram.set_source(source, cx);
                        match self.theme {
                        Some(t) => diagram.set_theme(t, cx),
                        None => diagram.clear_theme(cx),
                    }
                    });
                    content = content.child(diagram);
                }
            } else {
                let view = self.views.get_mut(&id).unwrap();
                #[cfg(feature = "mermaid")]
                {
                    view.mermaid = None;
                }
                view.metric = None;
                view.timeline = None;
                view.chart = None;
                view.extra = None;
                content = content.child(self.views[&id].source.clone());
            }
        } else if kind == DocumentBlockKind::Table && self.source_mode != Some(id) {
            if let Some(table) = &self.views[&id].table {
                content = content.child(table.clone());
            }
            for editor in &self.views[&id].cell_editors {
                editor.update(cx, |editor, cx| {
                    editor.set_read_only(self.preview, cx);
                    editor.set_preview_links(self.preview && self.preview_links, cx);
                });
            }
        } else if self.source_mode == Some(id) && active {
            content = content.child(self.views[&id].source.clone());
        } else {
            self.rendering_block = Some(id);
            self.leaf_cursor.set(0);
            self.fenced_cursor.set(0);
            self.task_cursor.set(0);
            let editing_paragraph_shortcut = self.active == Some(id)
                && !self.preview
                && self.views[&id].block_kind == DocumentBlockKind::Paragraph
                && self.views[&id].inline.len() == 1
                && kind != DocumentBlockKind::Paragraph;
            if block.markdown.is_empty() || editing_paragraph_shortcut {
                content = content.child(self.views[&id].inline[0].clone());
            } else {
                content = content.child(self.render_nodes(&block.nodes, cx));
            }
            self.rendering_block = None;
        }
        let heading_level = match kind {
            DocumentBlockKind::Heading(level) => Some(level),
            _ => None,
        };
        let handle_label: SharedString = heading_level
            .map(|level| format!("H{level}").into())
            .unwrap_or_else(|| "⠿".into());
        let mut handle = div()
            .id(("block-handle", id as usize))
            .w(px(26.))
            .h(px(26.))
            .flex_shrink_0()
            .rounded(px(5.))
            .text_color(rgb(theme.tokens().text_muted))
            .text_center()
            .opacity(
                if !self.preview
                    && (self.hovered == Some(id)
                        || (heading_level.is_none() && (active || self.menu == Some(id))))
                {
                    1.
                } else {
                    0.
                },
            )
            .cursor_move()
            .hover(move |s| s.bg(rgba(0x78788018)))
            .on_click(cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                if this.preview {
                    return;
                }
                this.menu = if this.menu == Some(id) {
                    None
                } else {
                    Some(id)
                };
                this.block_menu_submenu = None;
                this.slash = None;
                cx.notify();
            }))
            .child(handle_label);
        if heading_level.is_some() {
            let has_fold = self.heading_child_count(index) > 0 && !self.embedded_preview;
            handle = handle
                .mt(px(8.))
                .when(has_fold, |h| h.relative().left(px(-20.)))
                .flex()
                .items_center()
                .justify_center()
                .font_family(crate::code_font::family())
                .text_size(px(11.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(rgb(theme.palette().text_muted));
        }
        if !self.preview {
            handle = handle.on_drag(
                BlockDrag {
                    theme: self.resolved_theme(cx),
                    owner: cx.entity_id(),
                    id,
                    label: block.label.chars().take(35).collect::<String>().into(),
                },
                |drag, _, _, cx| cx.new(|_| drag.clone()),
            );
        }
        let fully_selected =
            selected_blocks.is_some_and(|(first, last)| first < index && index < last);
        let mut row = div()
            .id(("document-block", id as usize))
            .relative()
            .bg(if fully_selected {
                rgba(0x007aff18)
            } else {
                rgba(0xffffff00)
            })
            .w_full()
            .when_some(self.content_width.max_width(), |row, w| row.max_w(px(w)))
            .flex_shrink_0()
            .mx_auto()
            .when(!self.embedded_preview, |row| row.px_5())
            .flex()
            .items_start()
            .gap(px(8.))
            .border_t_2()
            .border_color(rgba(0xffffff00))
            .drag_over::<BlockDrag>(move |style, _, _, _| {
                style.border_color(rgb(theme.tokens().accent))
            })
            .on_drop(cx.listener(move |this, drag: &BlockDrag, _, cx| {
                if drag.owner == cx.entity_id() {
                    this.move_block(drag.id, Some(id), cx);
                }
            }))
            .when(!self.preview, |row| {
                row.on_hover(cx.listener(move |this, hovered, _, cx| {
                    if *hovered {
                        this.hovered = Some(id);
                    } else if this.hovered == Some(id) {
                        this.hovered = None;
                    }
                    cx.notify();
                }))
            })
            .when(!self.preview && !self.views.contains_key(&id), |row| {
                row.on_mouse_down(
                    gpui::MouseButton::Left,
                    cx.listener(move |this, _, _, cx| {
                        if let Some(idx) = this.index(id) {
                            let block = this.render_blocks[&this.blocks[idx].id].clone();
                            this.ensure_block_view(&block, cx);
                            this.active = Some(id);
                            this.pending_focus = Some(id);
                            cx.notify();
                        }
                    }),
                )
            })
            .when(!self.embedded_preview, |row| row.child(handle))
            .child(content);
        if self.menu == Some(id) {
            let popup = self.popup(id, false, cx);
            let popup_el: gpui::AnyElement = if cx.reduce_motion() {
                popup.into_any_element()
            } else {
                popup
                    .with_animation(
                        SharedString::from(format!("document-block-menu:{id}")),
                        Animation::new(Duration::from_millis(130))
                            .with_easing(|delta| 1. - (1. - delta).powi(3)),
                        |el, delta| el.opacity(delta).mt(px((1. - delta) * 4.)),
                    )
                    .into_any_element()
            };
            row = row.child(
                deferred(
                    div()
                        .absolute()
                        .top(px(30.))
                        .left_0()
                        .child(
                            gpui::anchored()
                                .snap_to_window_with_margin(px(8.))
                                .child(popup_el),
                        ),
                )
                .with_priority(30),
            );
        }
        if self.slash == Some(id) {
            let popup = self.popup(id, true, cx);
            let popup_el: gpui::AnyElement = if cx.reduce_motion() {
                popup.into_any_element()
            } else {
                popup
                    .with_animation(
                        SharedString::from(format!("document-slash-menu:{id}")),
                        Animation::new(Duration::from_millis(130))
                            .with_easing(|delta| 1. - (1. - delta).powi(3)),
                        |el, delta| el.opacity(delta).mt(px((1. - delta) * 4.)),
                    )
                    .into_any_element()
            };
            row = row.child(
                deferred(
                    div()
                        .absolute()
                        .top(px(30.))
                        .left_0()
                        .child(gpui::anchored().child(popup_el)),
                )
                .with_priority(30),
            );
        }
        row
    }
}
