use std::collections::HashMap;
use std::time::Duration;

use super::{CodeCard, Icon, IconButton, SegmentOption, SegmentedControl};
use crate::theme::ThemePreset;
use gpui::prelude::FluentBuilder;
use gpui::{
    AppContext, ClipboardItem, Context, Entity, InteractiveElement, IntoElement, MouseButton,
    ParentElement, Render, StatefulInteractiveElement, Styled, Window, div, px, rgb, rgba,
};
use serde::Deserialize;

/// A single tab panel in a [`TabsCard`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TabPanel {
    pub label: String,
    pub lang: Option<String>,
    pub content: String,
}

/// Parsed specification of a `tabs` fenced block.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TabsSpec {
    pub title: Option<String>,
    pub tabs: Vec<TabPanel>,
}

#[derive(Deserialize)]
struct JsonTabPanel {
    #[serde(default)]
    label: String,
    #[serde(default)]
    lang: Option<String>,
    #[serde(default)]
    content: String,
}

#[derive(Deserialize)]
struct JsonTabsSpec {
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    tabs: Vec<JsonTabPanel>,
}

fn unquote(raw: &str) -> String {
    let s = raw.trim();
    if s.len() >= 2
        && ((s.starts_with('"') && s.ends_with('"')) || (s.starts_with('\'') && s.ends_with('\'')))
    {
        s[1..s.len() - 1].to_owned()
    } else {
        s.to_owned()
    }
}

/// Streaming-safe parser for `tabs` fenced blocks.
pub fn parse_tabs(source: &str) -> TabsSpec {
    let trimmed = source.trim();
    if trimmed.is_empty() {
        return TabsSpec::default();
    }
    if trimmed.starts_with('{')
        && let Ok(raw) = serde_json::from_str::<JsonTabsSpec>(trimmed)
    {
        return TabsSpec {
            title: raw.title,
            tabs: raw
                .tabs
                .into_iter()
                .map(|t| TabPanel {
                    label: t.label,
                    lang: t.lang.filter(|l| !l.trim().is_empty()),
                    content: t.content,
                })
                .filter(|t| !t.label.is_empty())
                .collect(),
        };
    }

    let mut spec = TabsSpec::default();
    let mut current: Option<TabPanel> = None;
    let mut in_tabs = false;
    let mut in_block_content = false;
    let mut block_indent = 0usize;

    for raw_line in source.lines() {
        let indent = raw_line.len() - raw_line.trim_start().len();
        let line = raw_line.trim();

        if in_block_content {
            if line.is_empty() {
                if let Some(tab) = current.as_mut() {
                    tab.content.push('\n');
                }
                continue;
            }
            if indent >= block_indent && !line.starts_with("- label:") {
                if let Some(tab) = current.as_mut() {
                    if !tab.content.is_empty() {
                        tab.content.push('\n');
                    }
                    let slice_start = block_indent.min(raw_line.len());
                    tab.content.push_str(&raw_line[slice_start..]);
                }
                continue;
            }
            in_block_content = false;
        }

        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.eq_ignore_ascii_case("tabs:") || line.eq_ignore_ascii_case("items:") {
            in_tabs = true;
            continue;
        }
        if let Some(after_dash) = line.strip_prefix("- ") {
            in_tabs = true;
            flush_tab(&mut spec, &mut current);
            let mut panel = TabPanel::default();
            if apply_tab_kv(&mut panel, after_dash, indent + 2) {
                in_block_content = true;
                block_indent = indent + 4;
            }
            current = Some(panel);
            continue;
        }
        if in_tabs
            && let Some(panel) = current.as_mut()
        {
            if apply_tab_kv(panel, line, indent) {
                in_block_content = true;
                block_indent = indent + 2;
            }
            continue;
        }
        if let Some((k, v)) = line.split_once(':')
            && k.trim().eq_ignore_ascii_case("title")
        {
            let title = unquote(v);
            if !title.is_empty() {
                spec.title = Some(title);
            }
        }
    }

    flush_tab(&mut spec, &mut current);
    for tab in &mut spec.tabs {
        tab.content = tab.content.trim_end_matches('\n').to_owned();
    }
    spec
}

fn flush_tab(spec: &mut TabsSpec, current: &mut Option<TabPanel>) {
    if let Some(tab) = current.take()
        && !tab.label.is_empty()
    {
        spec.tabs.push(tab);
    }
}

/// Returns `true` when starting a `|` block scalar for `content`.
fn apply_tab_kv(panel: &mut TabPanel, line: &str, _indent: usize) -> bool {
    let Some((k, v)) = line.split_once(':') else {
        return false;
    };
    let mut key_buf = [0u8; 32];
    let val = v.trim();
    match crate::ascii::lower_stack(k.trim(), &mut key_buf) {
        Some("label" | "name" | "title") => panel.label = unquote(val),
        Some("lang" | "language") => {
            let l = unquote(val);
            if !l.is_empty() {
                panel.lang = Some(l);
            }
        }
        Some("content" | "code" | "body") => {
            if val == "|" || val == "|-" || val == ">" {
                panel.content.clear();
                return true;
            }
            panel.content = unquote(val);
        }
        _ => {}
    }
    false
}

/// Multi-perspective tabbed card for switching between platforms, languages, or comparisons.
pub struct TabsCard {
    source: String,
    spec: TabsSpec,
    active_tab: usize,
    show_source: bool,
    code_views: HashMap<usize, Entity<CodeCard>>,
    theme: Option<ThemePreset>,
    source_editor: Option<Entity<CodeCard>>,
    copied: bool,
    hovered: bool,
}

impl TabsCard {
    pub fn new(source: impl Into<String>) -> Self {
        let source = source.into();
        let spec = parse_tabs(&source);
        Self {
            source,
            spec,
            active_tab: 0,
            show_source: false,
            code_views: HashMap::new(),
            theme: None,
            source_editor: None,
            copied: false,
            hovered: false,
        }
    }

    pub fn theme(mut self, theme: ThemePreset) -> Self {
        self.theme = Some(theme);
        self
    }

    pub fn source_editor(mut self, editor: Entity<CodeCard>) -> Self {
        self.source_editor = Some(editor);
        self
    }

    pub fn set_source(&mut self, source: impl AsRef<str>, cx: &mut Context<Self>) {
        let source = source.as_ref();
        if self.source != source {
            self.source = source.to_owned();
            self.spec = parse_tabs(&self.source);
            self.code_views.retain(|&idx, view| {
                if let Some(tab) = self.spec.tabs.get(idx)
                    && let Some(lang) = &tab.lang
                {
                    let lang = lang.clone();
                    let content = tab.content.clone();
                    view.update(cx, |card, cx| {
                        card.set_language(lang, cx);
                        card.set_content(content, cx);
                    });
                    true
                } else {
                    false
                }
            });
            if self.active_tab >= self.spec.tabs.len() {
                self.active_tab = 0;
            }
            cx.notify();
        }
    }

    pub fn set_theme(&mut self, theme: ThemePreset, cx: &mut Context<Self>) {
        if self.theme != Some(theme) {
            self.theme = Some(theme);
            for code in self.code_views.values() {
                code.update(cx, |card, cx| card.set_theme(theme, cx));
            }
            cx.notify();
        }
    }

    pub fn clear_theme(&mut self, cx: &mut Context<Self>) {
        if self.theme.take().is_some() {
            for code in self.code_views.values() {
                code.update(cx, |card, cx| card.clear_theme(cx));
            }
            cx.notify();
        }
    }

    pub fn spec(&self) -> &TabsSpec {
        &self.spec
    }

    fn ensure_code_view(&mut self, idx: usize, cx: &mut Context<Self>) -> Option<Entity<CodeCard>> {
        let panel = self.spec.tabs.get(idx)?;
        let lang = panel.lang.clone()?;
        let content = panel.content.clone();
        let override_theme = self.theme;
        let view = self
            .code_views
            .entry(idx)
            .or_insert_with(|| {
                cx.new(|cx| {
                    let card = CodeCard::new(cx, lang.clone(), content.clone())
                        .read_only(true)
                        .show_header(false);
                    if let Some(theme) = override_theme {
                        card.theme(theme)
                    } else {
                        card
                    }
                })
            })
            .clone();
        view.update(cx, |card, cx| match override_theme {
            Some(theme) => card.set_theme(theme, cx),
            None => card.clear_theme(cx),
        });
        Some(view)
    }
}

impl Render for TabsCard {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = crate::theme::resolve_theme(self.theme, cx);
        let t = theme.tokens();
        let p = theme.palette();
        let has_editor = self.source_editor.is_some();
        let has_custom_title = self.spec.title.is_some();
        let show_chrome = self.hovered || self.show_source;

        let active_idx = if self.spec.tabs.is_empty() {
            0
        } else {
            self.active_tab.min(self.spec.tabs.len() - 1)
        };

        let entity = cx.entity();
        let tab_options: Vec<_> = self
            .spec
            .tabs
            .iter()
            .map(|tab| SegmentOption::new(tab.label.clone()))
            .collect();

        let left_bar = if !tab_options.is_empty() {
            div()
                .flex()
                .items_center()
                .gap_2()
                .min_w_0()
                .when(has_custom_title, |el| {
                    el.child(
                        div()
                            .text_size(px(12.))
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(rgb(t.text_muted))
                            .child(self.spec.title.clone().unwrap_or_default()),
                    )
                })
                .child(
                    SegmentedControl::new(tab_options)
                        .id("tabs-card-switch")
                        .theme(theme)
                        .selected(active_idx)
                        .on_change(move |idx, _, cx| {
                            entity.update(cx, |this, cx| {
                                this.active_tab = idx;
                                this.show_source = false;
                                cx.notify();
                            });
                        })
                        .render(),
                )
        } else {
            div()
                .text_size(px(12.))
                .text_color(rgb(t.text_muted))
                .when(!show_chrome && !has_custom_title, |el| el.opacity(0.))
                .child(
                    self.spec
                        .title
                        .clone()
                        .unwrap_or_else(|| "标签页".to_owned()),
                )
        };

        let mut controls = div()
            .flex()
            .items_center()
            .gap_1p5()
            .flex_shrink_0()
            .when(!show_chrome, |el| el.opacity(0.));
        if has_editor {
            let toggle_entity = cx.entity();
            let toggle_label = if self.show_source { "视图" } else { "源码" };
            controls = controls.child(
                div()
                    .id("tabs-card-source-toggle")
                    .h(px(22.))
                    .px_2()
                    .flex()
                    .items_center()
                    .rounded(px(6.))
                    .cursor_pointer()
                    .text_size(px(11.))
                    .text_color(rgb(t.text_secondary))
                    .bg(rgb(if self.show_source {
                        t.accent_tint
                    } else {
                        t.surface_hover
                    }))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(move |_, _, cx| {
                        cx.stop_propagation();
                        toggle_entity.update(cx, |this, cx| {
                            this.show_source = !this.show_source;
                            cx.notify();
                        });
                    })
                    .child(toggle_label),
            );
        }
        controls = controls.child(
            IconButton::new(
                if self.copied { Icon::Check } else { Icon::Copy },
                "复制当前内容",
            )
            .render()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                let copy_text = if this.show_source {
                    this.source.clone()
                } else {
                    this.spec
                        .tabs
                        .get(active_idx)
                        .map(|t| t.content.clone())
                        .unwrap_or_else(|| this.source.clone())
                };
                cx.write_to_clipboard(ClipboardItem::new_string(copy_text));
                this.copied = true;
                cx.notify();
                cx.spawn(async move |view, cx| {
                    cx.background_executor()
                        .timer(Duration::from_millis(1200))
                        .await;
                    let _ = view.update(cx, |this, cx| {
                        this.copied = false;
                        cx.notify();
                    });
                })
                .detach();
            })),
        );

        let header = div()
            .h(px(38.))
            .flex_shrink_0()
            .px_3()
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            .bg(if show_chrome {
                rgb(t.surface_subtle)
            } else {
                rgba(0x00000000)
            })
            .border_b_1()
            .border_color(if show_chrome {
                rgb(t.border_subtle)
            } else {
                rgba(0x00000000)
            })
            .child(left_bar)
            .child(controls);

        let frame = div()
            .id("glass-tabs-card")
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .rounded(px(9.))
            .border_1()
            .border_color(if show_chrome {
                rgb(t.border_subtle)
            } else {
                rgba(0x00000000)
            })
            .bg(if show_chrome {
                rgb(p.surface)
            } else {
                rgba(0x00000000)
            })
            .overflow_hidden()
            .on_hover(cx.listener(|this, hovered, _, cx| {
                if this.hovered != *hovered {
                    this.hovered = *hovered;
                    cx.notify();
                }
            }))
            .child(header);

        if self.show_source
            && let Some(editor) = &self.source_editor
        {
            return frame.child(editor.clone());
        }

        if self.spec.tabs.is_empty() {
            return frame.child(
                div()
                    .p_3()
                    .font_family(crate::code_font::family())
                    .text_size(px(12.))
                    .text_color(rgb(t.text_muted))
                    .child(if self.source.trim().is_empty() {
                        "暂无标签页内容".to_owned()
                    } else {
                        self.source.trim().to_owned()
                    }),
            );
        }

        if let Some(code) = self.ensure_code_view(active_idx, cx) {
            return frame.child(div().p_2().child(code));
        }

        let content = self
            .spec
            .tabs
            .get(active_idx)
            .map(|tab| tab.content.clone())
            .unwrap_or_default();
        frame.child(
            div()
                .p_4()
                .text_size(px(13.))
                .line_height(px(21.))
                .text_color(rgb(t.text))
                .child(content),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_yaml_tabs_with_block_scalars() {
        let source = r#"
title: 安装命令
tabs:
  - label: macOS
    lang: sh
    content: |
      brew install glint
      glint --version
  - label: Linux
    lang: sh
    content: curl -sSL https://example.com/install.sh | sh
  - label: 说明
    content: 仅支持 64 位系统。
"#;
        let spec = parse_tabs(source);
        assert_eq!(spec.title.as_deref(), Some("安装命令"));
        assert_eq!(spec.tabs.len(), 3);
        assert_eq!(spec.tabs[0].label, "macOS");
        assert_eq!(spec.tabs[0].lang.as_deref(), Some("sh"));
        assert_eq!(spec.tabs[0].content, "brew install glint\nglint --version");
        assert_eq!(spec.tabs[2].lang, None);
    }

    #[test]
    fn parses_json_and_streaming_partial_tabs() {
        let json = r#"{"title":"Demo","tabs":[{"label":"Rust","lang":"rust","content":"fn main() {}"}]}"#;
        let spec = parse_tabs(json);
        assert_eq!(spec.tabs.len(), 1);
        assert_eq!(spec.tabs[0].content, "fn main() {}");

        let partial = "tabs:\n  - label: A\n    content: |\n      line 1\n  - label: B\n";
        let spec = parse_tabs(partial);
        assert_eq!(spec.tabs.len(), 2);
        assert_eq!(spec.tabs[0].content, "line 1");
    }
}
