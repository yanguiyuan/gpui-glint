use std::time::Duration;

use super::{CodeCard, Icon, IconButton};
use crate::theme::ThemePreset;
use gpui::prelude::FluentBuilder;
use gpui::{
    ClipboardItem, Context, Entity, InteractiveElement, IntoElement, MouseButton, ObjectFit,
    ParentElement, Render, StatefulInteractiveElement, Styled, StyledImage, Window, div, img, px,
    rgb, rgba,
};
use serde::Deserialize;

/// Parsed specification of a `before-after` / `diff-image` fenced block.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BeforeAfterSpec {
    pub title: Option<String>,
    pub before_label: String,
    pub after_label: String,
    pub before_src: String,
    pub after_src: String,
}

#[derive(Deserialize)]
struct JsonBeforeAfterSpec {
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    before_label: Option<String>,
    #[serde(default)]
    after_label: Option<String>,
    #[serde(default)]
    before: String,
    #[serde(default)]
    after: String,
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

/// Streaming-safe parser for `before-after` / `diff-image` fenced blocks.
pub fn parse_before_after(source: &str) -> BeforeAfterSpec {
    let trimmed = source.trim();
    if trimmed.is_empty() {
        return BeforeAfterSpec::default();
    }
    if trimmed.starts_with('{')
        && let Ok(raw) = serde_json::from_str::<JsonBeforeAfterSpec>(trimmed)
    {
        return BeforeAfterSpec {
            title: raw.title,
            before_label: raw.before_label.unwrap_or_else(|| "优化前".to_owned()),
            after_label: raw.after_label.unwrap_or_else(|| "优化后".to_owned()),
            before_src: raw.before,
            after_src: raw.after,
        };
    }

    let mut spec = BeforeAfterSpec {
        before_label: "优化前".to_owned(),
        after_label: "优化后".to_owned(),
        ..Default::default()
    };
    for raw in source.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some((k, v)) = line.split_once(':') {
            let val = unquote(v);
            let mut key_buf = [0u8; 32];
            match crate::ascii::lower_stack(k.trim(), &mut key_buf) {
                Some("title") => {
                    if !val.is_empty() {
                        spec.title = Some(val);
                    }
                }
                Some("before" | "before_src" | "old") => spec.before_src = val,
                Some("after" | "after_src" | "new") => spec.after_src = val,
                Some("before_label") => {
                    if !val.is_empty() {
                        spec.before_label = val;
                    }
                }
                Some("after_label") => {
                    if !val.is_empty() {
                        spec.after_label = val;
                    }
                }
                _ => {}
            }
        }
    }
    spec
}

/// Side-by-side split image comparison card with adjustable ratio (`25% / 50% / 75%`).
pub struct BeforeAfterCard {
    source: String,
    spec: BeforeAfterSpec,
    ratio: f32,
    show_source: bool,
    copied: bool,
    theme: Option<ThemePreset>,
    source_editor: Option<Entity<CodeCard>>,
    hovered: bool,
}

impl BeforeAfterCard {
    pub fn new(source: impl Into<String>) -> Self {
        let source = source.into();
        let spec = parse_before_after(&source);
        Self {
            source,
            spec,
            ratio: 0.5,
            show_source: false,
            copied: false,
            theme: None,
            source_editor: None,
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
            self.spec = parse_before_after(&self.source);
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
}

impl Render for BeforeAfterCard {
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
        for pct in [25usize, 50, 75] {
            let target = pct as f32 / 100.;
            let active = (self.ratio - target).abs() < 0.05;
            controls = controls.child(
                div()
                    .id(("ba-ratio", pct))
                    .h(px(22.))
                    .px_1p5()
                    .rounded(px(5.))
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .font_family(crate::code_font::family())
                    .text_size(px(10.))
                    .text_color(rgb(if active { t.accent } else { t.text_muted }))
                    .bg(rgb(if active {
                        t.accent_tint
                    } else {
                        t.surface_hover
                    }))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.ratio = target;
                        cx.notify();
                    }))
                    .child(format!("{pct}%")),
            );
        }
        if has_editor {
            let toggle_entity = cx.entity();
            let toggle_label = if self.show_source { "对比" } else { "源码" };
            controls = controls.child(
                div()
                    .id("ba-source-toggle")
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
                "复制对比源码",
            )
            .render()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(|this, _, _, cx| {
                cx.stop_propagation();
                cx.write_to_clipboard(ClipboardItem::new_string(this.source.clone()));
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
                    .child(Icon::ImageGroup.render(14.).text_color(rgb(t.text_muted)))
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
                                    .unwrap_or_else(|| "图片前后对比".to_owned()),
                            ),
                    ),
            )
            .child(controls);

        let frame = div()
            .id("glass-before-after-card")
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

        let left_pct = self.ratio.clamp(0.05, 0.95);
        let right_pct = 1. - left_pct;

        let stage = div()
            .w_full()
            .h(px(220.))
            .p_3()
            .child(
                div()
                    .size_full()
                    .rounded(px(8.))
                    .border_1()
                    .border_color(rgb(t.border_subtle))
                    .overflow_hidden()
                    .relative()
                    .flex()
                    .child(
                        div()
                            .h_full()
                            .w(gpui::relative(left_pct))
                            .overflow_hidden()
                            .bg(rgb(t.surface_subtle))
                            .flex()
                            .items_center()
                            .justify_center()
                            .when(!self.spec.before_src.is_empty(), |el| {
                                el.child(
                                    img(self.spec.before_src.clone())
                                        .size_full()
                                        .object_fit(ObjectFit::Cover),
                                )
                            })
                            .child(
                                div()
                                    .absolute()
                                    .top_2()
                                    .left_2()
                                    .px_2()
                                    .py(px(2.))
                                    .rounded(px(5.))
                                    .bg(rgba(0x00000088))
                                    .text_size(px(11.))
                                    .text_color(rgb(0xffffff))
                                    .child(self.spec.before_label.clone()),
                            ),
                    )
                    .child(div().w(px(2.)).h_full().bg(rgb(t.accent)).flex_shrink_0())
                    .child(
                        div()
                            .h_full()
                            .w(gpui::relative(right_pct))
                            .overflow_hidden()
                            .bg(rgb(t.accent_tint))
                            .flex()
                            .items_center()
                            .justify_center()
                            .when(!self.spec.after_src.is_empty(), |el| {
                                el.child(
                                    img(self.spec.after_src.clone())
                                        .size_full()
                                        .object_fit(ObjectFit::Cover),
                                )
                            })
                            .child(
                                div()
                                    .absolute()
                                    .top_2()
                                    .right_2()
                                    .px_2()
                                    .py(px(2.))
                                    .rounded(px(5.))
                                    .bg(rgba(0x00000088))
                                    .text_size(px(11.))
                                    .text_color(rgb(0xffffff))
                                    .child(self.spec.after_label.clone()),
                            ),
                    ),
            );

        frame.child(stage)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_yaml_and_json_before_after() {
        let yaml = "title: UI 改版\nbefore_label: 旧版\nafter_label: 新版\nbefore: old.png\nafter: new.png\n";
        let spec = parse_before_after(yaml);
        assert_eq!(spec.title.as_deref(), Some("UI 改版"));
        assert_eq!(spec.before_label, "旧版");
        assert_eq!(spec.after_src, "new.png");

        let json = r#"{"before":"a.png","after":"b.png"}"#;
        let spec = parse_before_after(json);
        assert_eq!(spec.before_src, "a.png");
    }
}
