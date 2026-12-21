//! Lexical code-analysis helpers for `CodeCard`:
//! identifier occurrence scanning, word selection, bracket matching, and auto-closing pairs.

use std::ops::Range;

pub(super) fn is_ident_start(ch: char) -> bool {
    ch.is_alphabetic() || ch == '_' || ch == '$'
}

pub(super) fn is_ident_continue(ch: char) -> bool {
    ch.is_alphanumeric() || ch == '_' || ch == '$'
}

pub(super) fn is_valid_identifier(text: &str) -> bool {
    let mut chars = text.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    is_ident_start(first) && chars.all(is_ident_continue)
}

pub(super) fn is_common_keyword(word: &str) -> bool {
    matches!(
        word,
        "if" | "else"
            | "for"
            | "while"
            | "loop"
            | "match"
            | "switch"
            | "case"
            | "default"
            | "break"
            | "continue"
            | "return"
            | "func"
            | "function"
            | "fn"
            | "def"
            | "class"
            | "struct"
            | "enum"
            | "trait"
            | "impl"
            | "interface"
            | "type"
            | "package"
            | "import"
            | "export"
            | "from"
            | "use"
            | "mod"
            | "pub"
            | "let"
            | "var"
            | "const"
            | "mut"
            | "static"
            | "async"
            | "await"
            | "defer"
            | "go"
            | "select"
            | "range"
            | "chan"
            | "map"
            | "in"
            | "as"
            | "is"
            | "new"
            | "try"
            | "catch"
            | "finally"
            | "throw"
            | "true"
            | "false"
            | "nil"
            | "null"
            | "None"
            | "Some"
            | "Ok"
            | "Err"
            | "void"
            | "bool"
            | "int"
            | "int32"
            | "int64"
            | "uint"
            | "uint32"
            | "uint64"
            | "string"
            | "byte"
            | "error"
            | "any"
            | "self"
            | "Self"
            | "this"
            | "super"
    )
}

pub(super) fn active_symbol_for_occurrences<'a>(
    content: &'a str,
    selected_range: &Range<usize>,
) -> Option<&'a str> {
    let start = selected_range.start.min(content.len());
    let end = selected_range.end.min(content.len());
    if !content.is_char_boundary(start) || !content.is_char_boundary(end) {
        return None;
    }
    if start < end {
        let slice = &content[start..end];
        if !is_valid_identifier(slice) {
            return None;
        }
        let before_ok = start == 0
            || !content[..start]
                .chars()
                .next_back()
                .is_some_and(is_ident_continue);
        let after_ok = end == content.len()
            || !content[end..].chars().next().is_some_and(is_ident_continue);
        return (before_ok && after_ok).then_some(slice);
    }
    if start == 0 {
        return None;
    }
    let anchor = if content[start..].chars().next().is_some_and(is_ident_continue) {
        start
    } else if let Some(prev) = content[..start].chars().next_back()
        && is_ident_continue(prev)
    {
        start - prev.len_utf8()
    } else {
        return None;
    };
    let mut word_start = anchor;
    while word_start > 0 {
        let Some(prev) = content[..word_start].chars().next_back() else {
            break;
        };
        if !is_ident_continue(prev) {
            break;
        }
        word_start -= prev.len_utf8();
    }
    let mut word_end = anchor;
    while word_end < content.len() {
        let Some(next) = content[word_end..].chars().next() else {
            break;
        };
        if !is_ident_continue(next) {
            break;
        }
        word_end += next.len_utf8();
    }
    let word = &content[word_start..word_end];
    (word.len() >= 2 && is_valid_identifier(word) && !is_common_keyword(word)).then_some(word)
}

pub(super) fn word_range_at_offset(content: &str, offset: usize) -> Option<Range<usize>> {
    let offset = offset.min(content.len());
    if !content.is_char_boundary(offset) {
        return None;
    }
    let anchor = if content[offset..].chars().next().is_some_and(is_ident_continue) {
        offset
    } else if let Some(prev) = content[..offset].chars().next_back()
        && is_ident_continue(prev)
    {
        offset - prev.len_utf8()
    } else {
        return None;
    };
    let mut start = anchor;
    while start > 0 {
        let Some(prev) = content[..start].chars().next_back() else {
            break;
        };
        if !is_ident_continue(prev) {
            break;
        }
        start -= prev.len_utf8();
    }
    let mut end = anchor;
    while end < content.len() {
        let Some(next) = content[end..].chars().next() else {
            break;
        };
        if !is_ident_continue(next) {
            break;
        }
        end += next.len_utf8();
    }
    (start < end).then_some(start..end)
}

pub(super) fn opening_pair_close(open: &str) -> Option<&'static str> {
    match open {
        "(" => Some(")"),
        "[" => Some("]"),
        "{" => Some("}"),
        "\"" => Some("\""),
        "'" => Some("'"),
        "`" => Some("`"),
        _ => None,
    }
}

pub(super) fn is_closing_delimiter(text: &str) -> bool {
    matches!(text, ")" | "]" | "}" | "\"" | "'" | "`")
}

pub(super) fn auto_closing_pair(content: &str, offset: usize, open: &str) -> Option<&'static str> {
    let close = opening_pair_close(open)?;
    let next = content.get(offset..)?.chars().next();
    let after_ok = match next {
        None => true,
        Some(ch) => ch.is_whitespace() || matches!(ch, ')' | ']' | '}' | ',' | ';' | ':' | '.'),
    };
    if !after_ok {
        return None;
    }
    if matches!(open, "'" | "\"" | "`")
        && content
            .get(..offset)
            .and_then(|s| s.chars().next_back())
            .is_some_and(is_ident_continue)
    {
        return None;
    }
    Some(close)
}

pub(super) fn is_empty_auto_pair(content: &str, offset: usize) -> bool {
    if offset == 0 || offset >= content.len() {
        return false;
    }
    let bytes = content.as_bytes();
    matches!(
        (bytes[offset - 1], bytes[offset]),
        (b'(', b')')
            | (b'[', b']')
            | (b'{', b'}')
            | (b'"', b'"')
            | (b'\'', b'\'')
            | (b'`', b'`')
    )
}

pub(super) fn find_matching_bracket(content: &str, cursor: usize) -> Option<(usize, usize)> {
    const MAX_SCAN: usize = 65_536;
    let bytes = content.as_bytes();
    let probe =
        if cursor < bytes.len() && matches!(bytes[cursor], b'(' | b')' | b'[' | b']' | b'{' | b'}') {
            cursor
        } else if cursor > 0
            && cursor <= bytes.len()
            && matches!(bytes[cursor - 1], b'(' | b')' | b'[' | b']' | b'{' | b'}')
        {
            cursor - 1
        } else {
            return None;
        };
    let (target, forward) = match bytes[probe] {
        b'(' => (b')', true),
        b'[' => (b']', true),
        b'{' => (b'}', true),
        b')' => (b'(', false),
        b']' => (b'[', false),
        b'}' => (b'{', false),
        _ => return None,
    };
    let open = bytes[probe];
    let mut depth = 0usize;
    if forward {
        let limit = (probe + MAX_SCAN).min(bytes.len());
        for (i, &b) in bytes.iter().enumerate().take(limit).skip(probe + 1) {
            if b == open {
                depth += 1;
            } else if b == target {
                if depth == 0 {
                    return Some((probe, i));
                }
                depth -= 1;
            }
        }
    } else {
        let start = probe.saturating_sub(MAX_SCAN);
        for i in (start..probe).rev() {
            let b = bytes[i];
            if b == open {
                depth += 1;
            } else if b == target {
                if depth == 0 {
                    return Some((i, probe));
                }
                depth -= 1;
            }
        }
    }
    None
}

pub(super) fn find_identifier_occurrences(content: &str, symbol: &str) -> Vec<Range<usize>> {
    const MAX_OCCURRENCES: usize = 2_000;
    if symbol.is_empty() {
        return Vec::new();
    }
    let mut matches = Vec::new();
    for (idx, _) in content.match_indices(symbol) {
        let end = idx + symbol.len();
        let before_ok = idx == 0
            || !content[..idx]
                .chars()
                .next_back()
                .is_some_and(is_ident_continue);
        let after_ok = end == content.len()
            || !content[end..].chars().next().is_some_and(is_ident_continue);
        if before_ok && after_ok {
            matches.push(idx..end);
            if matches.len() >= MAX_OCCURRENCES {
                break;
            }
        }
    }
    if matches.len() < 2 {
        matches.clear();
    }
    matches
}
