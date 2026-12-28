use std::ops::Range;

/// Smallest syntactic region strictly larger than `current`: word, bracket
/// contents, bracket pair, line, then the whole text.
pub(super) fn expand(text: &str, current: Range<usize>) -> Range<usize> {
    let mut candidates: Vec<Range<usize>> = vec![];
    let line_start = text[..current.start].rfind('\n').map_or(0, |i| i + 1);
    let line_end = text[current.end..]
        .find('\n')
        .map_or(text.len(), |i| current.end + i);
    if line_start <= current.start && current.end <= line_end {
        let line = &text[line_start..line_end];
        let word = super::text_entry::word_range_at(line, current.start - line_start);
        candidates.push(line_start + word.start..line_start + word.end);
    }
    let mut stack = vec![];
    for (offset, ch) in text.char_indices() {
        match ch {
            '(' | '[' | '{' => stack.push((offset, ch)),
            ')' | ']' | '}' => {
                let open = match ch {
                    ')' => '(',
                    ']' => '[',
                    _ => '{',
                };
                if let Some(index) = stack.iter().rposition(|(_, c)| *c == open) {
                    let (start, _) = stack[index];
                    stack.truncate(index);
                    candidates.push(start + 1..offset);
                    candidates.push(start..offset + 1);
                }
            }
            _ => {}
        }
    }
    let line = &text[line_start..line_end];
    let lead = line.len() - line.trim_start().len();
    candidates.push(line_start + lead..line_start + line.trim_end().len().max(lead));
    candidates.push(line_start..(line_end + 1).min(text.len()));
    candidates.push(0..text.len());
    candidates
        .into_iter()
        .filter(|c| {
            c.start <= current.start
                && current.end <= c.end
                && *c != current
                && !text[c.clone()].trim().is_empty()
        })
        .min_by_key(|c| c.len())
        .unwrap_or(current)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grows_word_brackets_line_then_all() {
        let text = "fn a() {\n    foo(bar, baz);\n}\n";
        let at = text.find("bar").unwrap() + 1;
        let mut range = at..at;
        let mut steps = vec![];
        for _ in 0..10 {
            let next = expand(text, range.clone());
            if next == range {
                break;
            }
            steps.push(text[next.clone()].to_owned());
            range = next;
        }
        assert_eq!(steps[0], "bar");
        assert_eq!(steps[1], "bar, baz");
        assert_eq!(steps[2], "(bar, baz)");
        assert_eq!(steps[3], "foo(bar, baz);");
        assert_eq!(steps.last().unwrap(), text);
    }
}
