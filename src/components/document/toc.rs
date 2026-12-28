use super::*;

impl DocumentEditor {
    pub(super) fn render_classic_toc_panel(
        &self,
        toc_items: &[(u64, u8, usize, SharedString)],
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let theme = self.resolved_theme(cx);
        let query = self.toc_filter.read(cx).value().trim().to_lowercase();
        let classic_items: Vec<_> = toc_items
            .iter()
            .filter(|(_, _, _, label)| query.is_empty() || label.to_lowercase().contains(&query))
            .cloned()
            .collect();
        let first_match = classic_items.first().map(|(id, _, idx, _)| (*id, *idx));
        let toc = div()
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
                    .mb_1()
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
            )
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
        if self.toc_anim_version > 0 && !cx.reduce_motion() {
            toc.with_animation(
                SharedString::from(format!("document-toc-classic:{}", self.toc_anim_version)),
                Animation::new(Duration::from_millis(200))
                    .with_easing(|delta| 1. - (1. - delta).powi(3)),
                |el, delta| {
                    el.w(px(145. + 40. * delta))
                        .ml(px(-10. * (1. - delta)))
                        .opacity(0.35 + 0.65 * delta)
                },
            )
            .into_any_element()
        } else {
            toc.into_any_element()
        }
    }

    pub(super) fn render_classic_toc_expand_button(
        &self,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let theme = self.resolved_theme(cx);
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
                this.toc_anim_version = this.toc_anim_version.wrapping_add(1);
                cx.notify();
            }))
            .child("» 目录")
    }

    pub fn open_toc_filter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.toc_style {
            DocumentTocStyle::Classic => {
                if self.toc_collapsed {
                    self.toc_collapsed = false;
                    self.toc_anim_version = self.toc_anim_version.wrapping_add(1);
                }
            }
            DocumentTocStyle::Floating => {
                if !self.toc_pinned {
                    self.toc_pinned = true;
                    self.toc_hovered = false;
                    self.toc_anim_version = self.toc_anim_version.wrapping_add(1);
                }
            }
        }
        let focus = self.toc_filter.focus_handle(cx);
        window.focus(&focus, cx);
        cx.notify();
    }

    pub(super) fn render_back_to_top(&self, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        if self.embedded_preview || self.scroll_ratio_y() <= 0.08 {
            return None;
        }
        let theme = self.resolved_theme(cx);
        let p = theme.palette();
        let t = theme.tokens();
        Some(
            div()
                .id("document-back-to-top")
                .debug_selector(|| "document-back-to-top".into())
                .absolute()
                .right(px(20.))
                .bottom(px(20.))
                .h(px(30.))
                .px_2p5()
                .rounded(px(999.))
                .bg(rgb(p.surface))
                .border_1()
                .border_color(rgb(t.border_subtle))
                .shadow_md()
                .flex()
                .items_center()
                .gap(px(4.))
                .text_size(px(12.))
                .text_color(rgb(p.text_muted))
                .cursor_pointer()
                .hover(move |s| s.bg(rgb(p.surface_subtle)).text_color(rgb(p.text)))
                .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(|this, _, _, cx| {
                    cx.stop_propagation();
                    this.scroll_to_top(cx);
                }))
                .child(Icon::ChevronUp.render(13.))
                .child("顶部")
                .into_any_element(),
        )
    }

    pub(super) fn render_toc_filter_input(
        &self,
        first_match: Option<(u64, usize)>,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let theme = self.resolved_theme(cx);
        let p = theme.palette();
        let t = theme.tokens();
        div()
            .h(px(26.))
            .w_full()
            .flex_shrink_0()
            .px_2()
            .mb_1()
            .rounded(px(6.))
            .bg(rgb(p.surface_subtle))
            .border_1()
            .border_color(rgb(t.border_subtle))
            .flex()
            .items_center()
            .gap(px(4.))
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_key_down(cx.listener(move |this, event: &gpui::KeyDownEvent, _, cx| {
                if event.keystroke.key == "enter"
                    && let Some((id, idx)) = first_match
                {
                    cx.stop_propagation();
                    this.jump_to_toc_block(id, idx, cx);
                }
            }))
            .child(Icon::Search.render(12.).text_color(rgb(p.text_muted)))
            .child(
                div()
                    .flex_1()
                    .w(px(0.))
                    .min_w_0()
                    .overflow_hidden()
                    .child(self.toc_filter.clone()),
            )
    }

    pub(super) fn jump_to_toc_block(&mut self, id: u64, index: usize, cx: &mut Context<Self>) {
        self.expand_ancestors_of(index);
        self.collapsed_headings.remove(&id);
        self.sync_file_preview_list_for_fold();
        let slot = self.visible_slot_for_block(index);
        self.reveal_block = Some(id);
        if let Some(list) = &self.file_preview_list {
            list.scroll_to_reveal_item(slot);
        } else {
            self.scroll
                .scroll_to_top_of_item(slot + usize::from(self.title.is_some()));
        }
        cx.notify();
    }

    pub(super) fn render_floating_toc_header(
        &self,
        toc_items: &[(u64, u8, usize, SharedString)],
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let query = self.toc_filter.read(cx).value().trim().to_lowercase();
        let first_match = toc_items
            .iter()
            .find(|(_, _, _, label)| query.is_empty() || label.to_lowercase().contains(&query))
            .map(|(id, _, idx, _)| (*id, *idx));
        div()
            .w_full()
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap_1()
            .mb_1()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(self.render_toc_filter_input(first_match, cx)),
            )
            .child(self.render_floating_toc_pin(cx).flex_shrink_0())
    }

    pub(super) fn render_floating_toc_list(
        &self,
        toc_items: &[(u64, u8, usize, SharedString)],
        active_heading: Option<u64>,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let theme = self.resolved_theme(cx);
        let p = theme.palette();
        let muted_bar = theme.tokens().border_strong;
        let secondary_text = theme.tokens().text_secondary;
        let query = self.toc_filter.read(cx).value().trim().to_lowercase();
        let filtered: Vec<_> = toc_items
            .iter()
            .filter(|(_, _, _, label)| query.is_empty() || label.to_lowercase().contains(&query))
            .collect();
        let mut list = div()
            .id("document-floating-toc-list")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap(px(2.));
        for (id, level, index, label) in filtered {
            let (id, level, index) = (*id, *level, *index);
            let is_active = active_heading == Some(id);
            let is_collapsed = self.collapsed_headings.contains(&id);
            list = list.child(
                div()
                    .id(("floating-toc-item", id as usize))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .px(px(8.))
                    .py(px(5.))
                    .rounded(px(6.))
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(p.surface_subtle)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.jump_to_toc_block(id, index, cx);
                    }))
                    .child(
                        div()
                            .w(px(18.))
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .child(
                                div()
                                    .w(px(if is_active { 16. } else { 12. }))
                                    .h(px(if is_active { 3. } else { 2. }))
                                    .rounded(px(2.))
                                    .bg(rgb(if is_active { p.accent } else { muted_bar })),
                            ),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .pl(px((level.saturating_sub(1) as f32) * 12.))
                            .flex()
                            .items_center()
                            .gap(px(4.))
                            .when(is_collapsed, |row| {
                                row.child(
                                    div()
                                        .text_size(px(10.))
                                        .text_color(rgb(p.text_muted))
                                        .child("▸"),
                                )
                            })
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(px(13.))
                                    .when(level == 1 || is_active, |t| {
                                        t.font_weight(FontWeight::SEMIBOLD)
                                    })
                                    .text_color(rgb(if is_active || level == 1 {
                                        p.text
                                    } else {
                                        secondary_text
                                    }))
                                    .child(label.clone()),
                            ),
                    ),
            );
        }
        list
    }

    pub(super) fn render_floating_toc_pin(&self, cx: &mut Context<Self>) -> gpui::Stateful<gpui::Div> {
        let p = self.resolved_theme(cx).palette();
        let pinned = self.toc_pinned;
        div()
            .id("document-floating-toc-pin")
            .debug_selector(|| "document-floating-toc-pin".into())
            .size(px(24.))
            .rounded(px(5.))
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .hover(|s| s.bg(rgb(p.surface_subtle)))
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(|this, _, _, cx| {
                this.toc_pinned = !this.toc_pinned;
                this.toc_hovered = false;
                this.toc_anim_version = this.toc_anim_version.wrapping_add(1);
                cx.notify();
            }))
            .child(Icon::Pin.render(14.).text_color(rgb(if pinned {
                p.accent
            } else {
                p.text_muted
            })))
    }

    pub(super) fn render_floating_toc_docked(
        &self,
        toc_items: &[(u64, u8, usize, SharedString)],
        active_heading: Option<u64>,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let docked = div()
            .id("document-floating-toc-docked")
            .debug_selector(|| "document-floating-toc-docked".into())
            .w(px(240.))
            .flex_shrink_0()
            .h_full()
            .overflow_hidden()
            .pt(px(28.))
            .pb(px(16.))
            .px(px(12.))
            .flex()
            .flex_col()
            .child(self.render_floating_toc_header(toc_items, cx))
            .child(self.render_floating_toc_list(toc_items, active_heading, cx));
        if self.toc_anim_version > 0 && !cx.reduce_motion() {
            docked
                .with_animation(
                    SharedString::from(format!("document-toc-docked:{}", self.toc_anim_version)),
                    Animation::new(Duration::from_millis(220))
                        .with_easing(|delta| 1. - (1. - delta).powi(3)),
                    |el, delta| {
                        el.w(px(180. + 60. * delta))
                            .ml(px(-12. * (1. - delta)))
                            .mt(px(-10. * (1. - delta)))
                            .opacity(0.35 + 0.65 * delta)
                    },
                )
                .into_any_element()
        } else {
            docked.into_any_element()
        }
    }

    pub(super) fn render_floating_toc(
        &self,
        toc_items: &[(u64, u8, usize, SharedString)],
        active_heading: Option<u64>,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let theme = self.resolved_theme(cx);
        let p = theme.palette();
        let animate = self.toc_anim_version > 0 && !cx.reduce_motion();
        let muted_bar = theme.tokens().border_strong;
        let body = if self.toc_hovered {
            let popover = div()
                .id("document-floating-toc-popover")
                .debug_selector(|| "document-floating-toc-popover".into())
                .relative()
                .w(px(252.))
                .max_h(px(420.))
                .overflow_hidden()
                .p(px(8.))
                .rounded(px(10.))
                .border_1()
                .border_color(rgb(p.border))
                .bg(rgb(p.surface))
                .shadow_lg()
                .flex()
                .flex_col()
                .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(self.render_floating_toc_header(toc_items, cx))
                .child(self.render_floating_toc_list(toc_items, active_heading, cx));
            if animate {
                popover
                    .with_animation(
                        SharedString::from(format!(
                            "document-toc-popover:{}",
                            self.toc_anim_version
                        )),
                        Animation::new(Duration::from_millis(200))
                            .with_easing(|delta| 1. - (1. - delta).powi(3)),
                        |el, delta| {
                            el.max_h(px(160. + 260. * delta))
                                .ml(px(-6. * (1. - delta)))
                                .mt(px(-4. * (1. - delta)))
                                .opacity(0.25 + 0.75 * delta)
                        },
                    )
                    .into_any_element()
            } else {
                popover.into_any_element()
            }
        } else {
            let mut rail = div()
                .id("document-floating-toc-rail")
                .debug_selector(|| "document-floating-toc-rail".into())
                .px(px(10.))
                .py(px(8.))
                .flex()
                .flex_col()
                .gap(px(7.))
                .max_h(px(360.))
                .overflow_hidden()
                .cursor_pointer();
            let active_ix = active_heading
                .and_then(|aid| toc_items.iter().position(|(id, _, _, _)| *id == aid));
            let window =
                floating_toc_rail_window(toc_items.len(), active_ix, FLOATING_TOC_RAIL_MAX_BARS);
            for (bar_ix, (id, level, _, _)) in toc_items[window].iter().enumerate() {
                let is_active = active_heading == Some(*id);
                let width = match (*level, is_active) {
                    (1, true) => 18.,
                    (1, false) => 16.,
                    (2, true) => 14.,
                    (2, false) => 12.,
                    (3, true) => 11.,
                    (3, false) => 9.,
                    (_, true) => 9.,
                    (_, false) => 7.,
                };
                rail = rail.child(
                    div()
                        .when(bar_ix == 0, |bar| {
                            bar.debug_selector(|| "document-floating-toc-rail-bar".into())
                        })
                        .flex_shrink_0()
                        .w(px(width))
                        .h(px(if is_active { 3. } else { 2. }))
                        .rounded(px(2.))
                        .bg(rgb(if is_active { p.accent } else { muted_bar })),
                );
            }
            if animate {
                rail.with_animation(
                    SharedString::from(format!("document-toc-rail:{}", self.toc_anim_version)),
                    Animation::new(Duration::from_millis(180))
                        .with_easing(|delta| 1. - (1. - delta).powi(3)),
                    |el, delta| {
                        el.ml(px(10. * (1. - delta)))
                            .mt(px(6. * (1. - delta)))
                            .opacity(0.35 + 0.65 * delta)
                    },
                )
                .into_any_element()
            } else {
                rail.into_any_element()
            }
        };
        div()
            .id("document-floating-toc")
            .debug_selector(|| "document-floating-toc".into())
            .absolute()
            .top(px(16.))
            .left(px(12.))
            .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                if this.toc_hovered != *hovered {
                    this.toc_hovered = *hovered;
                    this.toc_anim_version = this.toc_anim_version.wrapping_add(1);
                    cx.notify();
                }
            }))
            .child(body)
    }
}
