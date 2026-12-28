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
            self.set_theme(self.theme, cx);
        }
        let list = self.file_preview_list.as_ref().unwrap().clone();
        let entity = cx.entity();
        let theme = self.theme;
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

    pub(super) fn render_classic_toc_panel(
        &self,
        toc_items: &[(u64, u8, usize, SharedString)],
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let theme = self.theme;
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
        let theme = self.theme;
        div()
            .id("document-expand-toc")
            .debug_selector(|| "document-expand-toc".into())
            .absolute()
            .top(px(8.))
            .left(px(8.))
            .px_2()
            .py_1()
            .rounded(px(5.))
            .bg(rgb(self.theme.palette().canvas))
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

    pub(super) fn copy_selection_or_all(&self, cx: &mut Context<Self>) {
        if let Some((start, end)) = self.ordered_selection() {
            let editors = self.text_editors();
            if let (Some(first), Some(last)) = (
                editors.iter().position(|e| e.matches(start)),
                editors.iter().position(|e| e.matches(end)),
            ) {
                let text = editors[first..=last]
                    .iter()
                    .enumerate()
                    .map(|(index, target)| {
                        let content = target.editor.read(cx).content();
                        let a = if index == 0 { start.offset } else { 0 };
                        let b = if index == last - first {
                            end.offset
                        } else {
                            content.len()
                        };
                        content.get(a..b).unwrap_or("").to_owned()
                    })
                    .collect::<Vec<_>>()
                    .join("\n");
                if !text.is_empty() {
                    cx.write_to_clipboard(ClipboardItem::new_string(text));
                    return;
                }
            }
        }
        let all = self.markdown();
        if !all.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(all));
        }
    }

    pub(super) fn select_all_blocks(&mut self, cx: &mut Context<Self>) {
        let editors = self.text_editors();
        if let (Some(first), Some(last)) = (editors.first(), editors.last()) {
            let end_offset = last.editor.read(cx).content().len();
            self.selection = Some(DocumentSelection {
                anchor: TextPoint {
                    block: first.block,
                    part: first.part,
                    offset: 0,
                },
                head: TextPoint {
                    block: last.block,
                    part: last.part,
                    offset: end_offset,
                },
                dragging: false,
            });
            cx.notify();
        }
    }

    pub fn set_split_sync_scroll(&mut self, enabled: Option<bool>, cx: &mut Context<Self>) {
        if self.split_sync_scroll != enabled {
            self.split_sync_scroll = enabled;
            cx.notify();
        }
    }

    pub fn scroll_ratio_y(&self) -> f32 {
        if let Some(list) = &self.file_preview_list {
            let max_y = f32::from(list.max_offset_for_scrollbar().y).max(0.0);
            if max_y <= 0.5 {
                return 0.0;
            }
            return (-f32::from(list.scroll_px_offset_for_scrollbar().y) / max_y).clamp(0.0, 1.0);
        }
        let max_y = f32::from(self.scroll.max_offset().y).max(0.0);
        if max_y <= 0.5 {
            return 0.0;
        }
        (-f32::from(self.scroll.offset().y) / max_y).clamp(0.0, 1.0)
    }

    pub fn set_scroll_ratio_y(&mut self, ratio: f32, cx: &mut Context<Self>) {
        let ratio = ratio.clamp(0.0, 1.0);
        if let Some(list) = &self.file_preview_list {
            let max_y = f32::from(list.max_offset_for_scrollbar().y).max(0.0);
            let target = -max_y * ratio;
            let current = list.scroll_px_offset_for_scrollbar();
            if (f32::from(current.y) - target).abs() > 0.5 {
                list.set_offset_from_scrollbar(gpui::point(current.x, px(target)));
                cx.notify();
            }
            return;
        }
        let max_y = f32::from(self.scroll.max_offset().y).max(0.0);
        let target = -max_y * ratio;
        let current = self.scroll.offset();
        if (f32::from(current.y) - target).abs() > 0.5 {
            self.scroll.set_offset(gpui::point(current.x, px(target)));
            cx.notify();
        }
    }

    pub(super) fn heading_level_at(&self, index: usize) -> Option<u8> {
        let block = self.blocks.get(index)?;
        let kind = self
            .render_blocks
            .get(&block.id)
            .map(|b| b.kind())
            .unwrap_or_else(|| block.kind());
        match kind {
            DocumentBlockKind::Heading(level) => Some(level),
            _ => None,
        }
    }

    pub(super) fn heading_child_count(&self, index: usize) -> usize {
        let Some(level) = self.heading_level_at(index) else {
            return 0;
        };
        let mut count = 0usize;
        for next in (index + 1)..self.blocks.len() {
            if let Some(next_level) = self.heading_level_at(next)
                && next_level <= level
            {
                break;
            }
            count += 1;
        }
        count
    }

    pub(super) fn hidden_block_flags(&self) -> Vec<bool> {
        let mut hidden = vec![false; self.blocks.len()];
        if self.collapsed_headings.is_empty() {
            return hidden;
        }
        let mut collapsed_level: Option<u8> = None;
        for (index, block) in self.blocks.iter().enumerate() {
            if let Some(level) = self.heading_level_at(index) {
                if let Some(cl) = collapsed_level {
                    if level > cl {
                        hidden[index] = true;
                        continue;
                    }
                    collapsed_level = None;
                }
                if self.collapsed_headings.contains(&block.id) {
                    collapsed_level = Some(level);
                }
            } else if collapsed_level.is_some() {
                hidden[index] = true;
            }
        }
        hidden
    }

    pub(super) fn has_foldable_headings(&self) -> bool {
        (0..self.blocks.len()).any(|i| self.heading_child_count(i) > 0)
    }

    pub(super) fn expand_ancestors_of(&mut self, target_index: usize) {
        if self.collapsed_headings.is_empty() || target_index >= self.blocks.len() {
            return;
        }
        let mut current_level = self.heading_level_at(target_index).unwrap_or(u8::MAX);
        for i in (0..target_index).rev() {
            if let Some(level) = self.heading_level_at(i)
                && level < current_level
            {
                self.collapsed_headings.remove(&self.blocks[i].id);
                current_level = level;
                if level == 1 {
                    break;
                }
            }
        }
    }

    pub(super) fn visible_slot_for_block(&self, target_index: usize) -> usize {
        let hidden = self.hidden_block_flags();
        hidden
            .iter()
            .take(target_index.min(hidden.len()))
            .filter(|&&is_hidden| !is_hidden)
            .count()
    }

    pub(super) fn sync_file_preview_list_for_fold(&mut self) {
        if let Some(list) = self.file_preview_list.clone() {
            let visible = self
                .hidden_block_flags()
                .into_iter()
                .filter(|&is_hidden| !is_hidden)
                .count();
            list.reset(visible);
            list.with_uniform_item_height(px(52.));
        }
    }

    pub fn toggle_heading_collapse(&mut self, id: u64, cx: &mut Context<Self>) {
        if !self.collapsed_headings.remove(&id) {
            self.collapsed_headings.insert(id);
        }
        if let Some(active) = self.active
            && let Some(idx) = self.index(active)
            && self.hidden_block_flags().get(idx).copied().unwrap_or(false)
        {
            self.active = None;
        }
        self.sync_file_preview_list_for_fold();
        cx.notify();
    }

    pub fn collapse_all_headings(&mut self, cx: &mut Context<Self>) {
        self.collapsed_headings.clear();
        for index in 0..self.blocks.len() {
            if self.heading_child_count(index) > 0 {
                self.collapsed_headings.insert(self.blocks[index].id);
            }
        }
        if let Some(active) = self.active
            && let Some(idx) = self.index(active)
            && self.hidden_block_flags().get(idx).copied().unwrap_or(false)
        {
            self.active = None;
        }
        self.sync_file_preview_list_for_fold();
        cx.notify();
    }

    pub fn expand_all_headings(&mut self, cx: &mut Context<Self>) {
        if self.collapsed_headings.is_empty() {
            return;
        }
        self.collapsed_headings.clear();
        self.sync_file_preview_list_for_fold();
        cx.notify();
    }

    pub fn set_send_to_agent_enabled(&mut self, enabled: bool, cx: &mut Context<Self>) {
        if self.send_to_agent_enabled != enabled {
            self.send_to_agent_enabled = enabled;
            cx.notify();
        }
    }

    pub fn scroll_to_top(&mut self, cx: &mut Context<Self>) {
        self.set_scroll_ratio_y(0.0, cx);
    }

    /// Render Markdown to a self-contained HTML document with responsive typography,
    /// styled tables/code blocks, and Mermaid diagram support.
    pub fn export_standalone_html(title: &str, markdown: &str) -> String {
        use pulldown_cmark::{CodeBlockKind, Event, Options, Parser, Tag, TagEnd, html};
        let mut options = Options::empty();
        options.insert(Options::ENABLE_TABLES);
        options.insert(Options::ENABLE_STRIKETHROUGH);
        options.insert(Options::ENABLE_TASKLISTS);
        options.insert(Options::ENABLE_YAML_STYLE_METADATA_BLOCKS);

        let mut events = Vec::new();
        let mut in_mermaid = false;
        let mut mermaid_buf = String::new();
        let mut has_mermaid = false;
        for event in Parser::new_ext(markdown, options) {
            match event {
                Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced(ref lang)))
                    if lang.trim().eq_ignore_ascii_case("mermaid") =>
                {
                    in_mermaid = true;
                    mermaid_buf.clear();
                    has_mermaid = true;
                }
                Event::End(TagEnd::CodeBlock) if in_mermaid => {
                    in_mermaid = false;
                    let escaped = mermaid_buf
                        .replace('&', "&amp;")
                        .replace('<', "&lt;")
                        .replace('>', "&gt;");
                    events.push(Event::Html(
                        format!("<div class=\"mermaid\">\n{escaped}\n</div>\n").into(),
                    ));
                }
                Event::Text(text) if in_mermaid => {
                    mermaid_buf.push_str(&text);
                }
                other => events.push(other),
            }
        }
        let mut body = String::new();
        html::push_html(&mut body, events.into_iter());
        let escaped_title = title
            .replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;");
        let mermaid_script = if has_mermaid {
            "<script type=\"module\">import mermaid from 'https://cdn.jsdelivr.net/npm/mermaid@11/dist/mermaid.esm.min.mjs';mermaid.initialize({startOnLoad:true,theme:'default'});</script>"
        } else {
            ""
        };
        format!(
            r#"<!DOCTYPE html>
<html lang="zh-CN">
<head>
<meta charset="UTF-8">
<meta name="viewport" content="width=device-width, initial-scale=1.0">
<title>{escaped_title}</title>
<style>
  :root {{ color-scheme: light dark; }}
  body {{ font-family: -apple-system, BlinkMacSystemFont, "Segoe UI", "PingFang SC", "Microsoft YaHei", sans-serif; line-height: 1.7; max-width: 880px; margin: 0 auto; padding: 36px 24px 64px; color: #1f2328; background: #ffffff; }}
  @media (prefers-color-scheme: dark) {{ body {{ color: #e6edf3; background: #0d1117; }} pre, code {{ background: #161b22; }} table th {{ background: #161b22; }} table td, table th {{ border-color: #30363d; }} blockquote {{ border-color: #30363d; color: #8b949e; }} }}
  h1, h2, h3, h4 {{ margin-top: 1.5em; margin-bottom: 0.6em; font-weight: 600; line-height: 1.3; }}
  h1 {{ font-size: 1.9em; border-bottom: 1px solid #d0d7de; padding-bottom: 0.3em; }}
  h2 {{ font-size: 1.45em; border-bottom: 1px solid #eaeef2; padding-bottom: 0.25em; }}
  pre {{ padding: 14px 16px; border-radius: 8px; overflow-x: auto; background: #f6f8fa; font-size: 0.9em; }}
  code {{ font-family: ui-monospace, SFMono-Regular, Menlo, Consolas, monospace; padding: 0.15em 0.35em; border-radius: 4px; background: #f6f8fa; font-size: 0.9em; }}
  pre code {{ padding: 0; background: transparent; }}
  table {{ border-collapse: collapse; width: 100%; margin: 16px 0; }}
  table th, table td {{ border: 1px solid #d0d7de; padding: 8px 12px; text-align: left; }}
  table th {{ background: #f6f8fa; font-weight: 600; }}
  blockquote {{ margin: 12px 0; padding: 4px 16px; border-left: 4px solid #d0d7de; color: #57606a; }}
  img {{ max-width: 100%; height: auto; border-radius: 6px; }}
  .mermaid {{ margin: 20px 0; text-align: center; }}
</style>
</head>
<body>
{body}
{mermaid_script}
</body>
</html>
"#
        )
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

    /// Return normalized vertical scroll ratios (0.0..=1.0) for each visible heading
    /// so split-view sync scroll can interpolate smoothly between heading anchors.
    pub fn heading_anchor_ratios(&self) -> Vec<(String, f32)> {
        let hidden = self.hidden_block_flags();
        let total_visible = hidden.iter().filter(|&&h| !h).count();
        if total_visible <= 1 {
            return Vec::new();
        }
        let denom = (total_visible - 1) as f32;
        let mut anchors = Vec::new();
        let mut visible_slot = 0usize;
        for (idx, block) in self.blocks.iter().enumerate() {
            if hidden.get(idx).copied().unwrap_or(false) {
                continue;
            }
            if matches!(block.kind(), DocumentBlockKind::Heading(_)) {
                let label = self
                    .render_blocks
                    .get(&block.id)
                    .map(|rb| rb.label.to_string())
                    .unwrap_or_default();
                anchors.push((label, (visible_slot as f32 / denom).clamp(0.0, 1.0)));
            }
            visible_slot += 1;
        }
        anchors
    }

    pub(super) fn section_markdown(&self, heading_index: usize) -> Option<(String, String)> {
        let level = self.heading_level_at(heading_index)?;
        let mut end = self.blocks.len();
        for idx in (heading_index + 1)..self.blocks.len() {
            if let Some(next_level) = self.heading_level_at(idx)
                && next_level <= level
            {
                end = idx;
                break;
            }
        }
        let title = self
            .render_blocks
            .get(&self.blocks[heading_index].id)
            .map(|rb| rb.label.to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "本节".to_owned());
        let markdown = self.blocks[heading_index..end]
            .iter()
            .map(|b| b.markdown.as_str())
            .collect::<Vec<_>>()
            .join("\n\n");
        Some((title, markdown))
    }

    pub(super) fn render_back_to_top(&self, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        if self.embedded_preview || self.scroll_ratio_y() <= 0.08 {
            return None;
        }
        let p = self.theme.palette();
        let t = self.theme.tokens();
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
        let p = self.theme.palette();
        let t = self.theme.tokens();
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

    pub(super) fn render_preview_context_menu(&self, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        let (position, active_submenu) = self.context_menu?;
        let p = self.theme.palette();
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
                    self.theme,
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
                    self.theme,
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
            self.theme,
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
            menu.child(crate::components::menu_separator(self.theme))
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
            menu.child(crate::components::menu_separator(self.theme)).child(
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
        .child(crate::components::menu_separator(self.theme))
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
        let theme = self.theme;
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
                            TabsCard::new(source.clone())
                                .theme(self.theme)
                                .source_editor(source_editor)
                        })),
                        ExtraCardKind::FileTree => {
                            let tree = cx.new(|_| {
                                FileTreeCard::new(source.clone())
                                    .theme(self.theme)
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
                                StepsCard::new(source.clone())
                                    .theme(self.theme)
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
                            KvCard::new(source.clone())
                                .theme(self.theme)
                                .source_editor(source_editor)
                        })),
                        ExtraCardKind::Http => {
                            let http = cx.new(|_| {
                                HttpCard::new(source.clone())
                                    .theme(self.theme)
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
                                CompareCard::new(source.clone())
                                    .theme(self.theme)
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
                                ReviewCard::new(source.clone())
                                    .theme(self.theme)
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
                            HeatmapCard::new(source.clone())
                                .theme(self.theme)
                                .source_editor(source_editor)
                        })),
                        ExtraCardKind::Funnel => ExtraCard::Funnel(cx.new(|_| {
                            FunnelCard::new(source.clone())
                                .theme(self.theme)
                                .source_editor(source_editor)
                        })),
                        ExtraCardKind::Log => {
                            let log = cx.new(|_| {
                                LogCard::new(source.clone())
                                    .theme(self.theme)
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
                            SchemaCard::new(source.clone())
                                .theme(self.theme)
                                .source_editor(source_editor)
                        })),
                        ExtraCardKind::Calc => ExtraCard::Calc(cx.new(|_| {
                            CalcCard::new(source.clone())
                                .theme(self.theme)
                                .source_editor(source_editor)
                        })),
                        ExtraCardKind::Form => {
                            let form = cx.new(|_| {
                                FormCard::new(source.clone())
                                    .theme(self.theme)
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
                            KanbanCard::new(source.clone())
                                .theme(self.theme)
                                .source_editor(source_editor)
                        })),
                        ExtraCardKind::BeforeAfter => ExtraCard::BeforeAfter(cx.new(|_| {
                            BeforeAfterCard::new(source.clone())
                                .theme(self.theme)
                                .source_editor(source_editor)
                        })),
                    })
                    .clone_handle();
                card.set_source(&source, cx);
                card.set_theme(self.theme, cx);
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
                            MetricGrid::new(source.clone())
                                .theme(self.theme)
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
                    metric.set_theme(self.theme, cx);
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
                            TimelineCard::new(source.clone())
                                .theme(self.theme)
                                .source_editor(source_editor)
                        })
                    })
                    .clone();
                timeline.update(cx, |timeline, cx| {
                    timeline.set_source(&source, cx);
                    timeline.set_theme(self.theme, cx);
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
                            ChartCard::new(source.clone())
                                .theme(self.theme)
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
                    chart.set_theme(self.theme, cx);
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
                                MermaidDiagram::new(source.clone())
                                    .theme(self.theme)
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
                        diagram.set_theme(self.theme, cx);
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
                    theme: self.theme,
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
        let theme = self.theme;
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
        let p = self.theme.palette();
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
        let theme = self.theme;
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

    #[inline(never)]
    pub(super) fn render_document(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let theme = self.theme;
        // new() builds the initial child entities before the builder can set a
        // theme. Synchronize those existing views once, before their first paint.
        if self.applied_theme != theme {
            self.set_theme(theme, cx);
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
                .text_color(rgb(self.theme.palette().text));
            if self.preview || !self.title_editable {
                let title: SharedString = if title.is_empty() {
                    "未命名文档".into()
                } else {
                    title.clone()
                };
                heading = heading.child(self.highlighted_text(title));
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
                                    .bg(rgb(self.theme.palette().canvas))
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

