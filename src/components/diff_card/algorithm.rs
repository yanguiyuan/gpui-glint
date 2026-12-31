use std::ops::Range;

use gpui::SharedString;

use super::line_element::is_whitespace_only_change;

/// Presentation mode of a `DiffCard`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DiffStyle {
    #[default]
    Classic,
    Split,
    Bridge,
}

/// One rendered line of a diff: context, added, or deleted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiffLineKind {
    Context,
    Added,
    Deleted,
}

/// A single line of a unified diff with its origin line numbers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiffLine {
    pub kind: DiffLineKind,
    pub old_number: Option<usize>,
    pub new_number: Option<usize>,
    pub text: SharedString,
}

/// Line-level diff with bounded computation time and original line numbers.
pub fn diff_lines(old_text: &str, new_text: &str) -> Vec<DiffLine> {
    let diff = similar::TextDiff::configure()
        .timeout(std::time::Duration::from_millis(250))
        .diff_lines(old_text, new_text);
    diff.iter_all_changes()
        .map(|change| DiffLine {
            kind: match change.tag() {
                similar::ChangeTag::Equal => DiffLineKind::Context,
                similar::ChangeTag::Insert => DiffLineKind::Added,
                similar::ChangeTag::Delete => DiffLineKind::Deleted,
            },
            old_number: change.old_index().map(|index| index + 1),
            new_number: change.new_index().map(|index| index + 1),
            text: change
                .value()
                .trim_end_matches('\n')
                .trim_end_matches('\r')
                .to_owned()
                .into(),
        })
        .collect()
}
#[inline]
fn is_word_char(ch: char) -> bool {
    ch.is_alphanumeric() || ch == '_'
}

#[inline]
fn is_word_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

fn words_in_slice<'a>(slice: &'a str, base: usize) -> Vec<(Range<usize>, &'a str)> {
    let mut result = Vec::new();
    if slice.is_empty() {
        return result;
    }
    if slice.is_ascii() {
        let bytes = slice.as_bytes();
        let mut start = 0usize;
        let mut wordlike = is_word_byte(bytes[0]);
        for (index, &b) in bytes.iter().enumerate().skip(1) {
            let current = is_word_byte(b);
            if current != wordlike {
                result.push((base + start..base + index, &slice[start..index]));
                start = index;
                wordlike = current;
            }
        }
        result.push((base + start..base + slice.len(), &slice[start..]));
        return result;
    }
    let mut start = None;
    let mut wordlike = false;
    for (index, ch) in slice.char_indices() {
        let current = is_word_char(ch);
        if current != wordlike
            && let Some(begin) = start.take()
        {
            result.push((base + begin..base + index, &slice[begin..index]));
        }
        if current != wordlike || start.is_none() {
            start = Some(index);
        }
        wordlike = current;
    }
    if let Some(begin) = start {
        result.push((base + begin..base + slice.len(), &slice[begin..]));
    }
    result
}

/// Byte ranges of changed words between a deleted and its replacement line,
/// for the word-level tint used on paired rows.
pub(crate) fn changed_word_ranges(
    deleted: &str,
    added: &str,
) -> (Vec<Range<usize>>, Vec<Range<usize>>) {
    if deleted == added {
        return (Vec::new(), Vec::new());
    }

    // 1. Trim common byte prefix, then step back to an exact token boundary in both lines.
    let mut bp = deleted
        .as_bytes()
        .iter()
        .zip(added.as_bytes())
        .take_while(|(a, b)| a == b)
        .count();
    while !deleted.is_char_boundary(bp) {
        bp -= 1;
    }
    if bp > 0 {
        let prev_word = is_word_char(deleted[..bp].chars().next_back().unwrap());
        let crosses_boundary = deleted[bp..]
            .chars()
            .next()
            .is_some_and(|c| is_word_char(c) == prev_word)
            || added[bp..]
                .chars()
                .next()
                .is_some_and(|c| is_word_char(c) == prev_word);
        if crosses_boundary {
            while bp > 0 {
                let prev = deleted[..bp].chars().next_back().unwrap();
                if is_word_char(prev) != prev_word {
                    break;
                }
                bp -= prev.len_utf8();
            }
        }
    }

    // 2. Trim common byte suffix strictly after `bp`, then step forward to a token boundary.
    let d_tail = &deleted[bp..];
    let a_tail = &added[bp..];
    let mut bs = d_tail
        .as_bytes()
        .iter()
        .rev()
        .zip(a_tail.as_bytes().iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    while bs > 0
        && (!deleted.is_char_boundary(deleted.len() - bs)
            || !added.is_char_boundary(added.len() - bs))
    {
        bs -= 1;
    }
    let mut d_end = deleted.len() - bs;
    let mut a_end = added.len() - bs;
    if d_end < deleted.len() {
        let next_word = is_word_char(deleted[d_end..].chars().next().unwrap());
        let crosses_boundary = (d_end > 0
            && is_word_char(deleted[..d_end].chars().next_back().unwrap()) == next_word)
            || (a_end > 0
                && is_word_char(added[..a_end].chars().next_back().unwrap()) == next_word);
        if crosses_boundary {
            while d_end < deleted.len() {
                let next = deleted[d_end..].chars().next().unwrap();
                if is_word_char(next) != next_word {
                    break;
                }
                let step = next.len_utf8();
                d_end += step;
                a_end += step;
            }
        }
    }

    // 3. Tokenize only the trimmed middle region and trim matching boundary tokens.
    let old_words = words_in_slice(&deleted[bp..d_end], bp);
    let new_words = words_in_slice(&added[bp..a_end], bp);
    let mut prefix = 0usize;
    let min_len = old_words.len().min(new_words.len());
    while prefix < min_len && old_words[prefix].1 == new_words[prefix].1 {
        prefix += 1;
    }
    let mut old_len = old_words.len();
    let mut new_len = new_words.len();
    while old_len > prefix
        && new_len > prefix
        && old_words[old_len - 1].1 == new_words[new_len - 1].1
    {
        old_len -= 1;
        new_len -= 1;
    }
    let old_mid = &old_words[prefix..old_len];
    let new_mid = &new_words[prefix..new_len];
    let m = old_mid.len();
    let n = new_mid.len();

    // 4. Zero-DP fast paths for common small edits.
    if m == 0 {
        return (
            Vec::new(),
            new_mid.iter().map(|(r, _)| r.clone()).collect(),
        );
    }
    if n == 0 {
        return (
            old_mid.iter().map(|(r, _)| r.clone()).collect(),
            Vec::new(),
        );
    }
    if m == 1 && n == 1 {
        return (vec![old_mid[0].0.clone()], vec![new_mid[0].0.clone()]);
    }
    if m == 1 {
        let needle = old_mid[0].1;
        if let Some(pos) = new_mid.iter().position(|(_, tok)| *tok == needle) {
            let added_changed = new_mid
                .iter()
                .enumerate()
                .filter_map(|(i, (r, _))| (i != pos).then(|| r.clone()))
                .collect();
            return (Vec::new(), added_changed);
        }
        return (
            vec![old_mid[0].0.clone()],
            new_mid.iter().map(|(r, _)| r.clone()).collect(),
        );
    }
    if n == 1 {
        let needle = new_mid[0].1;
        if let Some(pos) = old_mid.iter().position(|(_, tok)| *tok == needle) {
            let deleted_changed = old_mid
                .iter()
                .enumerate()
                .filter_map(|(i, (r, _))| (i != pos).then(|| r.clone()))
                .collect();
            return (deleted_changed, Vec::new());
        }
        return (
            old_mid.iter().map(|(r, _)| r.clone()).collect(),
            vec![new_mid[0].0.clone()],
        );
    }

    // Generated/minified lines can contain thousands of tokens. Keep optional
    // word highlighting from allocating a quadratic table on the UI thread.
    if m.saturating_mul(n) > 100_000 {
        return (vec![0..deleted.len()], vec![0..added.len()]);
    }

    // 5. Flat 1D LCS DP (stack buffer for small tables, single Vec otherwise).
    let cols = n + 1;
    let cells = (m + 1) * cols;
    let mut deleted_changed = Vec::new();
    let mut added_changed = Vec::new();
    if cells <= 2048 {
        let mut lcs = [0u16; 2048];
        for i in (0..m).rev() {
            let row = i * cols;
            let next_row = row + cols;
            let old_tok = old_mid[i].1;
            for j in (0..n).rev() {
                lcs[row + j] = if old_tok == new_mid[j].1 {
                    lcs[next_row + j + 1] + 1
                } else {
                    lcs[next_row + j].max(lcs[row + j + 1])
                };
            }
        }
        let (mut i, mut j) = (0, 0);
        while i < m && j < n {
            if old_mid[i].1 == new_mid[j].1 {
                i += 1;
                j += 1;
            } else if lcs[(i + 1) * cols + j] >= lcs[i * cols + j + 1] {
                deleted_changed.push(old_mid[i].0.clone());
                i += 1;
            } else {
                added_changed.push(new_mid[j].0.clone());
                j += 1;
            }
        }
        while i < m {
            deleted_changed.push(old_mid[i].0.clone());
            i += 1;
        }
        while j < n {
            added_changed.push(new_mid[j].0.clone());
            j += 1;
        }
    } else {
        let mut lcs = vec![0u32; cells];
        for i in (0..m).rev() {
            let row = i * cols;
            let next_row = row + cols;
            let old_tok = old_mid[i].1;
            for j in (0..n).rev() {
                lcs[row + j] = if old_tok == new_mid[j].1 {
                    lcs[next_row + j + 1] + 1
                } else {
                    lcs[next_row + j].max(lcs[row + j + 1])
                };
            }
        }
        let (mut i, mut j) = (0, 0);
        while i < m && j < n {
            if old_mid[i].1 == new_mid[j].1 {
                i += 1;
                j += 1;
            } else if lcs[(i + 1) * cols + j] >= lcs[i * cols + j + 1] {
                deleted_changed.push(old_mid[i].0.clone());
                i += 1;
            } else {
                added_changed.push(new_mid[j].0.clone());
                j += 1;
            }
        }
        while i < m {
            deleted_changed.push(old_mid[i].0.clone());
            i += 1;
        }
        while j < n {
            added_changed.push(new_mid[j].0.clone());
            j += 1;
        }
    }
    (deleted_changed, added_changed)
}

pub(super) const LINE_HEIGHT: f32 = 21.;
pub(super) const CONTEXT_VISIBLE: usize = 3;
pub(super) const CONTEXT_STEP: usize = 10;
pub(super) const NO_PARTNER: u32 = u32::MAX;
pub(super) const MAX_ALIGNMENT_BLOCK: usize = 256;
pub const LARGE_DIFF_LINE_THRESHOLD: usize = 20_000;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct HunkExpansion {
    /// Extra hidden lines revealed from the start (top) of the folded run.
    pub(super) top: usize,
    /// Extra hidden lines revealed from the end (bottom) of the folded run.
    pub(super) bottom: usize,
    /// Whether the entire folded run has been expanded.
    pub(super) all: bool,
}

impl HunkExpansion {
    pub(super) const ALL: Self = Self {
        top: 0,
        bottom: 0,
        all: true,
    };
}


#[derive(Clone, Copy, Debug)]
pub(super) enum Row {
    Line(usize),
    /// One neutral row for a formatting-only replacement, with both origins.
    Whitespace(usize, usize),
    Pair(Option<usize>, Option<usize>),
    Hunk {
        id: usize,
        count: usize,
        whitespace_count: usize,
        first: usize,
    },
}

/// Align exact token sequences first, then pair only within the gaps between
/// anchors. Keep token boundaries: removing all spaces could merge identifiers.
pub(super) fn align_replacements(
    deleted: &[usize],
    added: &[usize],
    lines: &[DiffLine],
) -> Vec<(Option<usize>, Option<usize>)> {
    if deleted.is_empty() {
        return added.iter().map(|&i| (None, Some(i))).collect();
    }
    if added.is_empty() {
        return deleted.iter().map(|&i| (Some(i), None)).collect();
    }
    if deleted.len() == 1 && added.len() == 1 {
        return vec![(Some(deleted[0]), Some(added[0]))];
    }
    if lines.len() >= LARGE_DIFF_LINE_THRESHOLD
        || deleted.len() > MAX_ALIGNMENT_BLOCK
        || added.len() > MAX_ALIGNMENT_BLOCK
    {
        let max_len = deleted.len().max(added.len());
        let mut pairs = Vec::with_capacity(max_len);
        for offset in 0..max_len {
            pairs.push((deleted.get(offset).copied(), added.get(offset).copied()));
        }
        return pairs;
    }
    let keys = |indices: &[usize]| -> Vec<String> {
        indices
            .iter()
            .map(|&i| {
                lines[i]
                    .text
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ")
            })
            .collect()
    };
    let old_keys = keys(deleted);
    let new_keys = keys(added);
    let old_refs: Vec<_> = old_keys.iter().map(String::as_str).collect();
    let new_refs: Vec<_> = new_keys.iter().map(String::as_str).collect();
    let diff = similar::TextDiff::configure()
        .timeout(std::time::Duration::from_millis(50))
        .diff_slices(&old_refs, &new_refs);
    let mut pairs = Vec::new();
    let (mut old, mut new) = (0, 0);
    let gap = |pairs: &mut Vec<_>, old: Range<usize>, new: Range<usize>| {
        for offset in 0..old.len().max(new.len()) {
            pairs.push((
                (offset < old.len()).then(|| deleted[old.start + offset]),
                (offset < new.len()).then(|| added[new.start + offset]),
            ));
        }
    };
    for change in diff.iter_all_changes() {
        if change.tag() != similar::ChangeTag::Equal {
            continue;
        }
        let i = change.old_index().unwrap();
        let j = change.new_index().unwrap();
        gap(&mut pairs, old..i, new..j);
        pairs.push((Some(deleted[i]), Some(added[j])));
        old = i + 1;
        new = j + 1;
    }
    gap(&mut pairs, old..deleted.len(), new..added.len());
    pairs
}

pub(super) fn unified_rows(lines: &[DiffLine]) -> Vec<Row> {
    let pairs = split_rows((0..lines.len()).map(Row::Line).collect(), lines);
    let mut rows = Vec::new();
    let mut deleted = Vec::new();
    let mut added = Vec::new();
    let flush = |rows: &mut Vec<Row>, deleted: &mut Vec<Row>, added: &mut Vec<Row>| {
        rows.append(deleted);
        rows.append(added);
    };
    for row in pairs {
        let Row::Pair(old, new) = row else {
            unreachable!()
        };
        match (old, new) {
            (Some(old), Some(new)) if old == new => {
                flush(&mut rows, &mut deleted, &mut added);
                rows.push(Row::Line(new));
            }
            (Some(old), Some(new))
                if is_whitespace_only_change(&lines[old].text, &lines[new].text) =>
            {
                flush(&mut rows, &mut deleted, &mut added);
                rows.push(Row::Whitespace(old, new));
            }
            (old, new) => {
                if let Some(old) = old {
                    deleted.push(Row::Line(old));
                }
                if let Some(new) = new {
                    added.push(Row::Line(new));
                }
            }
        }
    }
    flush(&mut rows, &mut deleted, &mut added);
    rows
}

pub(super) fn split_rows(rows: Vec<Row>, lines: &[DiffLine]) -> Vec<Row> {
    let mut output = Vec::new();
    let mut deleted = Vec::new();
    let mut added = Vec::new();
    let flush = |output: &mut Vec<Row>, deleted: &mut Vec<usize>, added: &mut Vec<usize>| {
        for (old, new) in align_replacements(deleted, added, lines) {
            output.push(Row::Pair(old, new));
        }
        deleted.clear();
        added.clear();
    };
    for row in rows {
        match row {
            Row::Line(i) if lines[i].kind == DiffLineKind::Deleted => deleted.push(i),
            Row::Line(i) if lines[i].kind == DiffLineKind::Added => added.push(i),
            Row::Line(i) => {
                flush(&mut output, &mut deleted, &mut added);
                output.push(Row::Pair(Some(i), Some(i)));
            }
            Row::Whitespace(old, new) => {
                flush(&mut output, &mut deleted, &mut added);
                output.push(Row::Pair(Some(old), Some(new)));
            }
            other => {
                flush(&mut output, &mut deleted, &mut added);
                output.push(other);
            }
        }
    }
    flush(&mut output, &mut deleted, &mut added);
    output
}
