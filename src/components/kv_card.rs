use std::collections::HashSet;
use std::time::Duration;

use super::{CodeCard, Icon, IconButton};
use crate::theme::ThemePreset;
use gpui::prelude::FluentBuilder;
use gpui::{
    ClipboardItem, Context, Entity, InteractiveElement, IntoElement, MouseButton, ParentElement,
    Render, StatefulInteractiveElement, Styled, Window, div, px, rgb, rgba,
};
use serde::Deserialize;

/// Semantic tone for a [`KvEntry`] value badge.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum KvTone {
    #[default]
    Neutral,
    Success,
    Warning,
    Danger,
    Accent,
}

impl KvTone {
    fn from_str(raw: &str) -> Self {
        let mut buf = [0u8; 32];
        match crate::ascii::lower_stack(raw.trim(), &mut buf) {
            Some("success" | "ok" | "green" | "active") => Self::Success,
            Some("warning" | "warn" | "amber" | "yellow") => Self::Warning,
            Some("danger" | "error" | "red" | "failed") => Self::Danger,
            Some("accent" | "info" | "blue") => Self::Accent,
            _ => Self::Neutral,
        }
    }

    fn colors(self, theme: ThemePreset) -> (u32, u32) {
        let t = theme.tokens();
        match self {
            Self::Success => (t.success, t.success_tint),
            Self::Warning => (t.warning, t.warning_tint),
            Self::Danger => (t.danger, t.danger_tint),
            Self::Accent => (t.accent, t.accent_tint),
            Self::Neutral => (t.text_secondary, t.surface_subtle),
        }
    }
}

/// A single key-value pair in [`KvCard`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct KvEntry {
    pub key: String,
    pub value: String,
    pub tone: Option<KvTone>,
    pub secret: bool,
    pub mono: bool,
}

/// Parsed specification of a `kv` / `spec` fenced block.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct KvSpec {
    pub title: Option<String>,
    pub items: Vec<KvEntry>,
}

#[derive(Deserialize)]
struct JsonKvEntry {
    key: String,
    #[serde(default)]
    value: serde_json::Value,
    #[serde(default)]
    tone: Option<String>,
    #[serde(default)]
    secret: bool,
    #[serde(default)]
    mono: bool,
}

#[derive(Deserialize)]
struct JsonKvSpec {
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    items: Vec<JsonKvEntry>,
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

/// Streaming-safe parser for `kv` / `spec` fenced blocks.
///
/// Accepts structured `- key:` lists, bare `Key: Value` pairs, or JSON.
pub fn parse_kv(source: &str) -> KvSpec {
    let trimmed = source.trim();
    if trimmed.is_empty() {
        return KvSpec::default();
    }
    if trimmed.starts_with('{')
        && let Ok(raw) = serde_json::from_str::<JsonKvSpec>(trimmed)
    {
        return KvSpec {
            title: raw.title,
            items: raw
                .items
                .into_iter()
                .map(|i| KvEntry {
                    key: i.key,
                    value: match i.value {
                        serde_json::Value::String(s) => s,
                        serde_json::Value::Null => String::new(),
                        other => other.to_string(),
                    },
                    tone: i.tone.as_deref().map(KvTone::from_str),
                    secret: i.secret,
                    mono: i.mono,
                })
                .filter(|i| !i.key.is_empty())
                .collect(),
        };
    }

    let mut spec = KvSpec::default();
    let mut current: Option<KvEntry> = None;
    let mut list_mode = false;

    for raw_line in source.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') || line.eq_ignore_ascii_case("items:") {
            continue;
        }
        if let Some(after_dash) = line.strip_prefix("- ") {
            list_mode = true;
            flush_kv(&mut spec, &mut current);
            let mut entry = KvEntry::default();
            apply_kv_field(&mut entry, after_dash);
            current = Some(entry);
            continue;
        }
        if list_mode
            && let Some(entry) = current.as_mut()
            && apply_kv_field(entry, line)
        {
            continue;
        }
        if let Some((k, v)) = line.split_once(':') {
            let key = k.trim();
            let val = unquote(v);
            if key.eq_ignore_ascii_case("title") && !list_mode && spec.items.is_empty() {
                if !val.is_empty() {
                    spec.title = Some(val);
                }
            } else {
                spec.items.push(KvEntry {
                    key: unquote(key),
                    value: val,
                    tone: None,
                    secret: false,
                    mono: false,
                });
            }
        }
    }

    flush_kv(&mut spec, &mut current);
    spec
}

fn flush_kv(spec: &mut KvSpec, current: &mut Option<KvEntry>) {
    if let Some(entry) = current.take()
        && !entry.key.is_empty()
    {
        spec.items.push(entry);
    }
}

fn apply_kv_field(entry: &mut KvEntry, line: &str) -> bool {
    let Some((k, v)) = line.split_once(':') else {
        return false;
    };
    let mut key_buf = [0u8; 32];
    let mut bool_buf = [0u8; 8];
    let val = unquote(v);
    match crate::ascii::lower_stack(k.trim(), &mut key_buf) {
        Some("key" | "label" | "name") => entry.key = val,
        Some("value" | "val") => entry.value = val,
        Some("tone" | "status") => entry.tone = Some(KvTone::from_str(&val)),
        Some("secret" | "masked") => {
            entry.secret = matches!(
                crate::ascii::lower_stack(&val, &mut bool_buf),
                Some("true" | "1" | "yes")
            );
        }
        Some("mono" | "code") => {
            entry.mono = matches!(
                crate::ascii::lower_stack(&val, &mut bool_buf),
                Some("true" | "1" | "yes")
            );
        }
        _ => return false,
    }
    true
}

/// Compact key-value specification grid with copy-per-field and secret masking.
pub struct KvCard {
    source: String,
    spec: KvSpec,
    revealed: HashSet<usize>,
    copied_idx: Option<usize>,
    copied_all: bool,
    show_source: bool,
    theme: Option<ThemePreset>,
    source_editor: Option<Entity<CodeCard>>,
    hovered: bool,
    cols: usize,
}

fn kv_min_tile_width(items: &[KvEntry]) -> f32 {
    let longest = items
        .iter()
        .map(|item| {
            let val_len = if item.secret {
                8
            } else {
                item.value.chars().count()
            };
            val_len.max(item.key.chars().count())
        })
        .max()
        .unwrap_or(0);
    if longest >= 24 { 260. } else { 190. }
}

fn kv_cols_for_width(width: f32, min_tile_width: f32) -> usize {
    (((width + 10.) / min_tile_width).floor() as usize).clamp(1, 6)
}

impl KvCard {
    pub fn new(source: impl Into<String>) -> Self {
        let source = source.into();
        let spec = parse_kv(&source);
        Self {
            source,
            spec,
            revealed: HashSet::new(),
            copied_idx: None,
            copied_all: false,
            show_source: false,
            theme: None,
            source_editor: None,
            hovered: false,
            cols: 3,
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
            self.spec = parse_kv(&self.source);
            self.revealed.clear();
            cx.notify();
        }
    }

    pub fn set_theme(&mut self, theme: ThemePreset, cx: &mut Context<Self>) {
        if self.theme != Some(theme) {
            self.theme = Some(theme);
            cx.notify();
        }
    }

    pub fn clear_theme(&mut self, cx: &mut Context<Self>) {
        if self.theme.take().is_some() {
            cx.notify();
        }
    }

    pub fn spec(&self) -> &KvSpec {
        &self.spec
    }
}

impl Render for KvCard {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = crate::theme::resolve_theme(self.theme, cx);
        let t = theme.tokens();
        let p = theme.palette();
        let has_editor = self.source_editor.is_some();
        let has_custom_title = self.spec.title.is_some();
        let show_chrome = self.hovered || self.show_source;

        let mut controls = div()
            .flex()
            .items_center()
            .gap_1p5()
            .when(!show_chrome, |el| el.opacity(0.));
        if has_editor {
            let toggle_entity = cx.entity();
            let toggle_label = if self.show_source { "属性" } else { "源码" };
            controls = controls.child(
                div()
                    .id("kv-card-source-toggle")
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
                if self.copied_all {
                    Icon::Check
                } else {
                    Icon::Copy
                },
                "复制规格源码",
            )
            .render()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(|this, _, _, cx| {
                cx.stop_propagation();
                cx.write_to_clipboard(ClipboardItem::new_string(this.source.clone()));
                this.copied_all = true;
                cx.notify();
                cx.spawn(async move |view, cx| {
                    cx.background_executor()
                        .timer(Duration::from_millis(1200))
                        .await;
                    let _ = view.update(cx, |this, cx| {
                        this.copied_all = false;
                        cx.notify();
                    });
                })
                .detach();
            })),
        );

        let header = div()
            .h(px(35.))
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
            .child(
                div()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap_2()
                    .when(!show_chrome && !has_custom_title, |el| el.opacity(0.))
                    .child(Icon::Tag.render(14.).text_color(rgb(t.text_muted)))
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_size(px(12.))
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(rgb(t.text))
                            .child(
                                self.spec
                                    .title
                                    .clone()
                                    .unwrap_or_else(|| "规格属性".to_owned()),
                            ),
                    ),
            )
            .child(controls);

        let frame = div()
            .id("glass-kv-card")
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

        if self.spec.items.is_empty() {
            return frame.child(
                div()
                    .p_3()
                    .font_family(crate::code_font::family())
                    .text_size(px(12.))
                    .text_color(rgb(t.text_muted))
                    .child(if self.source.trim().is_empty() {
                        "暂无属性数据".to_owned()
                    } else {
                        self.source.trim().to_owned()
                    }),
            );
        }

        let mut tiles = Vec::with_capacity(self.spec.items.len());
        for (idx, item) in self.spec.items.iter().enumerate() {
            let is_revealed = !item.secret || self.revealed.contains(&idx);
            let display_val = if is_revealed {
                item.value.clone()
            } else {
                "••••••••".to_owned()
            };
            let copy_val = item.value.clone();
            let is_copied = self.copied_idx == Some(idx);

            let value_el = if let Some(tone) = item.tone {
                let (fg, bg) = tone.colors(theme);
                div()
                    .id(("kv-value-badge", idx))
                    .debug_selector(move || format!("kv-value-badge-{idx}"))
                    .max_w_full()
                    .min_w_0()
                    .overflow_hidden()
                    .px_2()
                    .py(px(2.))
                    .rounded(px(10.))
                    .bg(rgb(bg))
                    .text_size(px(12.))
                    .line_height(px(18.))
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(rgb(fg))
                    .child(display_val)
                    .into_any_element()
            } else {
                div()
                    .id(("kv-value-text", idx))
                    .debug_selector(move || format!("kv-value-text-{idx}"))
                    .w_full()
                    .min_w_0()
                    .text_size(px(13.))
                    .line_height(px(19.))
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(rgb(t.text))
                    .when(item.mono || !is_revealed, |el| {
                        el.font_family(crate::code_font::family()).text_size(px(12.))
                    })
                    .child(display_val)
                    .into_any_element()
            };

            let mut actions = div().flex().items_center().gap_1().flex_shrink_0();
            if item.secret {
                actions = actions.child(
                    IconButton::new(Icon::Eye, "显示/隐藏")
                        .render()
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            if !this.revealed.remove(&idx) {
                                this.revealed.insert(idx);
                            }
                            cx.notify();
                        })),
                );
            }
            actions = actions.child(
                IconButton::new(
                    if is_copied { Icon::Check } else { Icon::Copy },
                    "复制值",
                )
                .render()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    cx.write_to_clipboard(ClipboardItem::new_string(copy_val.clone()));
                    this.copied_idx = Some(idx);
                    cx.notify();
                    cx.spawn(async move |view, cx| {
                        cx.background_executor()
                            .timer(Duration::from_millis(1200))
                            .await;
                        let _ = view.update(cx, |this, cx| {
                            if this.copied_idx == Some(idx) {
                                this.copied_idx = None;
                                cx.notify();
                            }
                        });
                    })
                    .detach();
                })),
            );

            tiles.push(
                div()
                    .id(("kv-tile", idx))
                    .debug_selector(move || format!("kv-tile-{idx}"))
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .px_3()
                    .py_2()
                    .rounded(px(8.))
                    .border_1()
                    .border_color(rgb(t.border_subtle))
                    .bg(rgb(p.surface))
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .w_full()
                            .min_w_0()
                            .flex()
                            .items_start()
                            .justify_between()
                            .gap_2()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_size(px(11.))
                                    .line_height(px(16.))
                                    .text_color(rgb(t.text_muted))
                                    .child(item.key.clone()),
                            )
                            .child(actions),
                    )
                    .child(div().w_full().min_w_0().flex().items_start().child(value_el)),
            );
        }
        let min_tile_width = kv_min_tile_width(&self.spec.items);
        let max_cols = self.cols.max(1);
        let rows = tiles.len().div_ceil(max_cols).max(1);
        let per_row = tiles.len().div_ceil(rows).max(1);
        let weak = cx.entity().downgrade();
        let mut grid = div()
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .gap_2p5()
            .p_3()
            .on_children_prepainted(move |bounds, _, cx| {
                if let Some(first) = bounds.first() {
                    let w = f32::from(first.size.width);
                    let next_cols = kv_cols_for_width(w, min_tile_width);
                    if w > 0. {
                        let _ = weak.update(cx, |this, cx| {
                            if this.cols != next_cols {
                                this.cols = next_cols;
                                cx.notify();
                            }
                        });
                    }
                }
            });
        let mut iter = tiles.into_iter();
        loop {
            let mut row = div().w_full().min_w_0().flex().flex_shrink_0().gap_2p5();
            let mut count = 0usize;
            for _ in 0..per_row {
                if let Some(tile) = iter.next() {
                    row = row.child(tile);
                    count += 1;
                }
            }
            if count == 0 {
                break;
            }
            grid = grid.child(row);
        }
        frame.child(grid)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_kv_list_with_tones_and_secrets() {
        let source = r#"
title: 生产环境
items:
  - key: 状态
    value: Healthy
    tone: success
  - key: API Token
    value: sk-secret-123
    secret: true
  - key: Region
    value: ap-east-1
    mono: true
"#;
        let spec = parse_kv(source);
        assert_eq!(spec.title.as_deref(), Some("生产环境"));
        assert_eq!(spec.items.len(), 3);
        assert_eq!(spec.items[0].tone, Some(KvTone::Success));
        assert!(spec.items[1].secret);
        assert!(spec.items[2].mono);
    }

    #[test]
    fn parses_bare_kv_lines_and_json() {
        let bare = "title: 服务\nHost: 127.0.0.1\nPort: 8080\n";
        let spec = parse_kv(bare);
        assert_eq!(spec.items.len(), 2);
        assert_eq!(spec.items[0].key, "Host");
        assert_eq!(spec.items[1].value, "8080");

        let json = r#"{"items":[{"key":"Version","value":"0.1.3","mono":true}]}"#;
        let spec = parse_kv(json);
        assert_eq!(spec.items[0].value, "0.1.3");
    }

    #[gpui::test]
    fn long_values_and_tone_badges_wrap_without_overflowing_tile(cx: &mut gpui::TestAppContext) {
        let source = r#"
title: 本会话轨迹关键指标
items:
  - key: 历史工具调用（msg 1~13）
    value: 77 次（成功 62 / 失败 15，失败率 19.5%，包含多次超长重试记录）
  - key: 恢复检查点体积（msg 15 Notice）
    value: 3,370,560 字符（约 337 万字符，含 42 条工具记录与完整回放）
    tone: danger
"#;
        let (_card, window) = cx.add_window_view(|_, _| KvCard::new(source));
        window.simulate_resize(gpui::size(px(640.), px(400.)));
        window.run_until_parked();

        let tile0 = window.debug_bounds("kv-tile-0").unwrap();
        let text0 = window.debug_bounds("kv-value-text-0").unwrap();
        assert!(
            text0.right() <= tile0.right() + px(0.5),
            "plain text overflowed tile: text={text0:?}, tile={tile0:?}"
        );
        assert!(
            text0.size.height > px(24.),
            "expected long plain value to wrap onto multiple lines, got {text0:?}"
        );

        let tile1 = window.debug_bounds("kv-tile-1").unwrap();
        let badge1 = window.debug_bounds("kv-value-badge-1").unwrap();
        assert!(
            badge1.right() <= tile1.right() + px(0.5),
            "tone badge overflowed tile: badge={badge1:?}, tile={tile1:?}"
        );
        assert!(
            badge1.size.height > px(24.),
            "expected long tone badge to wrap onto multiple lines, got {badge1:?}"
        );
    }
}
