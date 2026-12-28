use std::time::Duration;

use super::{CodeCard, Icon, IconButton};
use crate::theme::ThemePreset;
use gpui::prelude::FluentBuilder;
use gpui::{
    ClipboardItem, Context, Entity, InteractiveElement, IntoElement, MouseButton, ParentElement,
    Render, StatefulInteractiveElement, Styled, Window, div, px, rgb, rgba,
};
use serde::Deserialize;

/// A single stage in [`FunnelCard`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FunnelStage {
    pub label: String,
    pub value: f64,
    pub note: Option<String>,
}

/// Parsed specification of a `funnel` fenced block.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FunnelSpec {
    pub title: Option<String>,
    pub unit: Option<String>,
    pub stages: Vec<FunnelStage>,
}

#[derive(Deserialize)]
struct JsonFunnelStage {
    label: String,
    value: f64,
    #[serde(default)]
    note: Option<String>,
}

#[derive(Deserialize)]
struct JsonFunnelSpec {
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    unit: Option<String>,
    #[serde(default)]
    stages: Vec<JsonFunnelStage>,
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

/// Streaming-safe parser for `funnel` fenced blocks.
pub fn parse_funnel(source: &str) -> FunnelSpec {
    let trimmed = source.trim();
    if trimmed.is_empty() {
        return FunnelSpec::default();
    }
    if trimmed.starts_with('{')
        && let Ok(raw) = serde_json::from_str::<JsonFunnelSpec>(trimmed)
    {
        return FunnelSpec {
            title: raw.title,
            unit: raw.unit,
            stages: raw
                .stages
                .into_iter()
                .filter(|s| s.value.is_finite())
                .map(|s| FunnelStage {
                    label: s.label,
                    value: s.value,
                    note: s.note,
                })
                .collect(),
        };
    }

    let mut spec = FunnelSpec::default();
    let mut current: Option<FunnelStage> = None;
    let mut in_stages = false;

    for raw_line in source.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.eq_ignore_ascii_case("stages:") || line.eq_ignore_ascii_case("items:") {
            in_stages = true;
            continue;
        }
        if let Some(after_dash) = line.strip_prefix("- ") {
            in_stages = true;
            if let Some(stage) = current.take()
                && !stage.label.is_empty()
            {
                spec.stages.push(stage);
            }
            let mut stage = FunnelStage::default();
            if let Some((k, v)) = after_dash.split_once(':') {
                let mut key_buf = [0u8; 32];
                if matches!(
                    crate::ascii::lower_stack(k.trim(), &mut key_buf),
                    Some("label" | "name")
                ) {
                    stage.label = unquote(v);
                } else if let Ok(val) = v.trim().parse::<f64>()
                    && val.is_finite()
                {
                    stage.label = unquote(k);
                    stage.value = val;
                }
            }
            current = Some(stage);
            continue;
        }
        if in_stages
            && let Some(stage) = current.as_mut()
            && let Some((k, v)) = line.split_once(':')
        {
            let mut key_buf = [0u8; 32];
            match crate::ascii::lower_stack(k.trim(), &mut key_buf) {
                Some("label" | "name") => stage.label = unquote(v),
                Some("value" | "count") => {
                    if let Ok(val) = v.trim().parse::<f64>()
                        && val.is_finite()
                    {
                        stage.value = val;
                    }
                }
                Some("note" | "desc") => {
                    let n = unquote(v);
                    if !n.is_empty() {
                        stage.note = Some(n);
                    }
                }
                _ => {}
            }
            continue;
        }
        if let Some((k, v)) = line.split_once(':') {
            let mut key_buf = [0u8; 32];
            match crate::ascii::lower_stack(k.trim(), &mut key_buf) {
                Some("title") => {
                    let t = unquote(v);
                    if !t.is_empty() {
                        spec.title = Some(t);
                    }
                }
                Some("unit") => {
                    let u = unquote(v);
                    if !u.is_empty() {
                        spec.unit = Some(u);
                    }
                }
                _ => {}
            }
        }
    }

    if let Some(stage) = current
        && !stage.label.is_empty()
    {
        spec.stages.push(stage);
    }
    spec
}

fn fmt_val(v: f64) -> String {
    if v.abs() >= 10_000. {
        format!("{:.1}k", v / 1_000.)
    } else if (v - v.round()).abs() < 0.01 {
        format!("{}", v.round() as i64)
    } else {
        format!("{v:.1}")
    }
}

/// Proportional funnel / budget breakdown card showing step-over-step conversion.
pub struct FunnelCard {
    source: String,
    spec: FunnelSpec,
    show_source: bool,
    copied: bool,
    theme: Option<ThemePreset>,
    source_editor: Option<Entity<CodeCard>>,
    hovered: bool,
}

impl FunnelCard {
    pub fn new(source: impl Into<String>) -> Self {
        let source = source.into();
        let spec = parse_funnel(&source);
        Self {
            source,
            spec,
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
            self.spec = parse_funnel(&self.source);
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

impl Render for FunnelCard {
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
            let toggle_label = if self.show_source { "漏斗" } else { "源码" };
            controls = controls.child(
                div()
                    .id("funnel-source-toggle")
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
                "复制漏斗源码",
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
                    .child(Icon::Filter.render(14.).text_color(rgb(t.text_muted)))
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
                                    .unwrap_or_else(|| "转化漏斗".to_owned()),
                            ),
                    ),
            )
            .child(controls);

        let frame = div()
            .id("glass-funnel-card")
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

        if self.spec.stages.is_empty() {
            return frame.child(
                div()
                    .p_3()
                    .font_family(crate::code_font::family())
                    .text_size(px(12.))
                    .text_color(rgb(t.text_muted))
                    .child(if self.source.trim().is_empty() {
                        "暂无漏斗数据".to_owned()
                    } else {
                        self.source.trim().to_owned()
                    }),
            );
        }

        let max_v = self
            .spec
            .stages
            .iter()
            .map(|s| s.value.max(0.))
            .fold(0.0_f64, f64::max)
            .max(1e-6);
        let first_v = self.spec.stages[0].value.max(0.).max(1e-6);
        let unit = self.spec.unit.clone().unwrap_or_default();

        let mut body = div().w_full().flex().flex_col().gap_2().p_4();
        for (idx, stage) in self.spec.stages.iter().enumerate() {
            let ratio = (stage.value.max(0.) / max_v).clamp(0.04, 1.) as f32;
            let total_pct = (stage.value.max(0.) / first_v * 100.).clamp(0., 999.);
            let step_conv = if idx > 0 {
                let prev = self.spec.stages[idx - 1].value.max(0.);
                (prev > 0.).then(|| stage.value.max(0.) / prev * 100.)
            } else {
                None
            };
            let alpha = (0xe8u32).saturating_sub((idx as u32) * 24).max(0x60);

            body = body.child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(
                        div()
                            .w(px(120.))
                            .flex_shrink_0()
                            .truncate()
                            .text_size(px(12.))
                            .text_color(rgb(t.text))
                            .child(stage.label.clone()),
                    )
                    .child(
                        div()
                            .flex_1()
                            .h(px(22.))
                            .rounded(px(5.))
                            .bg(rgb(t.surface_subtle))
                            .flex()
                            .items_center()
                            .justify_center()
                            .overflow_hidden()
                            .child(
                                div()
                                    .h_full()
                                    .w(gpui::relative(ratio))
                                    .rounded(px(5.))
                                    .bg(rgba((t.accent << 8) | alpha)),
                            ),
                    )
                    .child(
                        div()
                            .w(px(130.))
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .justify_end()
                            .gap_1p5()
                            .font_family(crate::code_font::family())
                            .text_size(px(11.))
                            .child(
                                div()
                                    .text_color(rgb(t.text))
                                    .child(format!("{}{unit}", fmt_val(stage.value))),
                            )
                            .child(
                                div()
                                    .text_color(rgb(t.text_muted))
                                    .child(format!("{total_pct:.0}%")),
                            )
                            .when_some(step_conv, |el, conv| {
                                el.child(
                                    div()
                                        .px_1()
                                        .rounded(px(4.))
                                        .bg(rgb(t.surface_subtle))
                                        .text_size(px(10.))
                                        .text_color(rgb(if conv >= 50. {
                                            t.success
                                        } else {
                                            t.warning
                                        }))
                                        .child(format!("↓{conv:.0}%")),
                                )
                            }),
                    ),
            );
        }

        frame.child(body)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_yaml_and_json_funnel() {
        let yaml = "title: 请求漏斗\nstages:\n  - 入口流量: 10000\n  - 通过鉴权: 8200\n  - 命中缓存: 5400\n";
        let spec = parse_funnel(yaml);
        assert_eq!(spec.stages.len(), 3);
        assert_eq!(spec.stages[1].value, 8200.);

        let json = r#"{"stages":[{"label":"Visit","value":100},{"label":"Buy","value":12}]}"#;
        let spec = parse_funnel(json);
        assert_eq!(spec.stages[1].label, "Buy");
    }
}
