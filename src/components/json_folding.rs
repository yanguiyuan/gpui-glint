use std::collections::{HashMap, HashSet};

#[derive(Clone, Debug)]
pub(super) struct JsonFold {
    pub end_line: usize,
    pub close_offset: usize,
}

/// Multiline containers only; delimiters inside JSON strings are never structural.
pub(super) fn folds(text: &str) -> HashMap<usize, JsonFold> {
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
}
