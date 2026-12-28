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

/// Detected severity level of a log entry.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LogLevel {
    Error,
    Warn,
    #[default]
    Info,
    Debug,
}

impl LogLevel {
    fn detect(line: &str) -> Self {
        let upper = line.to_ascii_uppercase();
        if upper.contains("[ERROR]") || upper.contains(" ERROR ") || upper.starts_with("ERROR") || upper.contains("PANIC") || upper.contains("FATAL") {
            Self::Error
        } else if upper.contains("[WARN]") || upper.contains(" WARN ") || upper.starts_with("WARN") || upper.contains("WARNING") {
            Self::Warn
        } else if upper.contains("[DEBUG]") || upper.contains(" DEBUG ") || upper.starts_with("DEBUG") || upper.contains("[TRACE]") {
            Self::Debug
        } else {
            Self::Info
        }
    }

    fn badge(self, theme: ThemePreset) -> (&'static str, u32, u32) {
        let t = theme.tokens();
        match self {
            Self::Error => ("ERR", t.danger, t.danger_tint),
            Self::Warn => ("WRN", t.warning, t.warning_tint),
            Self::Info => ("INF", t.accent, t.accent_tint),
            Self::Debug => ("DBG", t.text_muted, t.surface_subtle),
        }
    }
}

/// A parsed log line with optional clickable `path:line` reference.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LogLine {
    pub level: LogLevel,
    pub message: String,
    pub file_ref: Option<String>,
}

/// Parsed specification of a `log` / `logs` fenced block.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LogSpec {
    pub title: Option<String>,
    pub lines: Vec<LogLine>,
}

/// Events emitted by [`LogCard`].
#[derive(Clone, Debug)]
pub enum LogEvent {
    OpenPath(SharedString),
}

fn extract_file_ref(line: &str) -> Option<String> {
    for token in line.split_whitespace() {
        let cleaned = token
            .trim_matches(|c: char| matches!(c, '(' | ')' | '[' | ']' | ',' | ';' | '"' | '\'' | '`'));
        if let Some((path, rest)) = cleaned.split_once(':')
            && path.contains('.')
            && !path.starts_with("http")
            && (path.contains('/') || path.ends_with(".rs") || path.ends_with(".go") || path.ends_with(".ts") || path.ends_with(".js") || path.ends_with(".py"))
        {
            let line_digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
            if !line_digits.is_empty() {
                return Some(format!("{path}#L{line_digits}"));
            }
        }
    }
    None
}

/// Streaming-safe parser for `log` / `logs` fenced blocks.
pub fn parse_logs(source: &str) -> LogSpec {
    let mut title = None;
    let mut lines = Vec::new();
    for raw in source.lines() {
        if lines.is_empty()
            && title.is_none()
            && let Some(rest) = raw.trim().strip_prefix("title:")
        {
            let t = rest.trim().trim_matches('"').trim_matches('\'');
            if !t.is_empty() {
                title = Some(t.to_owned());
                continue;
            }
        }
        if raw.trim().is_empty() {
            continue;
        }
        let level = LogLevel::detect(raw);
        let file_ref = extract_file_ref(raw);
        lines.push(LogLine {
            level,
            message: raw.to_owned(),
            file_ref,
        });
    }
    LogSpec { title, lines }
}

/// Filterable log & stacktrace viewer card with clickable `file:line` jumps.
pub struct LogCard {
    source: String,
    spec: LogSpec,
    err_count: usize,
    warn_count: usize,
    info_count: usize,
    filter: Option<LogLevel>,
    show_all: bool,
    show_source: bool,
    copied: bool,
    theme: Option<ThemePreset>,
    source_editor: Option<Entity<CodeCard>>,
    hovered: bool,
}

impl EventEmitter<LogEvent> for LogCard {}

fn count_log_levels(spec: &LogSpec) -> (usize, usize, usize) {
    let (mut err, mut warn, mut info) = (0usize, 0usize, 0usize);
    for l in &spec.lines {
        match l.level {
            LogLevel::Error => err += 1,
            LogLevel::Warn => warn += 1,
            LogLevel::Info => info += 1,
            LogLevel::Debug => {}
        }
    }
    (err, warn, info)
}

impl LogCard {
    pub fn new(source: impl Into<String>) -> Self {
        let source = source.into();
        let spec = parse_logs(&source);
        let (err_count, warn_count, info_count) = count_log_levels(&spec);
        Self {
            source,
            spec,
            err_count,
            warn_count,
            info_count,
            filter: None,
            show_all: false,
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
            self.spec = parse_logs(&self.source);
            let (err, warn, info) = count_log_levels(&self.spec);
            self.err_count = err;
            self.warn_count = warn;
            self.info_count = info;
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

impl Render for LogCard {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = crate::theme::resolve_theme(self.theme, cx);
        let t = theme.tokens();
        let p = theme.palette();
        let has_editor = self.source_editor.is_some();
        let has_custom_title = self.spec.title.is_some();
        let show_chrome = self.hovered || self.show_source;

        let (err_count, warn_count, info_count) =
            (self.err_count, self.warn_count, self.info_count);

        let mut filters = div().flex().items_center().gap_1();
        for (level, label, count, fg, bg) in [
            (Some(LogLevel::Error), "ERR", err_count, t.danger, t.danger_tint),
            (Some(LogLevel::Warn), "WRN", warn_count, t.warning, t.warning_tint),
            (Some(LogLevel::Info), "INF", info_count, t.accent, t.accent_tint),
        ] {
            if count == 0 {
                continue;
            }
            let active = self.filter == level;
            filters = filters.child(
                div()
                    .id(SharedString::from(format!("log-filter-{label}")))
                    .h(px(20.))
                    .px_1p5()
                    .rounded(px(5.))
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .gap_1()
                    .font_family(crate::code_font::family())
                    .text_size(px(10.))
                    .text_color(rgb(if active { fg } else { t.text_muted }))
                    .bg(if active { rgb(bg) } else { rgb(t.surface_subtle) })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.filter = if this.filter == level { None } else { level };
                        cx.notify();
                    }))
                    .child(format!("{label} {count}")),
            );
        }

        let mut controls = div()
            .flex()
            .items_center()
            .gap_1p5()
            .when(!show_chrome, |el| el.opacity(0.));
        if has_editor {
            let toggle_entity = cx.entity();
            let toggle_label = if self.show_source { "日志" } else { "源码" };
            controls = controls.child(
                div()
                    .id("log-source-toggle")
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
                "复制日志",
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
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .when(!show_chrome && !has_custom_title, |el| el.opacity(0.))
                            .child(Icon::Code.render(14.).text_color(rgb(t.text_muted)))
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
                                            .unwrap_or_else(|| "日志输出".to_owned()),
                                    ),
                            ),
                    )
                    .child(filters),
            )
            .child(controls);

        let frame = div()
            .id("glass-log-card")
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

        const MAX_VISIBLE_ROWS: usize = 80;
        let mut list = div().w_full().flex().flex_col().gap(px(2.)).p_2p5();
        let mut rendered = 0usize;
        let mut total_matching = 0usize;
        for (idx, line) in self.spec.lines.iter().enumerate() {
            if let Some(f) = self.filter
                && line.level != f
            {
                continue;
            }
            total_matching += 1;
            if !self.show_all && rendered >= MAX_VISIBLE_ROWS {
                continue;
            }
            rendered += 1;
            let (tag, fg, bg) = line.level.badge(theme);
            let file_chip = line.file_ref.clone().map(|target| {
                let label = target.clone();
                let target_ss: SharedString = target.into();
                div()
                    .id(("log-ref", idx))
                    .flex_shrink_0()
                    .px_1p5()
                    .py(px(1.))
                    .rounded(px(4.))
                    .border_1()
                    .border_color(rgb(t.border_subtle))
                    .bg(rgb(p.surface))
                    .cursor_pointer()
                    .hover(|s| s.border_color(rgb(t.accent)))
                    .font_family(crate::code_font::family())
                    .text_size(px(10.))
                    .text_color(rgb(t.accent))
                    .on_click(cx.listener(move |_, _, _, cx| {
                        cx.stop_propagation();
                        cx.emit(LogEvent::OpenPath(target_ss.clone()));
                    }))
                    .child(label)
            });

            list = list.child(
                div()
                    .w_full()
                    .px_2()
                    .py(px(3.))
                    .rounded(px(5.))
                    .when(line.level == LogLevel::Error, |el| {
                        el.bg(rgba((t.danger << 8) | 0x10))
                    })
                    .when(line.level == LogLevel::Warn, |el| {
                        el.bg(rgba((t.warning << 8) | 0x10))
                    })
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .flex_shrink_0()
                            .px_1()
                            .py(px(0.5))
                            .rounded(px(3.))
                            .bg(rgb(bg))
                            .font_family(crate::code_font::family())
                            .text_size(px(10.))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(rgb(fg))
                            .child(tag),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .font_family(crate::code_font::family())
                            .text_size(px(11.5))
                            .line_height(px(17.))
                            .text_color(rgb(t.text))
                            .child(line.message.clone()),
                    )
                    .when_some(file_chip, |el, chip| el.child(chip)),
            );
        }

        if !self.show_all && total_matching > MAX_VISIBLE_ROWS {
            let remaining = total_matching - MAX_VISIBLE_ROWS;
            list = list.child(
                div()
                    .id("log-expand-all")
                    .mt_1()
                    .h(px(26.))
                    .rounded(px(6.))
                    .bg(rgb(t.surface_subtle))
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(11.))
                    .text_color(rgb(t.accent))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.show_all = true;
                        cx.notify();
                    }))
                    .child(format!("展开剩余 {remaining} 行")),
            );
        }

        frame.child(list)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_log_levels_and_file_refs() {
        let source = "title: 服务日志\n[INFO] server started\n[WARN] slow query 120ms\n[ERROR] panic at src/main.rs:42\n";
        let spec = parse_logs(source);
        assert_eq!(spec.title.as_deref(), Some("服务日志"));
        assert_eq!(spec.lines.len(), 3);
        assert_eq!(spec.lines[0].level, LogLevel::Info);
        assert_eq!(spec.lines[1].level, LogLevel::Warn);
        assert_eq!(spec.lines[2].level, LogLevel::Error);
        assert_eq!(spec.lines[2].file_ref.as_deref(), Some("src/main.rs#L42"));
    }
}
