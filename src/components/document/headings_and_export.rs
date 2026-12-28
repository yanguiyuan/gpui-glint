use super::*;

impl DocumentEditor {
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
}
