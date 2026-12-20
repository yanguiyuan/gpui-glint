use super::Icon;
use crate::theme::ThemePreset;

/// Semantic category for a Markdown alert / callout block (`> [!TYPE]`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CalloutKind {
    Note,
    Tip,
    Important,
    Warning,
    Caution,
    Decision,
    Evidence,
}

impl CalloutKind {
    pub fn from_tag(tag: &str) -> Option<Self> {
        match tag.trim().to_ascii_uppercase().as_str() {
            "NOTE" => Some(Self::Note),
            "TIP" => Some(Self::Tip),
            "IMPORTANT" => Some(Self::Important),
            "WARNING" => Some(Self::Warning),
            "CAUTION" => Some(Self::Caution),
            "DECISION" => Some(Self::Decision),
            "EVIDENCE" => Some(Self::Evidence),
            _ => None,
        }
    }

    pub fn default_title(self) -> &'static str {
        match self {
            Self::Note => "说明",
            Self::Tip => "提示",
            Self::Important => "重要",
            Self::Warning => "警告",
            Self::Caution => "注意",
            Self::Decision => "决策",
            Self::Evidence => "依据",
        }
    }

    pub fn icon(self) -> Icon {
        match self {
            Self::Note => Icon::MessageCircle,
            Self::Tip => Icon::Sparkles,
            Self::Important => Icon::Star,
            Self::Warning => Icon::Shield,
            Self::Caution => Icon::GitConflict,
            Self::Decision => Icon::CheckCircle,
            Self::Evidence => Icon::Link,
        }
    }

    /// Returns `(accent_bar_and_title, bg_tint, border_color)` derived from the theme.
    pub fn colors(self, theme: ThemePreset) -> (u32, u32, u32) {
        let t = theme.tokens();
        let dark = theme.is_dark();
        let bg_default = if dark {
            theme.palette().panel
        } else {
            t.surface_subtle
        };
        match self {
            Self::Note | Self::Important => (t.accent, t.accent_tint, t.border_subtle),
            Self::Tip | Self::Decision => (t.success, t.success_tint, t.border_subtle),
            Self::Warning => (t.warning, t.warning_tint, t.border_subtle),
            Self::Caution => (t.danger, t.danger_tint, t.border_subtle),
            Self::Evidence => (t.text_secondary, bg_default, t.border_subtle),
        }
    }
}

/// Parsed header of a callout block quote.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CalloutHeader {
    pub kind: CalloutKind,
    pub title: String,
    /// `Some(true)` means default collapsed (`-`), `Some(false)` means default expanded (`+`),
    /// and `None` means non-collapsible.
    pub collapsible: Option<bool>,
}

/// Parse the leading line of a block quote for a `[!TYPE][+-]? Title` marker.
pub fn parse_callout_marker(first_line: &str) -> Option<CalloutHeader> {
    let trimmed = first_line.trim_start();
    let rest = trimmed.strip_prefix("[!")?;
    let end = rest.find(']')?;
    let tag = &rest[..end];
    let kind = CalloutKind::from_tag(tag)?;
    let mut after = &rest[end + 1..];

    let collapsible = if let Some(stripped) = after.strip_prefix('-') {
        if stripped.is_empty() || stripped.starts_with(char::is_whitespace) {
            after = stripped;
            Some(true)
        } else {
            None
        }
    } else if let Some(stripped) = after.strip_prefix('+') {
        if stripped.is_empty() || stripped.starts_with(char::is_whitespace) {
            after = stripped;
            Some(false)
        } else {
            None
        }
    } else {
        None
    };

    let custom_title = after.trim();
    let title = if custom_title.is_empty() {
        kind.default_title().to_owned()
    } else {
        custom_title.to_owned()
    };

    Some(CalloutHeader {
        kind,
        title,
        collapsible,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_all_callout_kinds_case_insensitively() {
        let cases = [
            ("[!NOTE]", CalloutKind::Note, "说明"),
            ("[!tip]", CalloutKind::Tip, "提示"),
            ("[!Important]", CalloutKind::Important, "重要"),
            ("[!WARNING]", CalloutKind::Warning, "警告"),
            ("[!caution]", CalloutKind::Caution, "注意"),
            ("[!DECISION]", CalloutKind::Decision, "决策"),
            ("[!Evidence]", CalloutKind::Evidence, "依据"),
        ];
        for (input, kind, default_title) in cases {
            let header = parse_callout_marker(input).unwrap();
            assert_eq!(header.kind, kind);
            assert_eq!(header.title, default_title);
            assert_eq!(header.collapsible, None);
        }
    }

    #[test]
    fn parses_collapsible_flags_and_custom_title() {
        let collapsed = parse_callout_marker("[!NOTE]- 点击展开背景").unwrap();
        assert_eq!(collapsed.kind, CalloutKind::Note);
        assert_eq!(collapsed.title, "点击展开背景");
        assert_eq!(collapsed.collapsible, Some(true));

        let expanded = parse_callout_marker("  [!DECISION]+ 采用原生绘制").unwrap();
        assert_eq!(expanded.kind, CalloutKind::Decision);
        assert_eq!(expanded.title, "采用原生绘制");
        assert_eq!(expanded.collapsible, Some(false));

        let bare_collapsed = parse_callout_marker("[!WARNING]-").unwrap();
        assert_eq!(bare_collapsed.title, "警告");
        assert_eq!(bare_collapsed.collapsible, Some(true));
    }

    #[test]
    fn rejects_non_callout_lines() {
        assert!(parse_callout_marker("普通引用内容").is_none());
        assert!(parse_callout_marker("[!UNKNOWN] 未知类型").is_none());
        assert!(parse_callout_marker("[!NOTE 缺少闭合").is_none());
        assert!(parse_callout_marker("[NOTE] 缺少感叹号").is_none());
    }

    #[test]
    fn non_space_dash_is_part_of_title_not_collapsible_flag() {
        let header = parse_callout_marker("[!NOTE]-foo").unwrap();
        assert_eq!(header.collapsible, None);
        assert_eq!(header.title, "-foo");
    }
}
