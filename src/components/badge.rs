use crate::theme::ThemePreset;
use gpui::{IntoElement, ParentElement, SharedString, Styled, div, px, rgb};

use super::Icon;

#[derive(Clone, Copy)]
pub enum ContentType {
    Video,
    ImageGroup,
    Text,
    Link,
    Document,
}

impl ContentType {
    pub fn label(self) -> &'static str {
        match self {
            Self::Video => "视频",
            Self::ImageGroup => "图集",
            Self::Text => "文本",
            Self::Link => "链接",
            Self::Document => "文档",
        }
    }

    pub fn icon(self) -> Icon {
        match self {
            Self::Video => Icon::Video,
            Self::ImageGroup => Icon::ImageGroup,
            Self::Text => Icon::Text,
            Self::Link => Icon::External,
            Self::Document => Icon::Script,
        }
    }
}

/// A light glass pill that identifies a resource type and its item count.
pub struct ContentBadge {
    theme: ThemePreset,
    content_type: ContentType,
    count: u32,
}

impl ContentBadge {
    pub fn theme(mut self, theme: ThemePreset) -> Self {
        self.theme = theme;
        self
    }

    pub fn new(content_type: ContentType, count: u32) -> Self {
        Self {
            theme: ThemePreset::default(),
            content_type,
            count,
        }
    }

    pub fn render(self) -> gpui::Div {
        let theme = self.theme;
        div()
            .h(px(30.))
            .px(px(12.))
            .flex()
            .items_center()
            .gap_2()
            .rounded(px(999.))
            .bg(rgb(theme.palette().surface))
            .text_color(rgb(theme.tokens().text_secondary))
            .text_size(px(13.))
            .child(self.content_type.icon().render(14.))
            .child(self.content_type.label())
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(rgb(theme.tokens().text_muted))
                    .child(self.count.to_string()),
            )
    }
}

impl IntoElement for ContentBadge {
    type Element = gpui::Div;

    fn into_element(self) -> Self::Element {
        self.render()
    }
}

#[derive(Clone, Copy, Default)]
pub enum TagBadgeKind {
    #[default]
    Tag,
    Synced,
    RealData,
    Metadata,
}

/// A content tag or a softly tinted state label.
pub struct TagBadge {
    theme: ThemePreset,
    label: SharedString,
    kind: TagBadgeKind,
    compact: bool,
}

impl TagBadge {
    pub fn theme(mut self, theme: ThemePreset) -> Self {
        self.theme = theme;
        self
    }

    pub fn new(label: impl Into<SharedString>) -> Self {
        Self {
            theme: ThemePreset::default(),
            label: label.into(),
            kind: TagBadgeKind::Tag,
            compact: false,
        }
    }

    pub fn kind(mut self, kind: TagBadgeKind) -> Self {
        self.kind = kind;
        self
    }
    /// A small inline label for dense lists and metadata.
    pub fn compact(mut self) -> Self {
        self.compact = true;
        self
    }

    pub fn render(self) -> gpui::Div {
        let theme = self.theme;
        let compact = self.compact || matches!(self.kind, TagBadgeKind::Metadata);
        let (background, foreground, border, prefix) = match self.kind {
            TagBadgeKind::Tag => (
                theme.tokens().surface_hover,
                theme.tokens().text_secondary,
                theme.tokens().border_subtle,
                "# ",
            ),
            TagBadgeKind::Synced => (
                theme.tokens().accent_tint,
                theme.tokens().accent,
                theme.tokens().accent_tint,
                "",
            ),
            TagBadgeKind::RealData => (
                theme.tokens().success_tint,
                theme.tokens().success,
                theme.tokens().success_tint,
                "",
            ),
            TagBadgeKind::Metadata => (
                theme.palette().panel,
                theme.palette().text_muted,
                theme.palette().border,
                "",
            ),
        };
        div()
            .h(px(if compact { 18. } else { 30. }))
            .px(px(if compact { 6. } else { 12. }))
            .flex()
            .items_center()
            .rounded(px(if compact { 4. } else { 999. }))
            .border_1()
            .border_color(rgb(border))
            .bg(rgb(background))
            .text_color(rgb(foreground))
            .text_size(px(if compact { 10. } else { 13. }))
            .child(format!("{prefix}{}", self.label))
    }
}

impl IntoElement for TagBadge {
    type Element = gpui::Div;

    fn into_element(self) -> Self::Element {
        self.render()
    }
}

#[derive(Clone, Copy, Default)]
pub enum CountBadgeKind {
    #[default]
    Unread,
    Muted,
    Pro,
}

/// Compact numeric or tier marker. Keep the red treatment for unread counts.
pub struct CountBadge {
    theme: ThemePreset,
    label: SharedString,
    kind: CountBadgeKind,
}

impl CountBadge {
    pub fn theme(mut self, theme: ThemePreset) -> Self {
        self.theme = theme;
        self
    }

    pub fn new(label: impl Into<SharedString>) -> Self {
        Self {
            theme: ThemePreset::default(),
            label: label.into(),
            kind: CountBadgeKind::Unread,
        }
    }

    pub fn kind(mut self, kind: CountBadgeKind) -> Self {
        self.kind = kind;
        self
    }

    pub fn render(self) -> gpui::Div {
        let theme = self.theme;
        let (background, foreground, horizontal_padding, shadow) = match self.kind {
            CountBadgeKind::Unread => (theme.tokens().danger_hover, 0xffffff, 10., true),
            CountBadgeKind::Muted => (
                theme.tokens().surface_muted,
                theme.tokens().text_secondary,
                9.,
                false,
            ),
            CountBadgeKind::Pro => (0xd83bb4, 0xffffff, 12., true),
        };
        let badge = div()
            .h(px(25.))
            .px(px(horizontal_padding))
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(999.))
            .bg(rgb(background))
            .text_color(rgb(foreground))
            .text_size(px(12.5))
            .font_weight(gpui::FontWeight::MEDIUM)
            .child(self.label);
        if shadow { badge.shadow_sm() } else { badge }
    }
}

impl IntoElement for CountBadge {
    type Element = gpui::Div;

    fn into_element(self) -> Self::Element {
        self.render()
    }
}

#[derive(Clone, Copy, Default)]
pub enum OverlayBadgeKind {
    #[default]
    Index,
    Rating,
    Media,
}

/// A small label designed to sit over thumbnails and other colorful surfaces.
pub struct OverlayBadge {
    theme: ThemePreset,
    label: SharedString,
    kind: OverlayBadgeKind,
    count: Option<u32>,
}

impl OverlayBadge {
    pub fn theme(mut self, theme: ThemePreset) -> Self {
        self.theme = theme;
        self
    }

    pub fn new(label: impl Into<SharedString>) -> Self {
        Self {
            theme: ThemePreset::default(),
            label: label.into(),
            kind: OverlayBadgeKind::Index,
            count: None,
        }
    }

    pub fn rating(label: impl Into<SharedString>) -> Self {
        Self {
            theme: ThemePreset::default(),
            label: label.into(),
            kind: OverlayBadgeKind::Rating,
            count: None,
        }
    }

    pub fn media(label: impl Into<SharedString>, count: u32) -> Self {
        Self {
            theme: ThemePreset::default(),
            label: label.into(),
            kind: OverlayBadgeKind::Media,
            count: Some(count),
        }
    }

    pub fn render(self) -> gpui::Div {
        let theme = self.theme;
        let (background, foreground, border) = match self.kind {
            OverlayBadgeKind::Index => (0x292a35, 0xffffff, 0x494a55),
            OverlayBadgeKind::Rating => (
                theme.tokens().surface_hover,
                theme.tokens().text,
                theme.tokens().border_subtle,
            ),
            OverlayBadgeKind::Media => (
                theme.tokens().surface_muted,
                theme.tokens().text_secondary,
                theme.tokens().surface_hover,
            ),
        };
        let mut badge = div()
            .h(px(26.))
            .px(px(10.))
            .flex()
            .items_center()
            .gap(px(5.))
            .rounded(px(8.))
            .border_1()
            .border_color(rgb(border))
            .bg(rgb(background))
            .text_color(rgb(foreground))
            .text_size(px(12.5));
        match self.kind {
            OverlayBadgeKind::Index => {
                badge = badge.child(self.label);
            }
            OverlayBadgeKind::Rating => {
                badge = badge
                    .rounded(px(9.))
                    .child(
                        div()
                            .text_color(rgb(theme.tokens().warning_bright))
                            .child("★"),
                    )
                    .child(self.label);
            }
            OverlayBadgeKind::Media => {
                badge = badge
                    .rounded(px(999.))
                    .child(Icon::Play.render(11.))
                    .child(self.label);
                if let Some(count) = self.count {
                    badge = badge.child(count.to_string());
                }
            }
        }
        badge
    }
}

impl IntoElement for OverlayBadge {
    type Element = gpui::Div;

    fn into_element(self) -> Self::Element {
        self.render()
    }
}

#[derive(Clone, Copy)]
pub enum ReadStatus {
    Unread,
    Read,
    Partial,
    Failed,
}

/// A color dot and label for read/conversion state. Red is reserved for errors.
pub struct StatusBadge {
    theme: ThemePreset,
    status: ReadStatus,
}

impl StatusBadge {
    pub fn theme(mut self, theme: ThemePreset) -> Self {
        self.theme = theme;
        self
    }

    pub fn new(status: ReadStatus) -> Self {
        Self {
            theme: ThemePreset::default(),
            status,
        }
    }

    pub fn render(self) -> gpui::Div {
        let theme = self.theme;
        let (label, color) = match self.status {
            ReadStatus::Unread => ("未看", theme.tokens().text_muted),
            ReadStatus::Read => ("已看", theme.tokens().accent),
            ReadStatus::Partial => ("看到一半", theme.tokens().warning_bright),
            ReadStatus::Failed => ("转码失败", theme.tokens().danger_hover),
        };
        div()
            .flex()
            .items_center()
            .gap_2()
            .text_size(px(14.))
            .text_color(rgb(color))
            .child(div().size(px(9.)).rounded(px(999.)).bg(rgb(color)))
            .child(label)
    }
}

impl IntoElement for StatusBadge {
    type Element = gpui::Div;

    fn into_element(self) -> Self::Element {
        self.render()
    }
}

/// Semantic tone for compact inline badges (status pills, HTTP methods, metadata tags).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BadgeTone {
    #[default]
    Neutral,
    Accent,
    Success,
    Warning,
    Danger,
}

/// Compact 11px tinted inline badge driven by theme semantic tokens.
pub struct ToneBadge {
    label: SharedString,
    tone: BadgeTone,
    theme: ThemePreset,
    mono: bool,
    bold: bool,
}

impl ToneBadge {
    pub fn new(label: impl Into<SharedString>) -> Self {
        Self {
            label: label.into(),
            tone: BadgeTone::Neutral,
            theme: ThemePreset::default(),
            mono: false,
            bold: false,
        }
    }

    pub fn tone(mut self, tone: BadgeTone) -> Self {
        self.tone = tone;
        self
    }

    pub fn theme(mut self, theme: ThemePreset) -> Self {
        self.theme = theme;
        self
    }

    pub fn mono(mut self, mono: bool) -> Self {
        self.mono = mono;
        self
    }

    pub fn bold(mut self, bold: bool) -> Self {
        self.bold = bold;
        self
    }

    pub fn render(self) -> gpui::Div {
        let p = self.theme.palette();
        let t = self.theme.tokens();
        let (bg, fg) = match self.tone {
            BadgeTone::Neutral => (p.surface_subtle, p.text_muted),
            BadgeTone::Accent => (p.accent_tint, p.accent),
            BadgeTone::Success => (t.success_tint, t.success),
            BadgeTone::Warning => (t.warning_tint, t.warning),
            BadgeTone::Danger => (t.danger_tint, t.danger),
        };
        let mut el = div()
            .px(px(6.))
            .py(px(1.))
            .rounded(px(4.))
            .bg(rgb(bg))
            .text_size(px(11.))
            .line_height(px(16.))
            .text_color(rgb(fg))
            .flex_shrink_0()
            .child(self.label);
        if self.mono {
            el = el.font_family(crate::code_font::family());
        }
        if self.bold {
            el = el.font_weight(gpui::FontWeight::SEMIBOLD);
        }
        el
    }
}

impl IntoElement for ToneBadge {
    type Element = gpui::Div;

    fn into_element(self) -> Self::Element {
        self.render()
    }
}

#[cfg(test)]
mod tone_badge_tests {
    use super::*;
    use gpui::{Context, InteractiveElement, Render, Window};

    struct BadgeHost;

    impl Render for BadgeHost {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
                .flex()
                .gap_2()
                .child(
                    ToneBadge::new("GET")
                        .tone(BadgeTone::Success)
                        .mono(true)
                        .bold(true)
                        .render()
                        .debug_selector(|| "tone-badge-success".into()),
                )
                .child(
                    ToneBadge::new("ERR")
                        .tone(BadgeTone::Danger)
                        .render()
                        .debug_selector(|| "tone-badge-danger".into()),
                )
        }
    }

    #[gpui::test]
    fn tone_badge_renders_all_tones(cx: &mut gpui::TestAppContext) {
        let (_host, window) = cx.add_window_view(|_, _| BadgeHost);
        window.run_until_parked();
        assert!(window.debug_bounds("tone-badge-success").is_some());
        assert!(window.debug_bounds("tone-badge-danger").is_some());
    }
}
