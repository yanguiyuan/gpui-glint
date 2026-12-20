use crate::theme::ThemePreset;
use gpui::{FontStyle, HighlightStyle, ParentElement, Styled, StyledText, div, px, rgb};

/// Parsed node of a lightweight LaTeX math AST for native GPUI display layout.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MathNode {
    Text(String),
    Group(Vec<MathNode>),
    Frac {
        num: Vec<MathNode>,
        den: Vec<MathNode>,
    },
    Sqrt(Vec<MathNode>),
    Script {
        base: Box<MathNode>,
        sup: Option<Vec<MathNode>>,
        sub: Option<Vec<MathNode>>,
    },
    BigOp {
        symbol: &'static str,
        sup: Option<Vec<MathNode>>,
        sub: Option<Vec<MathNode>>,
    },
}

fn map_latex_symbol(cmd: &str) -> Option<&'static str> {
    match cmd {
        // Greek lowercase
        "alpha" => Some("α"),
        "beta" => Some("β"),
        "gamma" => Some("γ"),
        "delta" => Some("δ"),
        "epsilon" | "varepsilon" => Some("ε"),
        "zeta" => Some("ζ"),
        "eta" => Some("η"),
        "theta" | "vartheta" => Some("θ"),
        "iota" => Some("ι"),
        "kappa" => Some("κ"),
        "lambda" => Some("λ"),
        "mu" => Some("μ"),
        "nu" => Some("ν"),
        "xi" => Some("ξ"),
        "pi" => Some("π"),
        "rho" => Some("ρ"),
        "sigma" => Some("σ"),
        "tau" => Some("τ"),
        "upsilon" => Some("υ"),
        "phi" | "varphi" => Some("φ"),
        "chi" => Some("χ"),
        "psi" => Some("ψ"),
        "omega" => Some("ω"),
        // Greek uppercase
        "Gamma" => Some("Γ"),
        "Delta" => Some("Δ"),
        "Theta" => Some("Θ"),
        "Lambda" => Some("Λ"),
        "Xi" => Some("Ξ"),
        "Pi" => Some("Π"),
        "Sigma" => Some("Σ"),
        "Phi" => Some("Φ"),
        "Psi" => Some("Ψ"),
        "Omega" => Some("Ω"),
        // Operators & relations
        "le" | "leq" => Some("≤"),
        "ge" | "geq" => Some("≥"),
        "ne" | "neq" => Some("≠"),
        "approx" => Some("≈"),
        "equiv" => Some("≡"),
        "sim" => Some("∼"),
        "pm" => Some("±"),
        "mp" => Some("∓"),
        "times" => Some("×"),
        "div" => Some("÷"),
        "cdot" => Some("·"),
        "infty" => Some("∞"),
        "to" | "rightarrow" => Some("→"),
        "leftarrow" => Some("←"),
        "leftrightarrow" => Some("↔"),
        "Rightarrow" => Some("⇒"),
        "Leftarrow" => Some("⇐"),
        "Leftrightarrow" => Some("⇔"),
        "in" => Some("∈"),
        "notin" => Some("∉"),
        "subset" => Some("⊂"),
        "subseteq" => Some("⊆"),
        "supset" => Some("⊃"),
        "supseteq" => Some("⊇"),
        "cup" => Some("∪"),
        "cap" => Some("∩"),
        "emptyset" | "varnothing" => Some("∅"),
        "forall" => Some("∀"),
        "exists" => Some("∃"),
        "nabla" => Some("∇"),
        "partial" => Some("∂"),
        "sum" => Some("∑"),
        "prod" => Some("∏"),
        "int" => Some("∫"),
        "ldots" | "dots" => Some("…"),
        "cdots" => Some("⋯"),
        "langle" => Some("⟨"),
        "rangle" => Some("⟩"),
        "quad" => Some("  "),
        "qquad" => Some("    "),
        _ => None,
    }
}

fn to_superscript(ch: char) -> char {
    match ch {
        '0' => '⁰',
        '1' => '¹',
        '2' => '²',
        '3' => '³',
        '4' => '⁴',
        '5' => '⁵',
        '6' => '⁶',
        '7' => '⁷',
        '8' => '⁸',
        '9' => '⁹',
        '+' => '⁺',
        '-' => '⁻',
        '=' => '⁼',
        '(' => '⁽',
        ')' => '⁾',
        'n' => 'ⁿ',
        'i' => 'ⁱ',
        other => other,
    }
}

fn to_subscript(ch: char) -> char {
    match ch {
        '0' => '₀',
        '1' => '₁',
        '2' => '₂',
        '3' => '₃',
        '4' => '₄',
        '5' => '₅',
        '6' => '₆',
        '7' => '₇',
        '8' => '₈',
        '9' => '₉',
        '+' => '₊',
        '-' => '₋',
        '=' => '₌',
        '(' => '₍',
        ')' => '₎',
        'a' => 'ₐ',
        'e' => 'ₑ',
        'i' => 'ᵢ',
        'j' => 'ⱼ',
        'k' => 'ₖ',
        'n' => 'ₙ',
        'o' => 'ₒ',
        'p' => 'ₚ',
        'r' => 'ᵣ',
        's' => 'ₛ',
        't' => 'ₜ',
        'u' => 'ᵤ',
        'v' => 'ᵥ',
        'x' => 'ₓ',
        other => other,
    }
}

fn read_braced(chars: &mut std::iter::Peekable<std::str::Chars<'_>>) -> String {
    while chars.peek().is_some_and(|c| c.is_whitespace()) {
        chars.next();
    }
    if chars.peek() == Some(&'{') {
        chars.next();
        let mut depth = 1usize;
        let mut out = String::new();
        for ch in chars.by_ref() {
            if ch == '{' {
                depth += 1;
                out.push(ch);
            } else if ch == '}' {
                depth -= 1;
                if depth == 0 {
                    break;
                }
                out.push(ch);
            } else {
                out.push(ch);
            }
        }
        out
    } else if let Some(ch) = chars.next() {
        ch.to_string()
    } else {
        String::new()
    }
}

/// Convert inline LaTeX math into clean Unicode typography.
pub fn format_math_inline(latex: &str) -> String {
    let mut out = String::new();
    let mut chars = latex.trim().chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '\\' => {
                let mut cmd = String::new();
                while let Some(&next) = chars.peek() {
                    if next.is_ascii_alphabetic() {
                        cmd.push(next);
                        chars.next();
                    } else {
                        break;
                    }
                }
                if cmd.is_empty() {
                    if let Some(escaped) = chars.next() {
                        match escaped {
                            '{' | '}' | '_' | '^' | '%' | '$' | ' ' | ',' | ';' => {
                                out.push(escaped)
                            }
                            _ => out.push(escaped),
                        }
                    }
                } else if cmd == "frac" {
                    let num = format_math_inline(&read_braced(&mut chars));
                    let den = format_math_inline(&read_braced(&mut chars));
                    out.push_str(&format!("({num})/({den})"));
                } else if cmd == "sqrt" {
                    let inner = format_math_inline(&read_braced(&mut chars));
                    out.push_str(&format!("√({inner})"));
                } else if matches!(cmd.as_str(), "text" | "mathrm" | "mathbf" | "mathit" | "operatorname") {
                    out.push_str(&read_braced(&mut chars));
                } else if let Some(sym) = map_latex_symbol(&cmd) {
                    out.push_str(sym);
                } else {
                    out.push_str(&cmd);
                }
            }
            '^' => {
                let arg = format_math_inline(&read_braced(&mut chars));
                for c in arg.chars() {
                    out.push(to_superscript(c));
                }
            }
            '_' => {
                let arg = format_math_inline(&read_braced(&mut chars));
                for c in arg.chars() {
                    out.push(to_subscript(c));
                }
            }
            '{' | '}' => {}
            other => out.push(other),
        }
    }
    out
}

/// Parse a LaTeX expression into a lightweight AST for native display math layout.
pub fn parse_math(latex: &str) -> Vec<MathNode> {
    let mut chars = latex.trim().chars().peekable();
    parse_seq(&mut chars, false)
}

fn parse_arg(chars: &mut std::iter::Peekable<std::str::Chars<'_>>) -> Vec<MathNode> {
    while chars.peek().is_some_and(|c| c.is_whitespace()) {
        chars.next();
    }
    if chars.peek() == Some(&'{') {
        chars.next();
        parse_seq(chars, true)
    } else if let Some(node) = parse_atom(chars) {
        vec![node]
    } else {
        Vec::new()
    }
}

fn parse_seq(chars: &mut std::iter::Peekable<std::str::Chars<'_>>, stop_on_brace: bool) -> Vec<MathNode> {
    let mut nodes: Vec<MathNode> = Vec::new();
    while let Some(&ch) = chars.peek() {
        if stop_on_brace && ch == '}' {
            chars.next();
            break;
        }
        if ch == '^' || ch == '_' {
            let is_sup = ch == '^';
            chars.next();
            let arg = parse_arg(chars);
            if let Some(last) = nodes.pop() {
                match last {
                    MathNode::BigOp {
                        symbol,
                        mut sup,
                        mut sub,
                    } => {
                        if is_sup {
                            sup = Some(arg);
                        } else {
                            sub = Some(arg);
                        }
                        nodes.push(MathNode::BigOp { symbol, sup, sub });
                    }
                    MathNode::Script {
                        base,
                        mut sup,
                        mut sub,
                    } => {
                        if is_sup {
                            sup = Some(arg);
                        } else {
                            sub = Some(arg);
                        }
                        nodes.push(MathNode::Script { base, sup, sub });
                    }
                    other => {
                        nodes.push(MathNode::Script {
                            base: Box::new(other),
                            sup: is_sup.then_some(arg.clone()),
                            sub: (!is_sup).then_some(arg),
                        });
                    }
                }
            } else {
                nodes.push(MathNode::Script {
                    base: Box::new(MathNode::Text(String::new())),
                    sup: is_sup.then_some(arg.clone()),
                    sub: (!is_sup).then_some(arg),
                });
            }
            continue;
        }
        if let Some(node) = parse_atom(chars) {
            if let (Some(MathNode::Text(prev)), MathNode::Text(cur)) = (nodes.last_mut(), &node) {
                prev.push_str(cur);
            } else {
                nodes.push(node);
            }
        }
    }
    nodes
}

fn parse_atom(chars: &mut std::iter::Peekable<std::str::Chars<'_>>) -> Option<MathNode> {
    let ch = chars.next()?;
    match ch {
        '{' => Some(MathNode::Group(parse_seq(chars, true))),
        '\\' => {
            let mut cmd = String::new();
            while let Some(&next) = chars.peek() {
                if next.is_ascii_alphabetic() {
                    cmd.push(next);
                    chars.next();
                } else {
                    break;
                }
            }
            match cmd.as_str() {
                "frac" => Some(MathNode::Frac {
                    num: parse_arg(chars),
                    den: parse_arg(chars),
                }),
                "sqrt" => Some(MathNode::Sqrt(parse_arg(chars))),
                "sum" => Some(MathNode::BigOp {
                    symbol: "∑",
                    sup: None,
                    sub: None,
                }),
                "prod" => Some(MathNode::BigOp {
                    symbol: "∏",
                    sup: None,
                    sub: None,
                }),
                "int" => Some(MathNode::BigOp {
                    symbol: "∫",
                    sup: None,
                    sub: None,
                }),
                "text" | "mathrm" | "mathbf" | "mathit" | "operatorname" => {
                    Some(MathNode::Text(read_braced(chars)))
                }
                "" => {
                    let next = chars.next()?;
                    Some(MathNode::Text(next.to_string()))
                }
                other => {
                    let sym = map_latex_symbol(other).unwrap_or(other);
                    Some(MathNode::Text(sym.to_owned()))
                }
            }
        }
        other => Some(MathNode::Text(other.to_string())),
    }
}

fn render_math_nodes(nodes: &[MathNode], size: f32, color: u32) -> gpui::Div {
    let mut row = div().flex().items_center().gap(px(1.));
    for node in nodes {
        row = row.child(render_math_node(node, size, color));
    }
    row
}

fn render_math_node(node: &MathNode, size: f32, color: u32) -> gpui::AnyElement {
    use gpui::IntoElement;
    match node {
        MathNode::Text(s) => {
            let len = s.len();
            let styled = StyledText::new(s.clone()).with_highlights([(
                0..len,
                HighlightStyle {
                    font_style: Some(FontStyle::Italic),
                    ..Default::default()
                },
            )]);
            div()
                .text_size(px(size))
                .line_height(px(size * 1.25))
                .text_color(rgb(color))
                .child(styled)
                .into_any_element()
        }
        MathNode::Group(inner) => render_math_nodes(inner, size, color).into_any_element(),
        MathNode::Frac { num, den } => {
            let sub_size = (size * 0.82).max(11.);
            div()
                .mx(px(2.))
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .child(div().px_1().child(render_math_nodes(num, sub_size, color)))
                .child(div().w_full().h(px(1.)).bg(rgb(color)))
                .child(div().px_1().child(render_math_nodes(den, sub_size, color)))
                .into_any_element()
        }
        MathNode::Sqrt(inner) => {
            let inner_size = (size * 0.92).max(11.);
            div()
                .flex()
                .items_stretch()
                .child(
                    div()
                        .text_size(px(size * 1.05))
                        .text_color(rgb(color))
                        .pr(px(1.))
                        .child("√"),
                )
                .child(
                    div()
                        .border_t_1()
                        .border_color(rgb(color))
                        .px(px(2.))
                        .child(render_math_nodes(inner, inner_size, color)),
                )
                .into_any_element()
        }
        MathNode::Script { base, sup, sub } => {
            let script_size = (size * 0.7).max(9.5);
            let mut scripts = div().flex().flex_col().justify_between();
            if let Some(sup_nodes) = sup {
                scripts = scripts.child(
                    div()
                        .line_height(px(script_size * 1.05))
                        .child(render_math_nodes(sup_nodes, script_size, color)),
                );
            }
            if let Some(sub_nodes) = sub {
                scripts = scripts.child(
                    div()
                        .line_height(px(script_size * 1.05))
                        .child(render_math_nodes(sub_nodes, script_size, color)),
                );
            }
            div()
                .flex()
                .items_center()
                .child(render_math_node(base, size, color))
                .child(scripts)
                .into_any_element()
        }
        MathNode::BigOp { symbol, sup, sub } => {
            let limit_size = (size * 0.68).max(9.5);
            let mut stack = div().mx(px(2.)).flex().flex_col().items_center();
            if let Some(sup_nodes) = sup {
                stack = stack.child(render_math_nodes(sup_nodes, limit_size, color));
            }
            stack = stack.child(
                div()
                    .text_size(px(size * 1.35))
                    .line_height(px(size * 1.3))
                    .text_color(rgb(color))
                    .child(*symbol),
            );
            if let Some(sub_nodes) = sub {
                stack = stack.child(render_math_nodes(sub_nodes, limit_size, color));
            }
            stack.into_any_element()
        }
    }
}

/// Render a pre-parsed display math AST (`$$ ... $$`) without re-parsing.
pub fn render_math_ast(ast: &[MathNode], theme: ThemePreset) -> gpui::Div {
    let t = theme.tokens();
    div()
        .w_full()
        .flex_shrink_0()
        .my_1()
        .px_4()
        .py_3()
        .rounded(px(8.))
        .border_1()
        .border_color(rgb(t.border_subtle))
        .bg(rgb(t.surface_subtle))
        .flex()
        .items_center()
        .justify_center()
        .child(render_math_nodes(ast, 16., t.text))
}

/// Centered native display math formula block (`$$ ... $$`).
pub fn render_math_block(latex: &str, theme: ThemePreset) -> gpui::Div {
    let ast = parse_math(latex);
    render_math_ast(&ast, theme)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_inline_latex_symbols_and_scripts() {
        assert_eq!(format_math_inline(r"x^2 + y_0 \le \pi"), "x² + y₀ ≤ π");
        assert_eq!(format_math_inline(r"\frac{a}{b}"), "(a)/(b)");
        assert_eq!(format_math_inline(r"\sqrt{x+1}"), "√(x+1)");
    }

    #[test]
    fn parses_display_math_ast() {
        let ast = parse_math(r"\sum_{i=1}^{n} \frac{1}{i^2}");
        assert!(matches!(ast[0], MathNode::BigOp { symbol: "∑", .. }));
        assert!(ast.iter().any(|n| matches!(n, MathNode::Frac { .. })));

        let sqrt_ast = parse_math(r"\sqrt{a^2 + b^2}");
        assert!(matches!(sqrt_ast[0], MathNode::Sqrt(_)));
    }
}
