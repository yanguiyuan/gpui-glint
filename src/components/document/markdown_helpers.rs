use super::*;

/// Whether a list item holds a task marker, and if so whether it is checked.
pub(super) fn item_task(item: &Node) -> Option<bool> {
    let Node::Element(Tag::Item, children) = item else {
        return None;
    };
    for node in children {
        match node {
            Node::Task(done) => return Some(*done),
            Node::Element(Tag::Paragraph, paragraph) => {
                if let Some(Node::Task(done)) =
                    paragraph.iter().find(|n| matches!(n, Node::Task(_)))
                {
                    return Some(*done);
                }
            }
            _ => {}
        }
    }
    None
}
/// Byte offset within `line` where a list item's text starts, or None when the
/// line is not a list item.
pub(super) fn item_marker_end(line: &str) -> Option<usize> {
    let indent = line.len() - line.trim_start().len();
    let rest = &line[indent..];
    let item = rest.strip_prefix(['-', '*', '+']).and_then(|r| {
        if r.is_empty() {
            Some(r)
        } else {
            r.strip_prefix(' ')
        }
    });
    let item = match item {
        Some(item) => item,
        None => {
            let (digits, tail) = rest.split_once('.')?;
            let tail = if tail.is_empty() {
                tail
            } else {
                tail.strip_prefix(' ')?
            };
            if digits.is_empty() || !digits.chars().all(|c| c.is_ascii_digit()) {
                return None;
            }
            tail
        }
    };
    let task = item
        .strip_prefix("[ ]")
        .or_else(|| item.strip_prefix("[x]"))
        .or_else(|| item.strip_prefix("[X]"))
        .filter(|after| after.is_empty() || after.starts_with(' '));
    let text = match task {
        Some(after) => after.strip_prefix(' ').unwrap_or(after),
        None => item,
    };
    Some(line.len() - text.len())
}
/// The line of the list item whose text starts at `text_start`.
pub(super) fn list_item_line(markdown: &str, text_start: usize) -> Option<(usize, usize)> {
    let line_start = markdown[..text_start].rfind('\n').map_or(0, |i| i + 1);
    let line_end = markdown[line_start..]
        .find('\n')
        .map_or(markdown.len(), |i| line_start + i);
    let marker_end = item_marker_end(&markdown[line_start..line_end])?;
    (marker_end == text_start - line_start).then_some((line_start, line_end))
}
/// leaves() plus zero-width spans inside bare list items, so empty items stay
/// leaves() plus zero-width spans inside bare list items, empty headings, and
/// empty blockquotes so freshly converted blocks stay editable with a stable leaf index.
pub(super) fn block_leaves(markdown: &str) -> Vec<rich_text::Leaf> {
    let mut leaves = rich_text::leaves(markdown);
    let insert_empty_leaf = |leaves: &mut Vec<rich_text::Leaf>, at: usize| {
        if !leaves
            .iter()
            .any(|l| l.range.start == at || l.range.contains(&at))
        {
            let position = leaves.iter().take_while(|l| l.range.start < at).count();
            leaves.insert(
                position,
                rich_text::Leaf {
                    range: at..at,
                    source: String::new(),
                },
            );
        }
    };
    for (event, range) in Parser::new_ext(markdown, md::options()).into_offset_iter() {
        match event {
            Event::Start(Tag::Item) => {
                let offset = range.start;
                let line = markdown[offset..].split('\n').next().unwrap_or("");
                if let Some(marker_end) = item_marker_end(line)
                    && line[marker_end..].trim().is_empty()
                {
                    insert_empty_leaf(&mut leaves, offset + marker_end);
                }
            }
            Event::Start(Tag::Heading { .. }) => {
                let has_leaf = leaves
                    .iter()
                    .any(|l| l.range.start >= range.start && l.range.end <= range.end);
                if !has_leaf {
                    let slice = &markdown[range.clone()];
                    let trimmed = slice.trim_start_matches(' ');
                    let leading = slice.len() - trimmed.len();
                    let hashes = trimmed.bytes().take_while(|&b| b == b'#').count();
                    let after_hashes = leading + hashes;
                    let at = if slice.as_bytes().get(after_hashes) == Some(&b' ') {
                        range.start + after_hashes + 1
                    } else {
                        range.start + after_hashes
                    };
                    insert_empty_leaf(&mut leaves, at.min(markdown.len()));
                }
            }
            Event::Start(Tag::BlockQuote(_)) => {
                let has_leaf = leaves
                    .iter()
                    .any(|l| l.range.start >= range.start && l.range.end <= range.end);
                if !has_leaf {
                    let slice = &markdown[range.clone()];
                    let trimmed = slice.trim_start_matches(' ');
                    let leading = slice.len() - trimmed.len();
                    if trimmed.starts_with('>') {
                        let after_gt = leading + 1;
                        let at = if slice.as_bytes().get(after_gt) == Some(&b' ') {
                            range.start + after_gt + 1
                        } else {
                            range.start + after_gt
                        };
                        insert_empty_leaf(&mut leaves, at.min(markdown.len()));
                    }
                }
            }
            _ => {}
        }
    }
    leaves
}

/// Unescape punctuation that `RichText::markdown()` backslash-escapes when
/// serializing plain typed text. Double backslashes collapse to one literal
/// backslash so an explicitly typed `\#` stays `\#` and does not trigger a
/// Markdown block shortcut.
pub(super) fn unescape_rich_markdown(source: &str) -> String {
    let mut out = String::with_capacity(source.len());
    let mut chars = source.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\\'
            && let Some(&next) = chars.peek()
            && matches!(
                next,
                '\\' | '*' | '_' | '~' | '`' | '[' | ']' | '<' | '>' | '#' | '!'
            )
        {
            out.push(next);
            chars.next();
            continue;
        }
        out.push(ch);
    }
    out
}

/// Strip `plain_prefix` from `markdown` while decoding `RichText::markdown()`
/// backslash escapes, returning the remaining raw markdown slice verbatim.
pub(super) fn strip_unescaped_prefix<'a>(markdown: &'a str, plain_prefix: &str) -> Option<&'a str> {
    let mut want = plain_prefix.chars();
    let mut byte_pos = 0;
    let mut iter = markdown.char_indices().peekable();
    while let Some(expected) = want.next() {
        let (idx, ch) = iter.next()?;
        let decoded = if ch == '\\'
            && let Some(&(_, next)) = iter.peek()
            && matches!(
                next,
                '\\' | '*' | '_' | '~' | '`' | '[' | ']' | '<' | '>' | '#' | '!'
            ) {
            let (next_idx, next_ch) = iter.next()?;
            byte_pos = next_idx + next_ch.len_utf8();
            next_ch
        } else {
            byte_pos = idx + ch.len_utf8();
            ch
        };
        if decoded != expected {
            return None;
        }
    }
    Some(&markdown[byte_pos..])
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum MarkdownShortcut {
    /// Replace the current block's markdown and keep focus inside it.
    Convert {
        markdown: String,
        focus_leaf: Option<usize>,
        cursor: Option<usize>,
    },
    /// Replace the current block's markdown and insert a new block right after it.
    ConvertAndInsertAfter {
        markdown: String,
        next_markdown: String,
    },
}

/// Typora-style block conversion when pressing Enter in a Paragraph block:
/// - ```` ```lang ```` / `~~~lang` -> fenced code block
/// - `#`..`######` (alone or with text) -> ATX heading
/// - `---` / `***` / `___` -> divider + new paragraph
/// - `- [ ]` / `- [x]` / `- [X]` (and `*`/`+`) -> task list
/// - `-` / `*` / `+` -> unordered list
/// - `1.` -> ordered list
/// - `>` -> blockquote
/// - `| col1 | col2 |` -> GFM table
pub(super) fn match_enter_markdown_shortcut(
    before: &str,
    after: &str,
) -> Option<MarkdownShortcut> {
    if before.contains('\n') {
        return None;
    }
    let raw_before = unescape_rich_markdown(before);
    let trimmed_start = raw_before.trim_start_matches(' ');
    let leading_spaces = raw_before.len() - trimmed_start.len();
    if leading_spaces > 3 || trimmed_start.is_empty() {
        return None;
    }
    let lead_prefix = &raw_before[..leading_spaces];

    // 1. Fenced code block: ```[lang] or ~~~[lang]
    if let Some(fence_char) = trimmed_start
        .chars()
        .next()
        .filter(|&c| c == '`' || c == '~')
    {
        let fence_len = trimmed_start
            .chars()
            .take_while(|&c| c == fence_char)
            .count();
        if fence_len >= 3 {
            let info = trimmed_start[fence_len..].trim();
            let valid_info = !info.contains(char::is_whitespace)
                && (fence_char != '`' || !info.contains('`'));
            if valid_info {
                let body = if after.is_empty() {
                    String::new()
                } else {
                    unescape_rich_markdown(after.trim_start_matches('\n'))
                };
                return Some(MarkdownShortcut::Convert {
                    markdown: md::fence(info, &body),
                    focus_leaf: None,
                    cursor: Some(0),
                });
            }
        }
    }

    // 2. ATX Heading: # .. ######
    let hashes = trimmed_start.bytes().take_while(|&b| b == b'#').count();
    if (1..=6).contains(&hashes) {
        let rest = &trimmed_start[hashes..];
        if rest.is_empty() || rest.starts_with(' ') {
            let prefix = "#".repeat(hashes);
            if rest.trim().is_empty() {
                let tail = after.trim_start();
                return Some(MarkdownShortcut::Convert {
                    markdown: format!("{prefix} {tail}"),
                    focus_leaf: Some(0),
                    cursor: Some(0),
                });
            }
            let plain_marker = format!("{lead_prefix}{prefix} ");
            let body = strip_unescaped_prefix(before, &plain_marker)
                .map(str::trim_start)
                .unwrap_or_else(|| rest.trim_start());
            return Some(MarkdownShortcut::ConvertAndInsertAfter {
                markdown: format!("{prefix} {body}"),
                next_markdown: after.to_owned(),
            });
        }
    }

    // 3. Divider: ---, ***, ___
    let rule = trimmed_start.trim_end();
    if rule.len() >= 3
        && let Some(first) = rule.chars().next()
        && matches!(first, '-' | '*' | '_')
        && rule.chars().all(|c| c == first)
    {
        return Some(MarkdownShortcut::ConvertAndInsertAfter {
            markdown: rule.to_owned(),
            next_markdown: after.to_owned(),
        });
    }

    // 4. Task list: - [ ], - [x], - [X] (and *, +)
    if let Some(marker) = trimmed_start
        .chars()
        .next()
        .filter(|&c| matches!(c, '-' | '*' | '+'))
    {
        let after_marker = &trimmed_start[1..];
        if let Some(after_space) = after_marker.strip_prefix(' ') {
            for (tag, mark) in [("[ ]", ' '), ("[x]", 'x'), ("[X]", 'x')] {
                if let Some(rest) = after_space.strip_prefix(tag)
                    && (rest.is_empty() || rest.starts_with(' '))
                {
                    if rest.trim().is_empty() {
                        let tail = after.trim_start();
                        return Some(MarkdownShortcut::Convert {
                            markdown: format!("{marker} [{mark}] {tail}"),
                            focus_leaf: Some(0),
                            cursor: Some(0),
                        });
                    }
                    let plain_marker = format!("{lead_prefix}{marker} {tag} ");
                    let body = strip_unescaped_prefix(before, &plain_marker)
                        .map(str::trim_start)
                        .unwrap_or_else(|| rest.trim_start());
                    return Some(MarkdownShortcut::Convert {
                        markdown: format!("{marker} [{mark}] {body}\n{marker} [ ] {after}"),
                        focus_leaf: Some(1),
                        cursor: Some(0),
                    });
                }
            }
        }

        // 5. Unordered list: -, *, + (alone or followed by space)
        if after_marker.is_empty() || after_marker.starts_with(' ') {
            if after_marker.trim().is_empty() {
                let tail = after.trim_start();
                return Some(MarkdownShortcut::Convert {
                    markdown: format!("{marker} {tail}"),
                    focus_leaf: Some(0),
                    cursor: Some(0),
                });
            }
            let plain_marker = format!("{lead_prefix}{marker} ");
            let body = strip_unescaped_prefix(before, &plain_marker)
                .map(str::trim_start)
                .unwrap_or_else(|| after_marker.trim_start());
            return Some(MarkdownShortcut::Convert {
                markdown: format!("{marker} {body}\n{marker} {after}"),
                focus_leaf: Some(1),
                cursor: Some(0),
            });
        }
    }

    // 6. Ordered list: 1. (alone or followed by space)
    if let Some((digits, rest)) = trimmed_start.split_once('.')
        && !digits.is_empty()
        && digits.len() <= 9
        && digits.chars().all(|c| c.is_ascii_digit())
        && (rest.is_empty() || rest.starts_with(' '))
        && let Ok(n) = digits.parse::<u64>()
    {
        if rest.trim().is_empty() {
            let tail = after.trim_start();
            return Some(MarkdownShortcut::Convert {
                markdown: format!("{n}. {tail}"),
                focus_leaf: Some(0),
                cursor: Some(0),
            });
        }
        let plain_marker = format!("{lead_prefix}{digits}. ");
        let body = strip_unescaped_prefix(before, &plain_marker)
            .map(str::trim_start)
            .unwrap_or_else(|| rest.trim_start());
        let next_n = n.saturating_add(1);
        return Some(MarkdownShortcut::Convert {
            markdown: format!("{n}. {body}\n{next_n}. {after}"),
            focus_leaf: Some(1),
            cursor: Some(0),
        });
    }

    // 7. Blockquote: > (alone or followed by space)
    if let Some(rest) = trimmed_start.strip_prefix('>')
        && (rest.is_empty() || rest.starts_with(' '))
    {
        if rest.trim().is_empty() {
            let tail = after.trim_start();
            return Some(MarkdownShortcut::Convert {
                markdown: format!("> {tail}"),
                focus_leaf: Some(0),
                cursor: Some(0),
            });
        }
        let plain_marker = format!("{lead_prefix}> ");
        let body = strip_unescaped_prefix(before, &plain_marker)
            .map(str::trim_start)
            .unwrap_or_else(|| rest.trim_start());
        return Some(MarkdownShortcut::ConvertAndInsertAfter {
            markdown: format!("> {body}"),
            next_markdown: after.to_owned(),
        });
    }

    // 8. Table header shortcut: | col1 | col2 |
    let trimmed = trimmed_start.trim_end();
    if trimmed.starts_with('|') && trimmed.ends_with('|') && trimmed.len() >= 3 {
        let cols: Vec<&str> = trimmed[1..trimmed.len() - 1]
            .split('|')
            .map(str::trim)
            .collect();
        if cols.len() >= 2 && cols.iter().any(|c| !c.is_empty()) {
            let header = format!("| {} |", cols.join(" | "));
            let sep = format!("| {} |", vec!["---"; cols.len()].join(" | "));
            let empty_row = format!("| {} |", vec![""; cols.len()].join(" | "));
            return Some(MarkdownShortcut::Convert {
                markdown: format!("{header}\n{sep}\n{empty_row}"),
                focus_leaf: Some(cols.len()),
                cursor: Some(0),
            });
        }
    }

    None
}

/// Typora-style live block conversion when typing Space after a block prefix
/// at the start of a Paragraph block:
/// - `# ` .. `###### ` -> Heading(1..6)
/// - `> ` -> Blockquote
/// - `- [ ] ` / `- [x] ` / `- [X] ` (and `*`/`+`) -> Task list
/// - `- ` / `* ` / `+ ` -> Unordered list
/// - `1. ` -> Ordered list
pub(super) fn match_space_markdown_shortcut(markdown: &str) -> Option<String> {
    if markdown.contains('\n') {
        return None;
    }
    let raw = unescape_rich_markdown(markdown);
    let trimmed_start = raw.trim_start_matches(' ');
    let leading_spaces = raw.len() - trimmed_start.len();
    if leading_spaces > 3 || trimmed_start.is_empty() {
        return None;
    }
    let lead_prefix = &raw[..leading_spaces];

    // ATX Headings: `# ` .. `###### `
    let hashes = trimmed_start.bytes().take_while(|&b| b == b'#').count();
    if (1..=6).contains(&hashes) && trimmed_start.as_bytes().get(hashes) == Some(&b' ') {
        let prefix = "#".repeat(hashes);
        let plain_marker = format!("{lead_prefix}{prefix} ");
        let tail = strip_unescaped_prefix(markdown, &plain_marker)?;
        return Some(format!("{prefix} {tail}"));
    }

    // Blockquote: `> `
    if trimmed_start.starts_with("> ") {
        let plain_marker = format!("{lead_prefix}> ");
        let tail = strip_unescaped_prefix(markdown, &plain_marker)?;
        return Some(format!("> {tail}"));
    }

    // Task list & unordered list: `- [ ] `, `- `, `* `, `+ `
    if let Some(marker) = trimmed_start
        .chars()
        .next()
        .filter(|&c| matches!(c, '-' | '*' | '+'))
        && let Some(after_space) = trimmed_start[1..].strip_prefix(' ')
    {
        for (tag, mark) in [("[ ] ", ' '), ("[x] ", 'x'), ("[X] ", 'x')] {
            if after_space.starts_with(tag) {
                let plain_marker = format!("{lead_prefix}{marker} {tag}");
                let tail = strip_unescaped_prefix(markdown, &plain_marker)?;
                return Some(format!("{marker} [{mark}] {tail}"));
            }
        }
        let plain_marker = format!("{lead_prefix}{marker} ");
        let tail = strip_unescaped_prefix(markdown, &plain_marker)?;
        return Some(format!("{marker} {tail}"));
    }

    // Ordered list: `1. `
    if let Some((digits, rest)) = trimmed_start.split_once(". ")
        && !digits.is_empty()
        && digits.len() <= 9
        && digits.chars().all(|c| c.is_ascii_digit())
    {
        let _ = rest;
        let plain_marker = format!("{lead_prefix}{digits}. ");
        let tail = strip_unescaped_prefix(markdown, &plain_marker)?;
        return Some(format!("{digits}. {tail}"));
    }

    None
}

/// Convert `[ ] ` / `[x] ` / `[X] ` typed at the start of an unordered list item
/// into an actual GFM task list item.
pub(super) fn match_list_item_task_shortcut(
    line_prefix: &str,
    leaf_markdown: &str,
) -> Option<String> {
    let trimmed = line_prefix.trim_start();
    let is_plain_bullet = matches!(trimmed, "- " | "* " | "+ ");
    if !is_plain_bullet {
        return None;
    }
    for (tag, mark) in [("[ ] ", ' '), ("[x] ", 'x'), ("[X] ", 'x')] {
        if let Some(tail) = strip_unescaped_prefix(leaf_markdown, tag) {
            return Some(format!("[{mark}] {tail}"));
        }
    }
    None
}

/// Strip the leading ATX heading marker (`# `..`###### `) so Backspace at the
/// start of a heading reverts it to a plain paragraph.
pub(super) fn unwrap_heading_markdown(markdown: &str) -> Option<String> {
    let trimmed = markdown.trim_start_matches(' ');
    let hashes = trimmed.bytes().take_while(|&b| b == b'#').count();
    if !(1..=6).contains(&hashes) {
        return None;
    }
    let rest = &trimmed[hashes..];
    if rest.is_empty() {
        return Some(String::new());
    }
    rest.strip_prefix(' ').map(str::to_owned)
}
/// Keep the surrounding list fragments and turn the empty item into its own block.
pub(super) fn empty_item_paragraph(markdown: &str, leaf_index: usize) -> Option<(String, String)> {
    let leaves = block_leaves(markdown);
    let leaf = leaves.get(leaf_index)?;
    let (start, end) = list_item_line(markdown, leaf.range.start)?;
    if !leaf.source.is_empty() || !markdown[leaf.range.start..end].trim().is_empty() {
        return None;
    }
    Some((
        markdown[..start].trim_end_matches('\n').to_owned(),
        markdown[end..].trim_start_matches('\n').to_owned(),
    ))
}
/// Enter inside a list item: extend the list with a new item (unchecked for
/// tasks) that carries the text after the caret. Returns the new markdown plus
/// the new item's leaf index.
pub(super) fn continue_list_item(before: &str, after: &str) -> Option<(String, usize)> {
    let line_start = before.rfind('\n').map_or(0, |i| i + 1);
    let line = &before[line_start..];
    let indent = &line[..line.len() - line.trim_start().len()];
    let rest = &line[line.len() - line.trim_start().len()..];
    let mut number = None;
    let item = match rest
        .strip_prefix(['-', '*', '+'])
        .and_then(|r| r.strip_prefix(' '))
    {
        Some(item) => item,
        None => {
            let (digits, tail) = rest.split_once('.')?;
            let tail = tail.strip_prefix(' ')?;
            if digits.is_empty() || !digits.chars().all(|c| c.is_ascii_digit()) {
                return None;
            }
            number = Some(digits.parse::<u64>().ok()?.checked_add(1)?);
            tail
        }
    };
    let task = item.starts_with("[ ]") || item.starts_with("[x]") || item.starts_with("[X]");
    let marker = match number {
        Some(n) => format!("{n}. "),
        None => format!("{} ", &rest[..1]),
    };
    let marker = if task {
        format!("{marker}[ ] ")
    } else {
        marker
    };
    let leaf = block_leaves(before).len();
    Some((format!("{before}\n{indent}{marker}{after}"), leaf))
}
/// Byte offset of the character inside the brackets of the Nth task marker.
pub(super) fn find_task_mark(source: &str, target: usize) -> Option<usize> {
    Parser::new_ext(source, md::options())
        .into_offset_iter()
        .filter_map(|(event, range)| {
            matches!(event, Event::TaskListMarker(_)).then_some(range.start + 1)
        })
        .nth(target)
}

pub(super) fn is_inline(node: &Node) -> bool {
    match node {
        Node::Rule => false,
        Node::Element(tag, _) => matches!(
            tag,
            Tag::Emphasis | Tag::Strong | Tag::Strikethrough | Tag::Link { .. }
        ),
        _ => true,
    }
}
#[cfg(feature = "mermaid")]
pub(super) fn collect_mermaid_sources(nodes: &[Node], sources: &mut HashSet<String>) {
    collect_fenced_sources(nodes, &["mermaid"], sources);
}
pub(super) fn collect_fenced_sources(nodes: &[Node], languages: &[&str], sources: &mut HashSet<String>) {
    for node in nodes {
        if let Node::Element(tag, children) = node {
            if let Tag::CodeBlock(CodeBlockKind::Fenced(info)) = tag
                && info.split_whitespace().next().is_some_and(|s| {
                    languages.iter().any(|lang| s.eq_ignore_ascii_case(lang))
                })
            {
                sources.insert(plain(children));
            } else {
                collect_fenced_sources(children, languages, sources);
            }
        }
    }
}
pub(super) fn extract_callout(
    children: &[Node],
) -> Option<(crate::components::CalloutHeader, Vec<Node>, Vec<(String, String)>)> {
    let first = children.first()?;
    let Node::Element(Tag::Paragraph, para_nodes) = first else {
        return None;
    };

    // pulldown-cmark splits punctuation like `[`, `!`, `]` into separate Text events,
    // so collect consecutive leading Text nodes up to the first newline or HardBreak.
    let mut first_line = String::new();
    let mut consumed = 0usize;
    let mut leftover_after_break: Option<String> = None;

    for (idx, node) in para_nodes.iter().enumerate() {
        match node {
            Node::Text(text) => {
                if let Some(nl) = text.find('\n') {
                    first_line.push_str(&text[..nl]);
                    consumed = idx + 1;
                    let after = &text[nl + 1..];
                    if !after.is_empty() {
                        leftover_after_break = Some(after.to_owned());
                    }
                    break;
                }
                first_line.push_str(text);
                consumed = idx + 1;
            }
            Node::Break => {
                consumed = idx + 1;
                break;
            }
            _ => break,
        }
    }

    let header = parse_callout_marker(&first_line)?;

    let mut remaining_para = Vec::new();
    if let Some(after) = leftover_after_break {
        remaining_para.push(Node::Text(after));
    }
    remaining_para.extend(para_nodes[consumed..].iter().cloned());

    let mut body = Vec::new();
    if !remaining_para.is_empty() {
        body.push(Node::Element(Tag::Paragraph, remaining_para));
    }
    body.extend(children[1..].iter().cloned());

    let mut evidence = Vec::new();
    if let Some(Node::Element(Tag::List(None), items)) = body.last()
        && !items.is_empty()
    {
        let mut extracted = Vec::new();
        let mut all_links = true;
        for item in items {
            if let Node::Element(Tag::Item, item_nodes) = item {
                let inner = if item_nodes.len() == 1
                    && let Node::Element(Tag::Paragraph, p_nodes) = &item_nodes[0]
                {
                    p_nodes.as_slice()
                } else {
                    item_nodes.as_slice()
                };
                if inner.len() == 1
                    && let Node::Element(Tag::Link { dest_url, .. }, link_children) = &inner[0]
                {
                    let label = plain(link_children);
                    extracted.push((
                        if label.is_empty() {
                            dest_url.to_string()
                        } else {
                            label
                        },
                        dest_url.to_string(),
                    ));
                    continue;
                }
            }
            all_links = false;
            break;
        }
        if all_links && !extracted.is_empty() {
            evidence = extracted;
            body.pop();
        }
    }

    Some((header, body, evidence))
}
pub(super) fn nodes_contain_math(nodes: &[Node]) -> bool {
    nodes.iter().any(|node| match node {
        Node::Math(_) => true,
        Node::Element(_, children) => nodes_contain_math(children),
        _ => false,
    })
}

pub(super) fn plain(nodes: &[Node]) -> String {
    let mut text = String::new();
    inline(
        nodes,
        &mut text,
        &mut Vec::new(),
        &mut Vec::new(),
        HighlightStyle::default(),
        ThemePreset::default(),
    );
    text
}

pub(super) fn is_wide_display_char(ch: char) -> bool {
    matches!(
        ch as u32,
        0x2014
            | 0x2600..=0x27BF
            | 0x3000..=0x30FF
            | 0x3400..=0x4DBF
            | 0x4E00..=0x9FFF
            | 0xAC00..=0xD7AF
            | 0xF900..=0xFAFF
            | 0xFF00..=0xFFEF
            | 0x1F000..=0x1FAFF
    )
}

pub(super) fn estimate_inline_text_width(text: &str, font_size: f32) -> f32 {
    text.lines()
        .map(|line| {
            line.chars()
                .take(256)
                .map(|ch| {
                    if matches!(ch, ' ' | '.' | ',' | ':' | ';' | '!' | '|' | '\'') {
                        font_size * 0.38
                    } else if is_wide_display_char(ch) {
                        font_size * 1.08
                    } else if !ch.is_ascii() {
                        font_size * 0.75
                    } else {
                        font_size * 0.62
                    }
                })
                .sum::<f32>()
        })
        .fold(0.0f32, f32::max)
}

pub(super) fn cell_display_text(raw: &str) -> std::borrow::Cow<'_, str> {
    if raw.bytes().any(|b| {
        matches!(
            b,
            b'*' | b'_' | b'`' | b'[' | b']' | b'<' | b'~' | b'\\' | b'!' | b'&' | b'$' | b'^'
        )
    }) {
        std::borrow::Cow::Owned(rich_text::RichText::parse(raw).text)
    } else {
        std::borrow::Cow::Borrowed(raw)
    }
}

/// Computes `(min_width, flex_grow)` per Markdown table column so compact
/// columns (checkboxes, IDs, numbers) stay tight while prose columns share space.
pub(super) fn table_column_layouts(rows: &[Vec<String>]) -> Vec<(f32, f32)> {
    const MIN_COL_WIDTH: f32 = 56.0;
    const SHORT_COL_THRESHOLD: f32 = 136.0;
    const FLEX_MIN_FLOOR: f32 = 120.0;
    const FLEX_MIN_CEIL: f32 = 220.0;
    const MAX_FLEX_WEIGHT: f32 = 480.0;
    const CELL_HORIZONTAL_PADDING: f32 = 32.0;
    const HEADER_FONT_PX: f32 = 12.5;
    const BODY_FONT_PX: f32 = 13.0;
    const MAX_SAMPLED_ROWS: usize = 200;

    let col_count = rows.iter().map(Vec::len).max().unwrap_or(0);
    if col_count == 0 {
        return Vec::new();
    }

    let mut natural_widths = Vec::with_capacity(col_count);
    let mut layouts = Vec::with_capacity(col_count);

    for col in 0..col_count {
        let header_w = rows
            .first()
            .and_then(|row| row.get(col))
            .map_or(0.0, |cell| {
                estimate_inline_text_width(&cell_display_text(cell), HEADER_FONT_PX)
            })
            + CELL_HORIZONTAL_PADDING;
        let body_w = rows
            .iter()
            .skip(1)
            .take(MAX_SAMPLED_ROWS)
            .filter_map(|row| row.get(col))
            .map(|cell| {
                estimate_inline_text_width(&cell_display_text(cell), BODY_FONT_PX)
                    + CELL_HORIZONTAL_PADDING
            })
            .fold(0.0f32, f32::max);
        let natural_w = header_w.max(body_w).max(MIN_COL_WIDTH);
        natural_widths.push(natural_w);

        if natural_w > SHORT_COL_THRESHOLD {
            let min_width = header_w
                .clamp(FLEX_MIN_FLOOR, FLEX_MIN_CEIL)
                .min(natural_w)
                .ceil();
            layouts.push((min_width, natural_w.min(MAX_FLEX_WEIGHT)));
        } else {
            layouts.push((natural_w.ceil(), 0.0));
        }
    }

    if !layouts.iter().any(|&(_, flex)| flex > 0.0) {
        let min_w = natural_widths.iter().copied().fold(f32::INFINITY, f32::min);
        let max_w = natural_widths.iter().copied().fold(0.0f32, f32::max);
        if col_count > 1 && max_w >= min_w * 1.6 {
            for (layout, &natural_w) in layouts.iter_mut().zip(&natural_widths) {
                if natural_w >= max_w * 0.7 {
                    layout.1 = natural_w;
                }
            }
        } else {
            for (layout, &natural_w) in layouts.iter_mut().zip(&natural_widths) {
                layout.1 = natural_w;
            }
        }
    }

    layouts
}
