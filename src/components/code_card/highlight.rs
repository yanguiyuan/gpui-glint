use super::*;

pub use crate::theme::CodeColors;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TokenKind {
    Plain,
    Field,
    Keyword,
    Function,
    Key,
    String,
    Number,
    Type,
    Comment,
}

impl TokenKind {
    pub(super) fn color(self, colors: CodeColors) -> u32 {
        match self {
            Self::Field if colors == CodeColors::DARK_MIDNIGHT => crate::theme::midnight::FIELD,
            Self::Field if colors == CodeColors::JETBRAINS_DARK => crate::theme::jetbrains::FIELD,
            Self::Field if colors == CodeColors::JETBRAINS_LIGHT => {
                crate::theme::jetbrains::LIGHT_FIELD
            }
            Self::Plain | Self::Field => colors.text,
            Self::Keyword
                if matches!(
                    colors,
                    CodeColors::JETBRAINS_DARK | CodeColors::JETBRAINS_LIGHT
                ) =>
            {
                colors.key
            }
            Self::Keyword => colors.number,
            Self::Function if colors == CodeColors::JETBRAINS_DARK => {
                crate::theme::jetbrains::FUNCTION
            }
            Self::Function if colors == CodeColors::JETBRAINS_LIGHT => {
                crate::theme::jetbrains::LIGHT_FUNCTION
            }
            Self::Function | Self::Key => colors.key,
            Self::String => colors.string,
            Self::Number => colors.number,
            Self::Type => colors.type_name,
            Self::Comment => colors.comment,
        }
    }
}

/// Lightweight source lexers for supported fence languages; others remain plain.
/// Ranges are byte offsets, so Unicode and original whitespace are preserved.
/// Syntax-colored ranges for one source snippet, as plain colors. Shared with
/// `DiffCard` so both cards highlight identically.
#[cfg(feature = "diff")]
pub(crate) fn highlight_runs(
    source: &str,
    language: &str,
    colors: CodeColors,
) -> Vec<(Range<usize>, u32)> {
    tokens(source, language)
        .into_iter()
        .map(|(range, kind)| (range, kind.color(colors)))
        .collect()
}

/// Syntax-highlight a short code snippet (such as an LSP hover signature or inline code block)
/// into a `gpui::StyledText` using the same tokenizer and theme palette as `CodeCard`.
pub fn highlight_code_snippet(
    source: impl Into<SharedString>,
    language: &str,
    theme: crate::theme::ThemePreset,
) -> gpui::StyledText {
    let text: SharedString = source.into();
    let colors = CodeColors::for_theme(theme);
    let highlights: Vec<(Range<usize>, gpui::HighlightStyle)> = tokens(text.as_ref(), language)
        .into_iter()
        .filter(|(range, _)| !range.is_empty())
        .map(|(range, kind)| {
            (
                range,
                gpui::HighlightStyle {
                    color: Some(gpui::rgb_to_hsla(rgb(kind.color(colors)))),
                    ..Default::default()
                },
            )
        })
        .collect();
    gpui::StyledText::new(text).with_highlights(highlights)
}

pub(super) fn tokens(source: &str, language: &str) -> Vec<(Range<usize>, TokenKind)> {
    if let Some(tokens) = crate::syntax::global().tokens(source, language) {
        return tokens;
    }
    if ["ignore", "gitignore", "dockerignore"]
        .iter()
        .any(|name| language.eq_ignore_ascii_case(name))
    {
        return source_syntax::ignore_file(source);
    }
    if ["md", "markdown"]
        .iter()
        .any(|name| language.eq_ignore_ascii_case(name))
    {
        return source_syntax::markdown(source);
    }
    if language.eq_ignore_ascii_case("toml") {
        return source_syntax::toml(source);
    }
    if ["yaml", "yml"]
        .iter()
        .any(|name| language.eq_ignore_ascii_case(name))
    {
        return source_syntax::yaml(source);
    }
    if ["html", "htm", "xml", "svg"]
        .iter()
        .any(|name| language.eq_ignore_ascii_case(name))
    {
        return markup_tokens(source);
    }
    if ["make", "makefile", "mk", "gnumake"]
        .iter()
        .any(|name| language.eq_ignore_ascii_case(name))
    {
        return source_syntax::makefile(source);
    }
    if ["dockerfile", "docker", "containerfile"]
        .iter()
        .any(|name| language.eq_ignore_ascii_case(name))
    {
        return source_syntax::dockerfile(source);
    }
    if ["python", "python3", "py"]
        .iter()
        .any(|name| language.eq_ignore_ascii_case(name))
    {
        return source_syntax::python(source);
    }
    if ["javascript", "js", "mjs", "cjs"]
        .iter()
        .any(|name| language.eq_ignore_ascii_case(name))
    {
        return source_syntax::script(source, false);
    }
    if ["typescript", "ts", "mts", "cts"]
        .iter()
        .any(|name| language.eq_ignore_ascii_case(name))
    {
        return source_syntax::script(source, true);
    }
    if language.eq_ignore_ascii_case("css") {
        return web_tokens(source, true);
    }
    if language.eq_ignore_ascii_case("rust") || language.eq_ignore_ascii_case("rs") {
        return rust_tokens(source);
    }
    let json = language.eq_ignore_ascii_case("json");
    let go = language.eq_ignore_ascii_case("go") || language.eq_ignore_ascii_case("golang");
    if !json && !go {
        return vec![(0..source.len(), TokenKind::Plain)];
    }
    let mut result: Vec<(Range<usize>, TokenKind)> = Vec::new();
    let mut i = 0;
    while i < source.len() {
        let start = i;
        let c = source[i..].chars().next().unwrap();
        let mut kind = TokenKind::Plain;
        if go && source[i..].starts_with("//") {
            i += source[i..].find('\n').unwrap_or(source.len() - i);
            kind = TokenKind::Comment;
        } else if go && source[i..].starts_with("/*") {
            i += source[i + 2..]
                .find("*/")
                .map_or(source.len() - i, |end| end + 4);
            kind = TokenKind::Comment;
        } else if c == '"' || (go && (c == '\'' || c == '`')) {
            i += c.len_utf8();
            while i < source.len() {
                let next = source[i..].chars().next().unwrap();
                i += next.len_utf8();
                if next == c {
                    break;
                }
                if next == '\\' && c != '`' && i < source.len() {
                    i += source[i..].chars().next().unwrap().len_utf8();
                }
            }
            kind = if json && source[i..].trim_start().starts_with(':') {
                TokenKind::Key
            } else {
                TokenKind::String
            };
        } else if c.is_ascii_digit()
            || (json && c == '-' && source[i + 1..].starts_with(|c: char| c.is_ascii_digit()))
        {
            i += c.len_utf8();
            while i < source.len() {
                let next = source[i..].chars().next().unwrap();
                if !(next.is_ascii_alphanumeric()
                    || next == '.'
                    || next == '_'
                    || ((next == '+' || next == '-') && source[..i].ends_with(['e', 'E'])))
                {
                    break;
                }
                i += next.len_utf8();
            }
            kind = TokenKind::Number;
        } else if c.is_alphabetic() || c == '_' {
            i += c.len_utf8();
            while i < source.len() {
                let next = source[i..].chars().next().unwrap();
                if !next.is_alphanumeric() && next != '_' {
                    break;
                }
                i += next.len_utf8();
            }
            let word = &source[start..i];
            if matches!(word, "true" | "false" | "null")
                || (go
                    && matches!(
                        word,
                        "break"
                            | "case"
                            | "chan"
                            | "const"
                            | "continue"
                            | "default"
                            | "defer"
                            | "else"
                            | "fallthrough"
                            | "for"
                            | "func"
                            | "go"
                            | "goto"
                            | "if"
                            | "import"
                            | "interface"
                            | "map"
                            | "package"
                            | "range"
                            | "return"
                            | "select"
                            | "struct"
                            | "switch"
                            | "type"
                            | "var"
                            | "nil"
                    ))
            {
                kind = TokenKind::Keyword;
            } else if go && source[i..].trim_start().starts_with('(') {
                kind = TokenKind::Function;
            } else if go
                && (c.is_uppercase()
                    || source[i..].starts_with('.')
                    || matches!(
                        word,
                        "error"
                            | "string"
                            | "bool"
                            | "int"
                            | "int64"
                            | "uint"
                            | "byte"
                            | "rune"
                            | "float64"
                    ))
            {
                kind = TokenKind::Type;
            }
        } else {
            i += c.len_utf8();
        }
        if let Some((range, previous)) = result.last_mut()
            && *previous == kind
        {
            range.end = i;
            continue;
        }
        result.push((start..i, kind));
    }
    result
}

pub(super) fn rust_literal_end(source: &str) -> Option<usize> {
    let prefix = usize::from(source.starts_with('b') || source.starts_with('c'));
    let tail = &source[prefix..];
    if let Some(raw) = tail.strip_prefix('r') {
        let hashes = raw.bytes().take_while(|b| *b == b'#').count();
        if raw.as_bytes().get(hashes) == Some(&b'"') {
            let start = prefix + 2 + hashes;
            let closing = format!("\"{}", "#".repeat(hashes));
            return Some(
                source[start..]
                    .find(&closing)
                    .map_or(source.len(), |end| start + end + closing.len()),
            );
        }
    }
    let quote = tail.chars().next()?;
    if quote == '\'' {
        let rest = &tail[1..];
        let ch = rest.chars().next()?;
        if ch != '\\' {
            // A lifetime/label starts with an apostrophe but has no closing quote.
            let end = 1 + ch.len_utf8();
            return (tail.as_bytes().get(end) == Some(&b'\'')).then_some(prefix + end + 1);
        }
    } else if quote != '"' {
        return None;
    }
    let mut i = prefix + 1;
    while i < source.len() {
        let ch = source[i..].chars().next().unwrap();
        i += ch.len_utf8();
        if ch == quote {
            return Some(i);
        }
        if ch == '\\' && i < source.len() {
            i += source[i..].chars().next().unwrap().len_utf8();
        } else if quote == '\'' && ch == '\n' {
            break;
        }
    }
    Some(i)
}

// Scan the complete document so multiline tags, comments, and raw text retain state.
pub(super) fn push_web_token(
    result: &mut Vec<(Range<usize>, TokenKind)>,
    range: Range<usize>,
    kind: TokenKind,
) {
    if let Some((last, previous)) = result.last_mut() {
        if *previous == kind && last.end == range.start {
            last.end = range.end;
            return;
        }
    }
    result.push((range, kind));
}
pub(super) fn markup_tokens(source: &str) -> Vec<(Range<usize>, TokenKind)> {
    let mut result = Vec::new();
    let mut i = 0;
    let lower = source.to_ascii_lowercase();
    while i < source.len() {
        let start = i;
        if source[i..].starts_with("<!--") {
            i = source[i + 4..]
                .find("-->")
                .map_or(source.len(), |end| i + 4 + end + 3);
            push_web_token(&mut result, start..i, TokenKind::Comment);
        } else if source.as_bytes()[i] == b'<' {
            i += 1;
            if i < source.len() && matches!(source.as_bytes()[i], b'/' | b'!' | b'?') {
                i += 1;
            }
            let name_start = i;
            while i < source.len()
                && (source.as_bytes()[i].is_ascii_alphanumeric()
                    || matches!(source.as_bytes()[i], b'-' | b':' | b'_'))
            {
                i += 1;
            }
            let tag = lower[name_start..i].to_owned();
            push_web_token(&mut result, start..i, TokenKind::Type);
            let mut closed = false;
            while i < source.len() {
                let start = i;
                let ch = source[i..].chars().next().unwrap();
                let kind = if ch == '>' {
                    i += 1;
                    closed = true;
                    TokenKind::Type
                } else if ch == '\'' || ch == '"' {
                    i += 1;
                    while i < source.len() {
                        let next = source[i..].chars().next().unwrap();
                        i += next.len_utf8();
                        if next == ch {
                            break;
                        }
                    }
                    TokenKind::String
                } else if ch.is_alphabetic() || matches!(ch, '_' | ':' | '-') {
                    i += ch.len_utf8();
                    while i < source.len() {
                        let next = source[i..].chars().next().unwrap();
                        if !(next.is_alphanumeric() || matches!(next, '_' | ':' | '-' | '.')) {
                            break;
                        }
                        i += next.len_utf8();
                    }
                    TokenKind::Key
                } else {
                    i += ch.len_utf8();
                    TokenKind::Plain
                };
                push_web_token(&mut result, start..i, kind);
                if closed {
                    break;
                }
            }
            if closed && !source[start..].starts_with("</") && (tag == "script" || tag == "style") {
                let closing = format!("</{tag}");
                // Raw-text closing tags need a name boundary, not merely a prefix.
                let end = lower[i..]
                    .match_indices(&closing)
                    .find_map(|(offset, _)| {
                        let end = i + offset + closing.len();
                        (end == source.len()
                            || matches!(
                                source.as_bytes()[end],
                                b'>' | b'/' | b' ' | b'\n' | b'\r' | b'\t'
                            ))
                        .then_some(i + offset)
                    })
                    .unwrap_or(source.len());
                result.extend(
                    web_tokens(&source[i..end], tag == "style")
                        .into_iter()
                        .map(|(range, kind)| ((i + range.start)..(i + range.end), kind)),
                );
                i = end;
            }
        } else if source.as_bytes()[i] == b'&'
            && source[i..]
                .find(';')
                .is_some_and(|end| end < 32 && !source[i..i + end].contains(char::is_whitespace))
        {
            i += source[i..].find(';').unwrap() + 1;
            push_web_token(&mut result, start..i, TokenKind::Number);
        } else {
            i += source[i..].chars().next().unwrap().len_utf8();
            push_web_token(&mut result, start..i, TokenKind::Plain);
        }
    }
    result
}
pub(super) fn web_tokens(source: &str, css: bool) -> Vec<(Range<usize>, TokenKind)> {
    if !css {
        return source_syntax::script(source, false);
    }
    let mut result = Vec::new();
    let mut i = 0;
    while i < source.len() {
        let start = i;
        let ch = source[i..].chars().next().unwrap();
        let kind = if source[i..].starts_with("/*") {
            i = source[i + 2..]
                .find("*/")
                .map_or(source.len(), |end| i + 2 + end + 2);
            TokenKind::Comment
        } else if !css && source[i..].starts_with("//") {
            i = source[i..].find('\n').map_or(source.len(), |end| i + end);
            TokenKind::Comment
        } else if matches!(ch, '\'' | '"' | '`') {
            i += ch.len_utf8();
            while i < source.len() {
                let next = source[i..].chars().next().unwrap();
                i += next.len_utf8();
                if next == '\\' && i < source.len() {
                    i += source[i..].chars().next().unwrap().len_utf8();
                } else if next == ch {
                    break;
                }
            }
            TokenKind::String
        } else if ch.is_ascii_digit() || (css && ch == '#') {
            i += ch.len_utf8();
            while i < source.len()
                && (source.as_bytes()[i].is_ascii_alphanumeric()
                    || matches!(source.as_bytes()[i], b'.' | b'%'))
            {
                i += 1;
            }
            TokenKind::Number
        } else if ch.is_alphabetic() || matches!(ch, '_' | '$' | '-') {
            i += ch.len_utf8();
            while i < source.len() {
                let next = source[i..].chars().next().unwrap();
                if !(next.is_alphanumeric() || matches!(next, '_' | '$' | '-')) {
                    break;
                }
                i += next.len_utf8();
            }
            let word = &source[start..i];
            if (!css
                && matches!(
                    word,
                    "const"
                        | "let"
                        | "var"
                        | "function"
                        | "return"
                        | "if"
                        | "else"
                        | "for"
                        | "while"
                        | "class"
                        | "new"
                        | "async"
                        | "await"
                        | "import"
                        | "export"
                        | "throw"
                        | "try"
                        | "catch"
                        | "true"
                        | "false"
                        | "null"
                        | "undefined"
                ))
                || (css && source[i..].trim_start().starts_with(':'))
            {
                TokenKind::Key
            } else {
                TokenKind::Plain
            }
        } else {
            i += ch.len_utf8();
            TokenKind::Plain
        };
        push_web_token(&mut result, start..i, kind);
    }
    result
}

pub(super) fn rust_tokens(source: &str) -> Vec<(Range<usize>, TokenKind)> {
    let mut result: Vec<(Range<usize>, TokenKind)> = Vec::new();
    let mut i = 0;
    while i < source.len() {
        let start = i;
        let tail = &source[i..];
        let ch = tail.chars().next().unwrap();
        let mut kind = TokenKind::Plain;
        if tail.starts_with("//") {
            i += tail.find('\n').unwrap_or(tail.len());
            kind = TokenKind::Comment;
        } else if tail.starts_with("/*") {
            i += 2;
            let mut depth = 1;
            while i < source.len() && depth > 0 {
                if source[i..].starts_with("/*") {
                    depth += 1;
                    i += 2;
                } else if source[i..].starts_with("*/") {
                    depth -= 1;
                    i += 2;
                } else {
                    i += source[i..].chars().next().unwrap().len_utf8();
                }
            }
            kind = TokenKind::Comment;
        } else if let Some(end) = rust_literal_end(tail) {
            i += end;
            kind = TokenKind::String;
        } else if ch.is_ascii_digit() {
            i += 1;
            while i < source.len() {
                let next = source[i..].chars().next().unwrap();
                if next.is_ascii_alphanumeric()
                    || next == '_'
                    || (next == '.' && source[i + 1..].starts_with(|c: char| c.is_ascii_digit()))
                    || ((next == '+' || next == '-') && source[..i].ends_with(['e', 'E']))
                {
                    i += next.len_utf8();
                } else {
                    break;
                }
            }
            kind = TokenKind::Number;
        } else if ch.is_alphabetic() || ch == '_' || ch == '\'' {
            i += ch.len_utf8();
            if tail.starts_with("r#") {
                i += 1;
            }
            while i < source.len() {
                let next = source[i..].chars().next().unwrap();
                if next.is_alphanumeric() || next == '_' {
                    i += next.len_utf8();
                } else {
                    break;
                }
            }
            let word = &source[start..i];
            kind = if matches!(
                word,
                "as" | "async"
                    | "await"
                    | "break"
                    | "const"
                    | "continue"
                    | "crate"
                    | "dyn"
                    | "else"
                    | "enum"
                    | "extern"
                    | "false"
                    | "fn"
                    | "for"
                    | "if"
                    | "impl"
                    | "in"
                    | "let"
                    | "loop"
                    | "match"
                    | "mod"
                    | "move"
                    | "mut"
                    | "pub"
                    | "ref"
                    | "return"
                    | "self"
                    | "Self"
                    | "static"
                    | "struct"
                    | "super"
                    | "trait"
                    | "true"
                    | "type"
                    | "unsafe"
                    | "use"
                    | "where"
                    | "while"
                    | "abstract"
                    | "become"
                    | "box"
                    | "do"
                    | "final"
                    | "macro"
                    | "override"
                    | "priv"
                    | "try"
                    | "typeof"
                    | "unsized"
                    | "virtual"
                    | "yield"
                    | "gen"
            ) {
                TokenKind::Keyword
            } else if ch == '\''
                || ch.is_uppercase()
                || matches!(
                    word,
                    "bool"
                        | "char"
                        | "str"
                        | "u8"
                        | "u16"
                        | "u32"
                        | "u64"
                        | "u128"
                        | "usize"
                        | "i8"
                        | "i16"
                        | "i32"
                        | "i64"
                        | "i128"
                        | "isize"
                        | "f32"
                        | "f64"
                )
            {
                TokenKind::Type
            } else if source[i..].trim_start().starts_with(['(', '!'])
                || source[..start]
                    .trim_end()
                    .rsplit(|c: char| !c.is_alphanumeric() && c != '_')
                    .next()
                    == Some("fn")
            {
                TokenKind::Function
            } else if source[..start].trim_end().ends_with('.')
                && !source[..start].trim_end().ends_with("..")
            {
                TokenKind::Field
            } else {
                TokenKind::Plain
            };
        } else {
            i += ch.len_utf8();
        }
        if let Some((range, previous)) = result.last_mut()
            && *previous == kind
        {
            range.end = i;
        } else {
            result.push((start..i, kind));
        }
    }
    result
}

pub(super) fn utf16_range(text: &str, range: &Range<usize>) -> Range<usize> {
    let convert = |offset| {
        let mut count = 0;
        for (i, c) in text.char_indices() {
            if count >= offset {
                return i;
            }
            count += c.len_utf16();
        }
        text.len()
    };
    convert(range.start)..convert(range.end)
}

