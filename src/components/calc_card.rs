use std::collections::HashMap;
use std::time::Duration;

use super::{CodeCard, Icon, IconButton};
use crate::theme::ThemePreset;
use gpui::prelude::FluentBuilder;
use gpui::{
    ClipboardItem, Context, Entity, InteractiveElement, IntoElement, MouseButton, ParentElement,
    Render, SharedString, StatefulInteractiveElement, Styled, Window, div, px, rgb, rgba,
};
use serde::Deserialize;

/// Interactive numeric input parameter for [`CalcCard`].
#[derive(Clone, Debug, PartialEq)]
pub struct CalcInput {
    pub id: String,
    pub label: String,
    pub value: f64,
    pub min: f64,
    pub max: f64,
    pub step: f64,
    pub unit: Option<String>,
}

/// Formula-derived output KPI for [`CalcCard`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CalcOutput {
    pub label: String,
    pub expr: String,
    pub unit: Option<String>,
}

/// Parsed specification of a `calc` fenced block.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CalcSpec {
    pub title: Option<String>,
    pub inputs: Vec<CalcInput>,
    pub outputs: Vec<CalcOutput>,
}

#[derive(Deserialize)]
struct JsonCalcInput {
    id: String,
    #[serde(default)]
    label: String,
    value: f64,
    #[serde(default)]
    min: f64,
    #[serde(default = "default_max")]
    max: f64,
    #[serde(default = "default_step")]
    step: f64,
    #[serde(default)]
    unit: Option<String>,
}

fn default_max() -> f64 {
    100.
}
fn default_step() -> f64 {
    1.
}

#[derive(Deserialize)]
struct JsonCalcOutput {
    label: String,
    expr: String,
    #[serde(default)]
    unit: Option<String>,
}

#[derive(Deserialize)]
struct JsonCalcSpec {
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    inputs: Vec<JsonCalcInput>,
    #[serde(default)]
    outputs: Vec<JsonCalcOutput>,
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

/// Safe recursive-descent arithmetic evaluator (`+ - * / ^ ()` + variable names).
pub fn eval_expr(expr: &str, vars: &HashMap<String, f64>) -> Option<f64> {
    let tokens = tokenize(expr)?;
    let mut pos = 0usize;
    let val = parse_add(&tokens, &mut pos, vars)?;
    if pos == tokens.len() && val.is_finite() {
        Some(val)
    } else {
        None
    }
}

#[derive(Clone, Debug)]
enum Tok {
    Num(f64),
    Ident(String),
    Op(char),
    LParen,
    RParen,
}

fn tokenize(input: &str) -> Option<Vec<Tok>> {
    let mut out = Vec::new();
    let mut chars = input.chars().peekable();
    while let Some(&ch) = chars.peek() {
        if ch.is_whitespace() {
            chars.next();
        } else if ch.is_ascii_digit() || ch == '.' {
            let mut s = String::new();
            while let Some(&c) = chars.peek() {
                if c.is_ascii_digit() || c == '.' {
                    s.push(c);
                    chars.next();
                } else {
                    break;
                }
            }
            out.push(Tok::Num(s.parse().ok()?));
        } else if ch.is_ascii_alphabetic() || ch == '_' {
            let mut s = String::new();
            while let Some(&c) = chars.peek() {
                if c.is_ascii_alphanumeric() || c == '_' {
                    s.push(c);
                    chars.next();
                } else {
                    break;
                }
            }
            out.push(Tok::Ident(s));
        } else if matches!(ch, '+' | '-' | '*' | '/' | '^') {
            out.push(Tok::Op(ch));
            chars.next();
        } else if ch == '(' {
            out.push(Tok::LParen);
            chars.next();
        } else if ch == ')' {
            out.push(Tok::RParen);
            chars.next();
        } else {
            return None;
        }
    }
    Some(out)
}

fn parse_add(tokens: &[Tok], pos: &mut usize, vars: &HashMap<String, f64>) -> Option<f64> {
    let mut left = parse_mul(tokens, pos, vars)?;
    while let Some(Tok::Op(op @ ('+' | '-'))) = tokens.get(*pos) {
        *pos += 1;
        let right = parse_mul(tokens, pos, vars)?;
        left = if *op == '+' { left + right } else { left - right };
    }
    Some(left)
}

fn parse_mul(tokens: &[Tok], pos: &mut usize, vars: &HashMap<String, f64>) -> Option<f64> {
    let mut left = parse_pow(tokens, pos, vars)?;
    while let Some(Tok::Op(op @ ('*' | '/'))) = tokens.get(*pos) {
        *pos += 1;
        let right = parse_pow(tokens, pos, vars)?;
        left = if *op == '*' {
            left * right
        } else if right.abs() > 1e-12 {
            left / right
        } else {
            return None;
        };
    }
    Some(left)
}

fn parse_pow(tokens: &[Tok], pos: &mut usize, vars: &HashMap<String, f64>) -> Option<f64> {
    let base = parse_unary(tokens, pos, vars)?;
    if let Some(Tok::Op('^')) = tokens.get(*pos) {
        *pos += 1;
        let exp = parse_pow(tokens, pos, vars)?;
        Some(base.powf(exp))
    } else {
        Some(base)
    }
}

fn parse_unary(tokens: &[Tok], pos: &mut usize, vars: &HashMap<String, f64>) -> Option<f64> {
    if let Some(Tok::Op('-')) = tokens.get(*pos) {
        *pos += 1;
        return Some(-parse_unary(tokens, pos, vars)?);
    }
    if let Some(Tok::Op('+')) = tokens.get(*pos) {
        *pos += 1;
        return parse_unary(tokens, pos, vars);
    }
    match tokens.get(*pos)? {
        Tok::Num(n) => {
            *pos += 1;
            Some(*n)
        }
        Tok::Ident(name) => {
            *pos += 1;
            vars.get(name).copied()
        }
        Tok::LParen => {
            *pos += 1;
            let v = parse_add(tokens, pos, vars)?;
            if !matches!(tokens.get(*pos), Some(Tok::RParen)) {
                return None;
            }
            *pos += 1;
            Some(v)
        }
        _ => None,
    }
}

/// Streaming-safe parser for `calc` fenced blocks.
pub fn parse_calc(source: &str) -> CalcSpec {
    let trimmed = source.trim();
    if trimmed.is_empty() {
        return CalcSpec::default();
    }
    if trimmed.starts_with('{')
        && let Ok(raw) = serde_json::from_str::<JsonCalcSpec>(trimmed)
    {
        return CalcSpec {
            title: raw.title,
            inputs: raw
                .inputs
                .into_iter()
                .map(|i| CalcInput {
                    label: if i.label.is_empty() {
                        i.id.clone()
                    } else {
                        i.label
                    },
                    id: i.id,
                    value: i.value,
                    min: i.min,
                    max: i.max.max(i.min + 1.),
                    step: i.step.max(0.01),
                    unit: i.unit,
                })
                .collect(),
            outputs: raw
                .outputs
                .into_iter()
                .map(|o| CalcOutput {
                    label: o.label,
                    expr: o.expr,
                    unit: o.unit,
                })
                .collect(),
        };
    }

    let mut spec = CalcSpec::default();
    let mut section = "";
    let mut cur_in: Option<CalcInput> = None;
    let mut cur_out: Option<CalcOutput> = None;

    for raw in source.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.eq_ignore_ascii_case("inputs:") {
            flush_calc(&mut spec, &mut cur_in, &mut cur_out);
            section = "inputs";
            continue;
        }
        if line.eq_ignore_ascii_case("outputs:") {
            flush_calc(&mut spec, &mut cur_in, &mut cur_out);
            section = "outputs";
            continue;
        }
        if let Some(after_dash) = line.strip_prefix("- ") {
            flush_calc(&mut spec, &mut cur_in, &mut cur_out);
            if section == "inputs" {
                let mut inp = CalcInput {
                    id: String::new(),
                    label: String::new(),
                    value: 0.,
                    min: 0.,
                    max: 100.,
                    step: 1.,
                    unit: None,
                };
                apply_input_kv(&mut inp, after_dash);
                cur_in = Some(inp);
            } else if section == "outputs" {
                let mut out = CalcOutput {
                    label: String::new(),
                    expr: String::new(),
                    unit: None,
                };
                apply_output_kv(&mut out, after_dash);
                cur_out = Some(out);
            }
            continue;
        }
        if section == "inputs"
            && let Some(inp) = cur_in.as_mut()
        {
            apply_input_kv(inp, line);
        } else if section == "outputs"
            && let Some(out) = cur_out.as_mut()
        {
            apply_output_kv(out, line);
        } else if let Some((k, v)) = line.split_once(':')
            && k.trim().eq_ignore_ascii_case("title")
        {
            let t = unquote(v);
            if !t.is_empty() {
                spec.title = Some(t);
            }
        }
    }

    flush_calc(&mut spec, &mut cur_in, &mut cur_out);
    spec
}

fn flush_calc(spec: &mut CalcSpec, cur_in: &mut Option<CalcInput>, cur_out: &mut Option<CalcOutput>) {
    if let Some(mut inp) = cur_in.take()
        && !inp.id.is_empty()
    {
        if inp.label.is_empty() {
            inp.label = inp.id.clone();
        }
        if inp.max <= inp.min {
            inp.max = inp.min + 100.;
        }
        if inp.step <= 0. {
            inp.step = 1.;
        }
        spec.inputs.push(inp);
    }
    if let Some(out) = cur_out.take()
        && !out.label.is_empty()
        && !out.expr.is_empty()
    {
        spec.outputs.push(out);
    }
}

fn apply_input_kv(inp: &mut CalcInput, line: &str) {
    let Some((k, v)) = line.split_once(':') else {
        return;
    };
    let mut key_buf = [0u8; 32];
    let val = unquote(v);
    match crate::ascii::lower_stack(k.trim(), &mut key_buf) {
        Some("id" | "var" | "name") => inp.id = val,
        Some("label") => inp.label = val,
        Some("value" | "default") => {
            if let Ok(n) = val.parse::<f64>() {
                inp.value = n;
            }
        }
        Some("min") => {
            if let Ok(n) = val.parse::<f64>() {
                inp.min = n;
            }
        }
        Some("max") => {
            if let Ok(n) = val.parse::<f64>() {
                inp.max = n;
            }
        }
        Some("step") => {
            if let Ok(n) = val.parse::<f64>() {
                inp.step = n;
            }
        }
        Some("unit") => {
            if !val.is_empty() {
                inp.unit = Some(val);
            }
        }
        _ => {}
    }
}

fn apply_output_kv(out: &mut CalcOutput, line: &str) {
    let Some((k, v)) = line.split_once(':') else {
        return;
    };
    let mut key_buf = [0u8; 32];
    let val = unquote(v);
    match crate::ascii::lower_stack(k.trim(), &mut key_buf) {
        Some("label" | "name") => out.label = val,
        Some("expr" | "formula") => out.expr = val,
        Some("unit") => {
            if !val.is_empty() {
                out.unit = Some(val);
            }
        }
        _ => {}
    }
}

fn fmt_num(v: f64) -> String {
    if (v - v.round()).abs() < 0.01 {
        format!("{}", v.round() as i64)
    } else if v.abs() >= 100. {
        format!("{v:.1}")
    } else {
        format!("{v:.2}")
    }
}

/// Interactive parameter calculator card with steppers and live-computed KPI outputs.
pub struct CalcCard {
    source: String,
    spec: CalcSpec,
    values: Vec<f64>,
    show_source: bool,
    copied: bool,
    theme: Option<ThemePreset>,
    source_editor: Option<Entity<CodeCard>>,
    hovered: bool,
    cols: usize,
}

fn calc_cols_for_width(width: f32) -> usize {
    (((width + 10.) / 150.).floor() as usize).clamp(1, 6)
}

impl CalcCard {
    pub fn new(source: impl Into<String>) -> Self {
        let source = source.into();
        let spec = parse_calc(&source);
        let values = spec.inputs.iter().map(|i| i.value).collect();
        Self {
            source,
            spec,
            values,
            show_source: false,
            copied: false,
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
            self.spec = parse_calc(&self.source);
            self.values = self.spec.inputs.iter().map(|i| i.value).collect();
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

impl Render for CalcCard {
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
            let toggle_label = if self.show_source { "试算" } else { "源码" };
            controls = controls.child(
                div()
                    .id("calc-source-toggle")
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
                "复制试算源码",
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
                    .child(Icon::Settings.render(14.).text_color(rgb(t.text_muted)))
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
                                    .unwrap_or_else(|| "参数试算".to_owned()),
                            ),
                    ),
            )
            .child(controls);

        let frame = div()
            .id("glass-calc-card")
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

        let mut vars = HashMap::new();
        for (idx, inp) in self.spec.inputs.iter().enumerate() {
            let v = self.values.get(idx).copied().unwrap_or(inp.value);
            vars.insert(inp.id.clone(), v);
        }

        let mut inputs_col = div().flex().flex_col().gap_2p5();
        for (idx, inp) in self.spec.inputs.iter().enumerate() {
            let val = self.values.get(idx).copied().unwrap_or(inp.value);
            let ratio = ((val - inp.min) / (inp.max - inp.min).max(1e-6)).clamp(0., 1.) as f32;
            let step = inp.step;
            let min = inp.min;
            let max = inp.max;
            let unit = inp.unit.clone().unwrap_or_default();

            inputs_col = inputs_col.child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(
                        div()
                            .w(px(130.))
                            .flex_shrink_0()
                            .truncate()
                            .text_size(px(12.))
                            .text_color(rgb(t.text))
                            .child(inp.label.clone()),
                    )
                    .child(
                        div()
                            .id(SharedString::from(format!("calc-dec-{idx}")))
                            .size(px(22.))
                            .rounded(px(5.))
                            .border_1()
                            .border_color(rgb(t.border_subtle))
                            .bg(rgb(t.surface_subtle))
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .text_size(px(13.))
                            .text_color(rgb(t.text))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if let Some(slot) = this.values.get_mut(idx) {
                                    *slot = (*slot - step).max(min);
                                    cx.notify();
                                }
                            }))
                            .child("−"),
                    )
                    .child(
                        div()
                            .flex_1()
                            .h(px(6.))
                            .rounded_full()
                            .bg(rgb(t.surface_subtle))
                            .overflow_hidden()
                            .child(
                                div()
                                    .h_full()
                                    .w(gpui::relative(ratio))
                                    .rounded_full()
                                    .bg(rgb(t.accent)),
                            ),
                    )
                    .child(
                        div()
                            .id(SharedString::from(format!("calc-inc-{idx}")))
                            .size(px(22.))
                            .rounded(px(5.))
                            .border_1()
                            .border_color(rgb(t.border_subtle))
                            .bg(rgb(t.surface_subtle))
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .text_size(px(13.))
                            .text_color(rgb(t.text))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if let Some(slot) = this.values.get_mut(idx) {
                                    *slot = (*slot + step).min(max);
                                    cx.notify();
                                }
                            }))
                            .child("+"),
                    )
                    .child(
                        div()
                            .w(px(76.))
                            .flex_shrink_0()
                            .text_right()
                            .font_family(crate::code_font::family())
                            .text_size(px(12.))
                            .text_color(rgb(t.text))
                            .child(format!("{}{unit}", fmt_num(val))),
                    ),
            );
        }

        let mut output_tiles = Vec::with_capacity(self.spec.outputs.len());
        for out in &self.spec.outputs {
            let computed = eval_expr(&out.expr, &vars)
                .map(fmt_num)
                .unwrap_or_else(|| "—".to_owned());
            let unit = out.unit.clone().unwrap_or_default();
            output_tiles.push(
                div()
                    .flex_1()
                    .min_w_0()
                    .p_3()
                    .rounded(px(8.))
                    .border_1()
                    .border_color(rgb(t.border_subtle))
                    .bg(rgb(t.surface_subtle))
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(rgb(t.text_muted))
                            .child(out.label.clone()),
                    )
                    .child(
                        div()
                            .font_family(crate::code_font::family())
                            .text_size(px(18.))
                            .font_weight(gpui::FontWeight::BOLD)
                            .text_color(rgb(t.accent))
                            .child(format!("{computed}{unit}")),
                    ),
            );
        }

        let max_cols = self.cols.max(1);
        let rows = output_tiles.len().div_ceil(max_cols).max(1);
        let per_row = output_tiles.len().div_ceil(rows).max(1);
        let weak = cx.entity().downgrade();
        let mut outputs_row = div()
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .gap_2p5()
            .on_children_prepainted(move |bounds, _, cx| {
                if let Some(first) = bounds.first() {
                    let w = f32::from(first.size.width);
                    let next_cols = calc_cols_for_width(w);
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
        let mut iter = output_tiles.into_iter();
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
            outputs_row = outputs_row.child(row);
        }

        frame.child(
            div()
                .w_full()
                .flex()
                .flex_col()
                .gap_3()
                .p_3p5()
                .child(inputs_col)
                .when(!self.spec.outputs.is_empty(), |el| el.child(outputs_row)),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn evaluates_expressions_safely() {
        let mut vars = HashMap::new();
        vars.insert("qps".to_owned(), 2000.);
        vars.insert("mem".to_owned(), 4.);
        assert_eq!(eval_expr("qps * mem / 1000", &vars), Some(8.));
        assert_eq!(eval_expr("(2 + 3) * 4", &vars), Some(20.));
        assert_eq!(eval_expr("1 / 0", &vars), None);
    }

    #[test]
    fn parses_yaml_calc_spec() {
        let src = "title: 容量估算\ninputs:\n  - id: qps\n    label: 峰值 QPS\n    value: 1000\n    min: 100\n    max: 5000\n    step: 100\noutputs:\n  - label: 建议节点\n    expr: qps / 500\n    unit: 台\n";
        let spec = parse_calc(src);
        assert_eq!(spec.inputs.len(), 1);
        assert_eq!(spec.outputs.len(), 1);
    }
}
