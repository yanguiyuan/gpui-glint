use std::time::Duration;

use super::{CodeCard, Icon, IconButton};
use crate::theme::ThemePreset;
use gpui::prelude::FluentBuilder;
use gpui::{
    ClipboardItem, Context, Entity, EventEmitter, InteractiveElement, IntoElement, MouseButton,
    ParentElement, Render, SharedString, StatefulInteractiveElement, Styled, Window, div, px, rgb,
    rgba,
};
use serde::Deserialize;

/// Status of an individual step in [`StepsCard`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum StepStatus {
    Done,
    Current,
    #[default]
    Pending,
    Warning,
}

impl StepStatus {
    fn from_str(raw: &str) -> Self {
        let mut buf = [0u8; 32];
        match crate::ascii::lower_stack(raw.trim(), &mut buf) {
            Some("done" | "ok" | "success" | "completed") => Self::Done,
            Some("current" | "active" | "running") => Self::Current,
            Some("warn" | "warning") => Self::Warning,
            _ => Self::Pending,
        }
    }

    fn colors(self, theme: ThemePreset) -> (u32, u32) {
        let t = theme.tokens();
        match self {
            Self::Done => (t.success, t.success_tint),
            Self::Current => (t.accent, t.accent_tint),
            Self::Warning => (t.warning, t.warning_tint),
            Self::Pending => (t.text_muted, t.surface_subtle),
        }
    }
}

/// A single actionable step in a [`StepsCard`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StepItem {
    pub title: String,
    pub detail: Option<String>,
    pub command: Option<String>,
    pub expected: Option<String>,
    pub status: StepStatus,
}

/// Parsed specification of a `steps` fenced block.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StepsSpec {
    pub title: Option<String>,
    pub steps: Vec<StepItem>,
}

#[derive(Deserialize)]
struct JsonStepItem {
    #[serde(default)]
    title: String,
    #[serde(default)]
    detail: Option<String>,
    #[serde(default)]
    command: Option<String>,
    #[serde(default)]
    expected: Option<String>,
    #[serde(default)]
    status: Option<String>,
}

#[derive(Deserialize)]
struct JsonStepsSpec {
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    steps: Vec<JsonStepItem>,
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

/// Streaming-safe parser for `steps` fenced blocks.
pub fn parse_steps(source: &str) -> StepsSpec {
    let trimmed = source.trim();
    if trimmed.is_empty() {
        return StepsSpec::default();
    }
    if trimmed.starts_with('{')
        && let Ok(raw) = serde_json::from_str::<JsonStepsSpec>(trimmed)
    {
        return StepsSpec {
            title: raw.title,
            steps: raw
                .steps
                .into_iter()
                .map(|s| StepItem {
                    title: s.title,
                    detail: s.detail,
                    command: s.command,
                    expected: s.expected,
                    status: s
                        .status
                        .as_deref()
                        .map(StepStatus::from_str)
                        .unwrap_or_default(),
                })
                .filter(|s| !s.title.is_empty() || s.command.is_some())
                .collect(),
        };
    }

    let mut spec = StepsSpec::default();
    let mut current: Option<StepItem> = None;
    let mut in_steps = false;

    for raw_line in source.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.eq_ignore_ascii_case("steps:") || line.eq_ignore_ascii_case("items:") {
            in_steps = true;
            continue;
        }
        if let Some(after_dash) = line.strip_prefix("- ") {
            in_steps = true;
            flush_step(&mut spec, &mut current);
            let mut item = StepItem::default();
            if !apply_step_kv(&mut item, after_dash) {
                item.title = unquote(after_dash);
            }
            current = Some(item);
            continue;
        }
        if in_steps
            && let Some(item) = current.as_mut()
        {
            apply_step_kv(item, line);
            continue;
        }
        if let Some((k, v)) = line.split_once(':')
            && k.trim().eq_ignore_ascii_case("title")
        {
            let t = unquote(v);
            if !t.is_empty() {
                spec.title = Some(t);
            }
        }
    }

    flush_step(&mut spec, &mut current);
    spec
}

fn flush_step(spec: &mut StepsSpec, current: &mut Option<StepItem>) {
    if let Some(item) = current.take()
        && (!item.title.is_empty() || item.command.is_some())
    {
        spec.steps.push(item);
    }
}

fn apply_step_kv(item: &mut StepItem, line: &str) -> bool {
    let Some((k, v)) = line.split_once(':') else {
        return false;
    };
    let mut key_buf = [0u8; 32];
    let val = unquote(v);
    match crate::ascii::lower_stack(k.trim(), &mut key_buf) {
        Some("title" | "name" | "step") => item.title = val,
        Some("detail" | "desc" | "note") => {
            if !val.is_empty() {
                item.detail = Some(val);
            }
        }
        Some("command" | "cmd" | "run") => {
            if !val.is_empty() {
                item.command = Some(val);
            }
        }
        Some("expected" | "expect" | "verify") => {
            if !val.is_empty() {
                item.expected = Some(val);
            }
        }
        Some("status" | "state") => item.status = StepStatus::from_str(&val),
        _ => return false,
    }
    true
}

/// Events emitted by [`StepsCard`].
#[derive(Clone, Debug)]
pub enum StepsEvent {
    RunCommand(SharedString),
}

/// Numbered step-by-step runbook card with per-step copyable commands.
pub struct StepsCard {
    source: String,
    spec: StepsSpec,
    show_source: bool,
    copied_step: Option<usize>,
    copied_all: bool,
    theme: Option<ThemePreset>,
    source_editor: Option<Entity<CodeCard>>,
    hovered: bool,
}

impl EventEmitter<StepsEvent> for StepsCard {}

impl StepsCard {
    pub fn new(source: impl Into<String>) -> Self {
        let source = source.into();
        let spec = parse_steps(&source);
        Self {
            source,
            spec,
            show_source: false,
            copied_step: None,
            copied_all: false,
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
            self.spec = parse_steps(&self.source);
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

    pub fn spec(&self) -> &StepsSpec {
        &self.spec
    }
}

impl Render for StepsCard {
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
            let toggle_label = if self.show_source { "步骤" } else { "源码" };
            controls = controls.child(
                div()
                    .id("steps-card-source-toggle")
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
                "复制步骤源码",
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
                    .child(Icon::List.render(14.).text_color(rgb(t.text_muted)))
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
                                    .unwrap_or_else(|| "操作步骤".to_owned()),
                            ),
                    ),
            )
            .child(controls);

        let frame = div()
            .id("glass-steps-card")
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

        if self.spec.steps.is_empty() {
            return frame.child(
                div()
                    .p_3()
                    .font_family(crate::code_font::family())
                    .text_size(px(12.))
                    .text_color(rgb(t.text_muted))
                    .child(if self.source.trim().is_empty() {
                        "暂无步骤".to_owned()
                    } else {
                        self.source.trim().to_owned()
                    }),
            );
        }

        let count = self.spec.steps.len();
        let mut body = div().w_full().flex().flex_col().p_4();
        for (idx, step) in self.spec.steps.iter().enumerate() {
            let is_last = idx + 1 == count;
            let (fg, bg) = step.status.colors(theme);
            let badge = div()
                .size(px(22.))
                .rounded_full()
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_center()
                .bg(rgb(bg))
                .border_1()
                .border_color(rgb(if step.status == StepStatus::Pending {
                    t.border_subtle
                } else {
                    fg
                }))
                .text_size(px(11.))
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(rgb(fg))
                .child(if step.status == StepStatus::Done {
                    Icon::Check.render(12.).text_color(rgb(fg)).into_any_element()
                } else {
                    format!("{}", idx + 1).into_any_element()
                });

            let mut content = div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap_1p5()
                .pb(if is_last { px(0.) } else { px(16.) })
                .child(
                    div()
                        .pt(px(1.))
                        .line_height(px(20.))
                        .text_size(px(13.))
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(rgb(t.text))
                        .child(step.title.clone()),
                );

            if let Some(detail) = &step.detail {
                content = content.child(
                    div()
                        .text_size(px(12.))
                        .line_height(px(19.))
                        .text_color(rgb(t.text_secondary))
                        .child(detail.clone()),
                );
            }

            if let Some(cmd) = step.command.clone() {
                let is_copied = self.copied_step == Some(idx);
                let cmd_for_copy = cmd.clone();
                let cmd_for_run: SharedString = cmd.clone().into();
                content = content.child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .pl_3()
                        .pr_1p5()
                        .py_1()
                        .rounded(px(7.))
                        .border_1()
                        .border_color(rgb(t.border_subtle))
                        .bg(rgb(t.surface_subtle))
                        .child(
                            div()
                                .min_w_0()
                                .flex_1()
                                .font_family(crate::code_font::family())
                                .text_size(px(12.))
                                .text_color(rgb(t.text))
                                .child(cmd),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_1()
                                .flex_shrink_0()
                                .child(
                                    div()
                                        .id(("step-run-btn", idx))
                                        .h(px(22.))
                                        .px_2()
                                        .rounded(px(5.))
                                        .cursor_pointer()
                                        .bg(rgb(t.accent_tint))
                                        .text_size(px(10.))
                                        .font_weight(gpui::FontWeight::MEDIUM)
                                        .text_color(rgb(t.accent))
                                        .flex()
                                        .items_center()
                                        .gap_1()
                                        .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                            cx.stop_propagation()
                                        })
                                        .on_click(cx.listener(move |_, _, _, cx| {
                                            cx.stop_propagation();
                                            cx.emit(StepsEvent::RunCommand(cmd_for_run.clone()));
                                        }))
                                        .child(Icon::Play.render(10.).text_color(rgb(t.accent)))
                                        .child("运行"),
                                )
                                .child(
                                    IconButton::new(
                                        if is_copied { Icon::Check } else { Icon::Copy },
                                        "复制命令",
                                    )
                                    .render()
                                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                        cx.stop_propagation()
                                    })
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        cx.stop_propagation();
                                        cx.write_to_clipboard(ClipboardItem::new_string(
                                            cmd_for_copy.clone(),
                                        ));
                                        this.copied_step = Some(idx);
                                        cx.notify();
                                        cx.spawn(async move |view, cx| {
                                            cx.background_executor()
                                                .timer(Duration::from_millis(1200))
                                                .await;
                                            let _ = view.update(cx, |this, cx| {
                                                if this.copied_step == Some(idx) {
                                                    this.copied_step = None;
                                                    cx.notify();
                                                }
                                            });
                                        })
                                        .detach();
                                    })),
                                ),
                        ),
                );
            }

            if let Some(expected) = &step.expected {
                content = content.child(
                    div()
                        .text_size(px(11.))
                        .text_color(rgb(t.text_muted))
                        .child(format!("预期：{expected}")),
                );
            }

            body = body.child(
                div()
                    .w_full()
                    .flex()
                    .items_stretch()
                    .gap_3()
                    .child(
                        div()
                            .w(px(22.))
                            .flex_shrink_0()
                            .flex()
                            .flex_col()
                            .items_center()
                            .child(badge)
                            .when(!is_last, |el| {
                                el.child(
                                    div()
                                        .flex_1()
                                        .w(px(1.5))
                                        .mt(px(4.))
                                        .bg(rgb(t.border_subtle)),
                                )
                            }),
                    )
                    .child(content),
            );
        }

        frame.child(body)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_yaml_steps_with_commands_and_statuses() {
        let source = r#"
title: 部署流程
steps:
  - title: 构建产物
    status: done
    command: cargo build --release
    expected: 生成 target/release/glint
  - title: 运行检查
    status: current
    detail: 确保所有集成测试通过
    command: cargo test --workspace
"#;
        let spec = parse_steps(source);
        assert_eq!(spec.title.as_deref(), Some("部署流程"));
        assert_eq!(spec.steps.len(), 2);
        assert_eq!(spec.steps[0].status, StepStatus::Done);
        assert_eq!(
            spec.steps[0].command.as_deref(),
            Some("cargo build --release")
        );
        assert_eq!(spec.steps[1].status, StepStatus::Current);
    }

    #[test]
    fn parses_json_and_streaming_partial_steps() {
        let json = r#"{"steps":[{"title":"Step 1","command":"ls","status":"ok"}]}"#;
        let spec = parse_steps(json);
        assert_eq!(spec.steps[0].status, StepStatus::Done);

        let partial = "steps:\n  - title: 第一步\n  - title: ";
        let spec = parse_steps(partial);
        assert_eq!(spec.steps.len(), 1);
    }
}
