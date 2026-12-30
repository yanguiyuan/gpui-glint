use std::collections::{HashMap, HashSet};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct JsonFold {
    pub end_line: usize,
    pub close_offset: usize,
}

const MAX_JSON_DEPTH: usize = 127;

#[derive(Clone, Copy)]
struct Frame {
    is_object: bool,
    start_line: usize,
}

#[inline]
fn parse_hex4(bytes: &[u8], pos: usize) -> Option<u16> {
    let slice = bytes.get(pos..pos + 4)?;
    let mut val = 0u16;
    for &b in slice {
        let digit = match b {
            b'0'..=b'9' => (b - b'0') as u16,
            b'a'..=b'f' => (b - b'a' + 10) as u16,
            b'A'..=b'F' => (b - b'A' + 10) as u16,
            _ => return None,
        };
        val = (val << 4) | digit;
    }
    Some(val)
}

#[inline]
fn parse_string(bytes: &[u8], pos: &mut usize) -> bool {
    if bytes.get(*pos) != Some(&b'"') {
        return false;
    }
    *pos += 1;
    let len = bytes.len();
    while *pos < len {
        // Fast scan over unescaped UTF-8 bytes (all multibyte UTF-8 bytes are >= 0x80).
        while *pos < len {
            let b = bytes[*pos];
            if b >= 0x20 && b != b'"' && b != b'\\' {
                *pos += 1;
            } else {
                break;
            }
        }
        if *pos >= len {
            return false;
        }
        match bytes[*pos] {
            b'"' => {
                *pos += 1;
                return true;
            }
            b'\\' => {
                *pos += 1;
                let Some(&esc) = bytes.get(*pos) else {
                    return false;
                };
                match esc {
                    b'"' | b'\\' | b'/' | b'b' | b'f' | b'n' | b'r' | b't' => {
                        *pos += 1;
                    }
                    b'u' => {
                        let Some(code) = parse_hex4(bytes, *pos + 1) else {
                            return false;
                        };
                        *pos += 5;
                        if (0xDC00..=0xDFFF).contains(&code) {
                            return false;
                        }
                        if (0xD800..=0xDBFF).contains(&code) {
                            if bytes.get(*pos) != Some(&b'\\')
                                || bytes.get(*pos + 1) != Some(&b'u')
                            {
                                return false;
                            }
                            let Some(low) = parse_hex4(bytes, *pos + 2) else {
                                return false;
                            };
                            if !(0xDC00..=0xDFFF).contains(&low) {
                                return false;
                            }
                            *pos += 6;
                        }
                    }
                    _ => return false,
                }
            }
            _ => return false,
        }
    }
    false
}

#[inline]
fn parse_number(bytes: &[u8], pos: &mut usize) -> bool {
    let len = bytes.len();
    if bytes.get(*pos) == Some(&b'-') {
        *pos += 1;
    }
    match bytes.get(*pos) {
        Some(&b'0') => {
            *pos += 1;
        }
        Some(b'1'..=b'9') => {
            *pos += 1;
            while *pos < len && bytes[*pos].is_ascii_digit() {
                *pos += 1;
            }
        }
        _ => return false,
    }
    if bytes.get(*pos) == Some(&b'.') {
        *pos += 1;
        let frac_start = *pos;
        while *pos < len && bytes[*pos].is_ascii_digit() {
            *pos += 1;
        }
        if *pos == frac_start {
            return false;
        }
    }
    if matches!(bytes.get(*pos), Some(b'e' | b'E')) {
        *pos += 1;
        if matches!(bytes.get(*pos), Some(b'+' | b'-')) {
            *pos += 1;
        }
        let exp_start = *pos;
        while *pos < len && bytes[*pos].is_ascii_digit() {
            *pos += 1;
        }
        if *pos == exp_start {
            return false;
        }
    }
    true
}

#[inline]
fn record_fold(folds: &mut HashMap<usize, JsonFold>, start: usize, end_line: usize, close_offset: usize) {
    if end_line > start
        && folds
            .get(&start)
            .is_none_or(|existing| existing.end_line < end_line)
    {
        folds.insert(
            start,
            JsonFold {
                end_line,
                close_offset,
            },
        );
    }
}

/// Single-pass, zero-DOM, iterative RFC 8259 JSON validator and optional fold builder.
fn parse_json<const COLLECT_FOLDS: bool>(
    text: &str,
    folds: &mut HashMap<usize, JsonFold>,
) -> bool {
    let bytes = text.as_bytes();
    let len = bytes.len();
    let mut pos = 0usize;
    let mut line = 0usize;
    let mut stack = [Frame {
        is_object: false,
        start_line: 0,
    }; MAX_JSON_DEPTH];
    let mut depth = 0usize;

    macro_rules! skip_ws {
        () => {
            while pos < len {
                match bytes[pos] {
                    b' ' | b'\t' | b'\r' => pos += 1,
                    b'\n' => {
                        if COLLECT_FOLDS {
                            line += 1;
                        }
                        pos += 1;
                    }
                    _ => break,
                }
            }
        };
    }

    'expect_value: loop {
        skip_ws!();
        let Some(&b) = bytes.get(pos) else {
            return false;
        };
        match b {
            b'{' => {
                if depth == MAX_JSON_DEPTH {
                    return false;
                }
                stack[depth] = Frame {
                    is_object: true,
                    start_line: line,
                };
                depth += 1;
                pos += 1;
                skip_ws!();
                if bytes.get(pos) == Some(&b'}') {
                    depth -= 1;
                    if COLLECT_FOLDS {
                        record_fold(folds, stack[depth].start_line, line, pos);
                    }
                    pos += 1;
                } else {
                    if !parse_string(bytes, &mut pos) {
                        return false;
                    }
                    skip_ws!();
                    if bytes.get(pos) != Some(&b':') {
                        return false;
                    }
                    pos += 1;
                    continue 'expect_value;
                }
            }
            b'[' => {
                if depth == MAX_JSON_DEPTH {
                    return false;
                }
                stack[depth] = Frame {
                    is_object: false,
                    start_line: line,
                };
                depth += 1;
                pos += 1;
                skip_ws!();
                if bytes.get(pos) == Some(&b']') {
                    depth -= 1;
                    if COLLECT_FOLDS {
                        record_fold(folds, stack[depth].start_line, line, pos);
                    }
                    pos += 1;
                } else {
                    continue 'expect_value;
                }
            }
            b'"' => {
                if !parse_string(bytes, &mut pos) {
                    return false;
                }
            }
            b'-' | b'0'..=b'9' => {
                if !parse_number(bytes, &mut pos) {
                    return false;
                }
            }
            b't' => {
                if bytes.get(pos..pos + 4) != Some(b"true") {
                    return false;
                }
                pos += 4;
            }
            b'f' => {
                if bytes.get(pos..pos + 5) != Some(b"false") {
                    return false;
                }
                pos += 5;
            }
            b'n' => {
                if bytes.get(pos..pos + 4) != Some(b"null") {
                    return false;
                }
                pos += 4;
            }
            _ => return false,
        }

        // after_value
        while depth > 0 {
            skip_ws!();
            let Some(&next) = bytes.get(pos) else {
                return false;
            };
            let top = stack[depth - 1];
            if top.is_object {
                match next {
                    b',' => {
                        pos += 1;
                        skip_ws!();
                        if !parse_string(bytes, &mut pos) {
                            return false;
                        }
                        skip_ws!();
                        if bytes.get(pos) != Some(&b':') {
                            return false;
                        }
                        pos += 1;
                        continue 'expect_value;
                    }
                    b'}' => {
                        depth -= 1;
                        if COLLECT_FOLDS {
                            record_fold(folds, top.start_line, line, pos);
                        }
                        pos += 1;
                    }
                    _ => return false,
                }
            } else {
                match next {
                    b',' => {
                        pos += 1;
                        continue 'expect_value;
                    }
                    b']' => {
                        depth -= 1;
                        if COLLECT_FOLDS {
                            record_fold(folds, top.start_line, line, pos);
                        }
                        pos += 1;
                    }
                    _ => return false,
                }
            }
        }
        while pos < len && matches!(bytes[pos], b' ' | b'\t' | b'\r' | b'\n') {
            pos += 1;
        }
        return pos == len;
    }
}

/// Fast zero-DOM RFC 8259 JSON validity check without constructing `serde_json::Value`.
pub(super) fn is_valid_json(text: &str) -> bool {
    let mut unused = HashMap::new();
    parse_json::<false>(text, &mut unused)
}

/// Multiline containers only; delimiters inside JSON strings are never structural.
pub(super) fn folds(text: &str) -> HashMap<usize, JsonFold> {
    let mut folds = HashMap::with_capacity(text.len() / 256);
    if parse_json::<true>(text, &mut folds) {
        folds
    } else {
        HashMap::new()
    }
}

/// Indentation-based folds for source code. A block spans the deeper-indented lines
/// that follow its header; a lone closing delimiter line (`}`, `)`, `]`) is kept
/// visible at the end of the collapsed summary.
pub(super) fn indent_folds(text: &str) -> HashMap<usize, JsonFold> {
    struct Open {
        line: usize,
        indent: usize,
        has_child: bool,
    }
    let mut folds = HashMap::new();
    let mut stack: Vec<Open> = vec![];
    let mut prev: Option<usize> = None;
    let mut offset = 0;
    let mut starts = vec![];
    let mut ends = vec![];
    for raw in text.split('\n') {
        starts.push(offset);
        offset += raw.len() + 1;
        ends.push(offset - 1);
    }
    let finish =
        |open: Open, end: usize, folds: &mut HashMap<usize, JsonFold>, closer: Option<usize>| {
            if !open.has_child {
                return;
            }
            let fold = match closer {
                Some(line) => {
                    let raw = &text[starts[line]..ends[line]];
                    let lead = raw.len() - raw.trim_start().len();
                    JsonFold {
                        end_line: line,
                        close_offset: starts[line] + lead,
                    }
                }
                None if end > open.line => JsonFold {
                    end_line: end,
                    close_offset: ends[end],
                },
                None => return,
            };
            folds.insert(open.line, fold);
        };
    for (index, raw) in text.split('\n').enumerate() {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        let indent = raw
            .chars()
            .take_while(|c| c.is_whitespace())
            .map(|c| if c == '\t' { 4 } else { 1 })
            .sum::<usize>();
        let closer =
            trimmed.starts_with(['}', ')', ']']) && !trimmed.ends_with(['{', '(', '[', ':']);
        while stack.last().is_some_and(|top| top.indent >= indent) {
            let open = stack.pop().unwrap();
            let end = prev.unwrap_or(open.line);
            let closes = closer && open.indent == indent;
            finish(open, end, &mut folds, closes.then_some(index));
        }
        if let Some(parent) = stack.last_mut() {
            parent.has_child = true;
        }
        stack.push(Open {
            line: index,
            indent,
            has_child: false,
        });
        prev = Some(index);
    }
    let last = prev.unwrap_or(0);
    while let Some(open) = stack.pop() {
        finish(open, last, &mut folds, None);
    }
    folds
}

/// Markdown folds by heading level; fenced code blocks are skipped.
pub(super) fn markdown_folds(text: &str) -> HashMap<usize, JsonFold> {
    let mut ends = vec![];
    let mut offset = 0;
    let mut fenced = false;
    let mut headings: Vec<(usize, usize)> = vec![];
    for (index, raw) in text.split('\n').enumerate() {
        offset += raw.len();
        ends.push(offset);
        offset += 1;
        let trimmed = raw.trim_start();
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            fenced = !fenced;
        } else if !fenced && raw.starts_with('#') {
            let level = raw.chars().take_while(|c| *c == '#').count();
            if level <= 6 && raw[level..].starts_with(' ') {
                headings.push((index, level));
            }
        }
    }
    let last = ends.len() - 1;
    let mut folds = HashMap::new();
    for (i, &(line, level)) in headings.iter().enumerate() {
        let next = headings[i + 1..]
            .iter()
            .find(|(_, l)| *l <= level)
            .map_or(last + 1, |(l, _)| *l);
        let mut end = next - 1;
        let blank = |l: usize| {
            let start = if l == 0 { 0 } else { ends[l - 1] + 1 };
            text[start..ends[l]].trim().is_empty()
        };
        while end > line && blank(end) {
            end -= 1;
        }
        if end > line {
            folds.insert(
                line,
                JsonFold {
                    end_line: end,
                    close_offset: ends[end],
                },
            );
        }
    }
    folds
}

pub(super) fn visible_lines(
    count: usize,
    folds: &HashMap<usize, JsonFold>,
    collapsed: &HashSet<usize>,
) -> Vec<usize> {
    let mut visible = vec![];
    let mut line = 0;
    while line < count {
        visible.push(line);
        line = if collapsed.contains(&line) {
            folds.get(&line).map_or(line + 1, |fold| fold.end_line + 1)
        } else {
            line + 1
        };
    }
    visible
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn nested_arrays_objects_and_string_delimiters_keep_source_line_numbers() {
        let source = "{\n  \"items\": [\n    {\n      \"name\": \"中 [ } \\\"\"\n    },\n    {\n      \"id\": 2\n    }\n  ],\n  \"count\": 2\n}";
        let folds = folds(source);
        assert_eq!(folds[&1].end_line, 8);
        assert_eq!(folds[&2].end_line, 4);
        assert_eq!(folds[&5].end_line, 7);
        assert_eq!(
            visible_lines(11, &folds, &HashSet::from([2])),
            vec![0, 1, 2, 5, 6, 7, 8, 9, 10]
        );
        assert_eq!(
            visible_lines(11, &folds, &HashSet::from([1, 2])),
            vec![0, 1, 9, 10]
        );
        assert_eq!(visible_lines(11, &folds, &HashSet::from([0])), vec![0]);
        assert!(super::folds("{\"single\": []}").is_empty());
        assert!(super::folds("{\ninvalid\n}").is_empty());
    }

    fn legacy_folds(text: &str) -> HashMap<usize, JsonFold> {
        if serde_json::from_str::<serde_json::Value>(text).is_err() {
            return HashMap::new();
        }
        let mut folds = HashMap::<usize, JsonFold>::new();
        let mut stack = vec![];
        let mut line = 0;
        let mut quoted = false;
        let mut escaped = false;
        for (offset, byte) in text.bytes().enumerate() {
            if byte == b'\n' {
                line += 1;
            }
            if quoted {
                if escaped {
                    escaped = false;
                } else if byte == b'\\' {
                    escaped = true;
                } else if byte == b'"' {
                    quoted = false;
                }
                continue;
            }
            match byte {
                b'"' => quoted = true,
                b'{' | b'[' => stack.push(line),
                b'}' | b']' => {
                    if let Some(start) = stack.pop()
                        && line > start
                    {
                        let fold = JsonFold {
                            end_line: line,
                            close_offset: offset,
                        };
                        if folds
                            .get(&start)
                            .is_none_or(|existing| existing.end_line < line)
                        {
                            folds.insert(start, fold);
                        }
                    }
                }
                _ => {}
            }
        }
        folds
    }

    #[test]
    fn validator_matches_serde_json_across_valid_and_invalid_inputs() {
        let depth_127 = format!("{}{}", "[".repeat(127), "]".repeat(127));
        let depth_128 = format!("{}{}", "[".repeat(128), "]".repeat(128));
        let cases: Vec<&str> = vec![
            // Valid
            "null",
            "true",
            "false",
            "0",
            "-0",
            "123",
            "-42.5e+10",
            "1E-3",
            "{}",
            "[]",
            "{\n}",
            "[\n  1,\n  2\n]",
            r#""hello \"world\" \\ \/ \b \f \n \r \t""#,
            r#""中文 🚀 \uD83D\uDE80 \u0041""#,
            &depth_127,
            // Invalid
            "",
            "   \n\t ",
            "[1,]",
            r#"{"a":1,}"#,
            "01",
            "-01",
            "+1",
            ".5",
            "1.",
            "1e",
            "1e+",
            "\"line1\nline2\"",
            "\"tab\there\"",
            r#""\x20""#,
            r#""\u123""#,
            r#""\uD800""#,
            r#""\uDC00""#,
            r#""\uDC00\uD800""#,
            "{a:1}",
            "'hello'",
            "{} {}",
            "{",
            "[",
            "{]",
            "tru",
            "fals",
            "nul",
            &depth_128,
        ];

        for s in cases {
            let expected = serde_json::from_str::<serde_json::Value>(s).is_ok();
            let actual = is_valid_json(s);
            assert_eq!(actual, expected, "validity mismatch for input: {s:?}");
        }

        let fold_cases = [
            "{\n  \"items\": [\n    {\n      \"name\": \"中 [ } \\\"\"\n    },\n    {\n      \"id\": 2\n    }\n  ],\n  \"count\": 2\n}",
            "{\n  \"empty_obj\": {\n  },\n  \"empty_arr\": [\n  ],\n  \"same_line\": {\"a\": [1, 2]}\n}",
            "{\"outer\": [{\n  \"a\": 1\n}]}",
            "{\ninvalid\n}",
        ];
        for s in fold_cases {
            assert_eq!(folds(s), legacy_folds(s), "folds mismatch for: {s:?}");
        }
    }

    #[test]
    #[ignore = "manual performance benchmark"]
    fn json_folding_and_validation_performance() {
        use std::time::Instant;

        fn median_ms(samples: &mut [f64]) -> f64 {
            samples.sort_by(f64::total_cmp);
            samples[samples.len() / 2]
        }

        // Build a ~2 MB realistic pretty-printed API response.
        let mut json = String::with_capacity(2_200_000);
        json.push_str("{\n  \"status\": \"ok\",\n  \"items\": [\n");
        let count = 6_000;
        for i in 0..count {
            if i > 0 {
                json.push_str(",\n");
            }
            json.push_str(&format!(
                "    {{\n      \"id\": {i},\n      \"name\": \"Item {i} 中文名称\",\n      \"active\": {},\n      \"score\": {i}.25,\n      \"tags\": [\"alpha\", \"beta\", \"gamma\"],\n      \"meta\": {{\n        \"url\": \"https://example.com/api/v1/items/{i}\",\n        \"desc\": \"A realistic \\\"quoted\\\" description payload\"\n      }}\n    }}",
                if i % 2 == 0 { "true" } else { "false" }
            ));
        }
        json.push_str("\n  ]\n}\n");

        let mut old_val_t = Vec::new();
        let mut new_val_t = Vec::new();
        let mut old_fold_t = Vec::new();
        let mut new_fold_t = Vec::new();

        for _ in 0..7 {
            let t0 = Instant::now();
            let old_ok = serde_json::from_str::<serde_json::Value>(&json).is_ok();
            old_val_t.push(t0.elapsed().as_secs_f64() * 1000.0);

            let t1 = Instant::now();
            let new_ok = is_valid_json(&json);
            new_val_t.push(t1.elapsed().as_secs_f64() * 1000.0);
            assert_eq!(new_ok, old_ok);
            assert!(new_ok);

            let t2 = Instant::now();
            let old_f = legacy_folds(&json);
            old_fold_t.push(t2.elapsed().as_secs_f64() * 1000.0);

            let t3 = Instant::now();
            let new_f = folds(&json);
            new_fold_t.push(t3.elapsed().as_secs_f64() * 1000.0);
            assert_eq!(new_f, old_f);
        }

        let ov = median_ms(&mut old_val_t);
        let nv = median_ms(&mut new_val_t);
        let of = median_ms(&mut old_fold_t);
        let nf = median_ms(&mut new_fold_t);
        eprintln!(
            "[json ~2MB bytes={}] validate: {:.3}ms -> {:.3}ms ({:.1}x) | folds: {:.3}ms -> {:.3}ms ({:.1}x)",
            json.len(),
            ov,
            nv,
            ov / nv.max(1e-6),
            of,
            nf,
            of / nf.max(1e-6),
        );

        // 60-frame render-loop simulation: 60x serde_json vs 1 cold is_valid_json + 59 SharedString cache hits.
        let shared = gpui::SharedString::from(json);
        let mut frames_old_t = Vec::new();
        let mut frames_new_t = Vec::new();
        for _ in 0..5 {
            let t0 = Instant::now();
            let mut old_hits = 0usize;
            for _ in 0..60 {
                if serde_json::from_str::<serde_json::Value>(shared.as_ref()).is_ok() {
                    old_hits += 1;
                }
            }
            frames_old_t.push(t0.elapsed().as_secs_f64() * 1000.0);

            let t1 = Instant::now();
            let mut cache: Option<(gpui::SharedString, bool)> = None;
            let mut new_hits = 0usize;
            for _ in 0..60 {
                let valid = if let Some((cached, v)) = &cache
                    && std::ptr::eq(cached.as_ptr(), shared.as_ptr())
                    && cached.len() == shared.len()
                {
                    *v
                } else {
                    let v = is_valid_json(shared.as_ref());
                    cache = Some((shared.clone(), v));
                    v
                };
                if valid {
                    new_hits += 1;
                }
            }
            frames_new_t.push(t1.elapsed().as_secs_f64() * 1000.0);
            assert_eq!(old_hits, 60);
            assert_eq!(new_hits, 60);
        }
        let fo = median_ms(&mut frames_old_t);
        let fn_ = median_ms(&mut frames_new_t);
        eprintln!(
            "[json ~2MB 60-frame render] {:.3}ms -> {:.3}ms ({:.1}x)",
            fo,
            fn_,
            fo / fn_.max(1e-6)
        );
    }
}
