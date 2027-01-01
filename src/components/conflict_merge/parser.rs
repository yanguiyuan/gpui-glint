//! Pure-Rust Git conflict marker parser and resolver (supports merge, diff3,
//! zdiff3, and custom marker widths >= 7).

use crate::theme::ThemePreset;
use std::ops::Range;

/// Classification of a Git unmerged conflict.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ConflictKind {
    #[default]
    BothModified,
    BothAdded,
    DeletedByUs,
    DeletedByThem,
    BothDeleted,
    AddedByUs,
    AddedByThem,
    Other,
}

impl ConflictKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::BothModified => "双方修改",
            Self::BothAdded => "双方新增",
            Self::DeletedByUs => "当前侧删除",
            Self::DeletedByThem => "传入侧删除",
            Self::BothDeleted => "双方删除",
            Self::AddedByUs => "当前侧新增",
            Self::AddedByThem => "传入侧新增",
            Self::Other => "冲突",
        }
    }

    pub fn color(self, theme: ThemePreset) -> u32 {
        let dark = theme.is_dark();
        match self {
            Self::BothModified => {
                if dark {
                    0xfb923c
                } else {
                    0xb45309
                }
            }
            Self::BothAdded => {
                if dark {
                    0xc4b5fd
                } else {
                    0x7c3aed
                }
            }
            Self::DeletedByUs => {
                if dark {
                    0xff7b72
                } else {
                    0xb42318
                }
            }
            Self::DeletedByThem => {
                if dark {
                    0xfda4af
                } else {
                    0xbe185d
                }
            }
            Self::BothDeleted => {
                if dark {
                    0xf87171
                } else {
                    0x991b1b
                }
            }
            Self::AddedByUs => {
                if dark {
                    0x4bc26b
                } else {
                    0x257235
                }
            }
            Self::AddedByThem => {
                if dark {
                    0x5eead4
                } else {
                    0x0f766e
                }
            }
            Self::Other => {
                if dark {
                    0xfb923c
                } else {
                    0xb45309
                }
            }
        }
    }
}

/// Resolution choice applied to a conflict hunk.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConflictChoice {
    Ours,
    Theirs,
    Both,
    BothReversed,
}

/// Parsed conflict hunk within a text buffer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConflictHunk {
    pub range: Range<usize>,
    pub ours: String,
    pub base: Option<String>,
    pub theirs: String,
    /// 1-based line number where `<<<<<<<` starts.
    pub start_line: usize,
}

fn line_matches_marker(line: &str, ch: char, width: usize) -> bool {
    let prefix: String = std::iter::repeat_n(ch, width).collect();
    line.strip_prefix(&prefix)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with([' ', '\r', '\n']))
}

/// Parses conflict hunks supporting standard merge, diff3, and zdiff3 markers
/// with marker widths `>= 7`. Rejects nested or unterminated marker blocks.
pub fn parse_conflict_hunks(text: &str) -> Result<Vec<ConflictHunk>, String> {
    let mut result = Vec::new();
    let mut line_no = 0usize;
    let mut lines = text.split_inclusive('\n').scan(0usize, |offset, line| {
        let start = *offset;
        *offset += line.len();
        line_no += 1;
        Some((start, line_no, line))
    });

    while let Some((start, start_line, line)) = lines.next() {
        let width = line.bytes().take_while(|b| *b == b'<').count();
        if width < 7 || !line[width..].starts_with([' ', '\r', '\n']) {
            continue;
        }
        let mut ours = String::new();
        let mut base: Option<String> = None;
        let mut theirs = String::new();
        let mut phase = 0u8;
        let mut end = None;

        for (offset, _, inner) in lines.by_ref() {
            if line_matches_marker(inner, '<', width) {
                return Err("嵌套冲突标记，请手动编辑结果".into());
            }
            if line_matches_marker(inner, '|', width) && phase == 0 {
                phase = 1;
                base = Some(String::new());
            } else if line_matches_marker(inner, '=', width) && phase < 2 {
                phase = 2;
            } else if line_matches_marker(inner, '>', width) && phase == 2 {
                end = Some(offset + inner.len());
                break;
            } else if phase == 0 {
                ours.push_str(inner);
            } else if phase == 1 {
                if let Some(b) = &mut base {
                    b.push_str(inner);
                }
            } else {
                theirs.push_str(inner);
            }
        }

        let end = end.ok_or_else(|| "冲突标记不完整，请手动编辑结果".to_owned())?;
        result.push(ConflictHunk {
            range: start..end,
            ours,
            base,
            theirs,
            start_line,
        });
    }
    Ok(result)
}

/// Returns `true` if `text` contains any unmerged conflict marker line.
pub fn has_conflict_markers(text: &str) -> bool {
    text.lines().any(|line| {
        let first = line.as_bytes().first().copied();
        let Some(marker) = first.filter(|b| matches!(b, b'<' | b'|' | b'=' | b'>')) else {
            return false;
        };
        let width = line.bytes().take_while(|b| *b == marker).count();
        width >= 7 && line.get(width..).is_some_and(|rest| rest.is_empty() || rest.starts_with(' '))
    })
}

fn replacement_for_choice(hunk: &ConflictHunk, choice: ConflictChoice) -> String {
    match choice {
        ConflictChoice::Ours => hunk.ours.clone(),
        ConflictChoice::Theirs => hunk.theirs.clone(),
        ConflictChoice::Both => format!("{}{}", hunk.ours, hunk.theirs),
        ConflictChoice::BothReversed => format!("{}{}", hunk.theirs, hunk.ours),
    }
}

/// Replaces a single conflict hunk inside `text` according to `choice`.
pub fn resolve_hunk_in_text(text: &str, hunk: &ConflictHunk, choice: ConflictChoice) -> String {
    let replacement = replacement_for_choice(hunk, choice);
    let mut out = String::with_capacity(text.len() + replacement.len());
    out.push_str(&text[..hunk.range.start]);
    out.push_str(&replacement);
    out.push_str(&text[hunk.range.end..]);
    out
}

/// Resolves every parsed conflict hunk in `text` with `choice`.
pub fn resolve_all_hunks(text: &str, choice: ConflictChoice) -> Result<String, String> {
    let hunks = parse_conflict_hunks(text)?;
    if hunks.is_empty() {
        return Ok(text.to_owned());
    }
    let mut out = String::with_capacity(text.len());
    let mut cursor = 0usize;
    for hunk in &hunks {
        out.push_str(&text[cursor..hunk.range.start]);
        out.push_str(&replacement_for_choice(hunk, choice));
        cursor = hunk.range.end;
    }
    out.push_str(&text[cursor..]);
    Ok(out)
}
