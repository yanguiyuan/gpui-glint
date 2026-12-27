use super::Icon;
use crate::theme::ThemePreset;
use std::hash::{Hash, Hasher};

use gpui::{
    InteractiveElement, IntoElement, ParentElement, SharedString, StatefulInteractiveElement,
    Styled, div, px, rgb, rgba,
};

#[derive(Clone, Copy, Default, PartialEq)]
pub enum ButtonKind {
    #[default]
    Primary,
    Tinted,
    Glass,
    Plain,
    Gray,
    Danger,
    DangerTinted,
    /// Borderless and transparent until hovered. For quiet triggers that sit
    /// beside a segmented control or a real primary action, so those keep the
    /// visual weight. Pair with [`Button::foreground`] to tint live state.
    Ghost,
}

/// How much depth a button casts. `Glass` defaults to `Subtle` because it
/// already carries a 1px border and a full `shadow_md` reads too heavy next to
/// flat cards.
#[derive(Clone, Copy, PartialEq)]
pub enum ButtonShadow {
    Flat,
    Subtle,
    Normal,
}

#[derive(Clone, Copy, Default)]
pub enum ButtonSize {
    Large,
    #[default]
    Regular,
    Small,
    Mini,
    /// Text-height, for triggers that share a row with 24px segmented controls.
    Compact,
}

pub struct Button {
    theme: ThemePreset,
    label: SharedString,
    icon: Option<Icon>,
    disclosure: Option<bool>,
    kind: ButtonKind,
    size: ButtonSize,
    pill: bool,
    disabled: bool,
    truncate_label: bool,
    shadow: Option<ButtonShadow>,
    foreground: Option<u32>,
}

impl Button {
    pub fn theme(mut self, theme: ThemePreset) -> Self {
        self.theme = theme;
        self
    }

    pub fn new(label: impl Into<SharedString>) -> Self {
        Self {
            theme: ThemePreset::default(),
            label: label.into(),
            icon: None,
            disclosure: None,
            kind: ButtonKind::Primary,
            size: ButtonSize::Regular,
            pill: false,
            disabled: false,
            truncate_label: false,
            shadow: None,
            foreground: None,
        }
    }

    /// Place an SVG icon before the button label.
    pub fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }
    /// Add a trailing chevron that follows the panel’s expanded state.
    pub fn disclosure(mut self, expanded: bool) -> Self {
        self.disclosure = Some(expanded);
        self
    }

    pub fn kind(mut self, kind: ButtonKind) -> Self {
        self.kind = kind;
        self
    }
    pub fn size(mut self, size: ButtonSize) -> Self {
        self.size = size;
        self
    }
    pub fn pill(mut self) -> Self {
        self.pill = true;
        self
    }
    /// Override the depth this button casts. Defaults to the per-kind choice
    /// (`Glass` is `Subtle`, `Primary`/`Danger` are `Normal`, the rest flat).
    pub fn shadow(mut self, shadow: ButtonShadow) -> Self {
        self.shadow = Some(shadow);
        self
    }
    /// Override the label and icon color, e.g. to tint a `Ghost` trigger while
    /// its work is running.
    pub fn foreground(mut self, color: u32) -> Self {
        self.foreground = Some(color);
        self
    }
    pub fn disabled(mut self) -> Self {
        self.disabled = true;
        self
    }

    pub fn truncate_label(mut self) -> Self {
        self.truncate_label = true;
        self
    }

    pub fn render(self) -> gpui::Stateful<gpui::Div> {
        let theme = self.theme;
        let (height, font_size, padding) = match self.size {
            ButtonSize::Large => (38., 14.5, 20.),
            ButtonSize::Regular => (30., 13.5, 13.),
            ButtonSize::Small => (25., 12.5, 10.),
            ButtonSize::Mini => (21., 11.5, 8.),
            ButtonSize::Compact => (24., 12.5, 6.),
        };
        // `None` background/border means the button paints nothing of its own,
        // which is what `Ghost` needs to stay quiet next to a segmented control.
        let (background, foreground, border, hover, shadow) = match self.kind {
            ButtonKind::Primary => (
                Some(theme.tokens().accent),
                theme.tokens().text_on_accent,
                Some(theme.tokens().accent),
                Some(theme.tokens().accent_border),
                ButtonShadow::Normal,
            ),
            ButtonKind::Tinted => (
                Some(theme.tokens().accent_tint),
                theme.tokens().accent_hover,
                Some(theme.tokens().accent_tint),
                Some(theme.tokens().accent_tint_hover),
                ButtonShadow::Flat,
            ),
            ButtonKind::Glass => (
                Some(theme.tokens().surface),
                theme.tokens().text,
                Some(theme.tokens().border_strong),
                Some(theme.tokens().surface_hover),
                ButtonShadow::Subtle,
            ),
            ButtonKind::Plain => (
                Some(theme.tokens().surface_hover),
                theme.tokens().accent_hover,
                Some(theme.tokens().surface_hover),
                Some(theme.tokens().accent_tint),
                ButtonShadow::Flat,
            ),
            ButtonKind::Gray => (
                Some(theme.tokens().surface_muted),
                theme.tokens().text,
                Some(theme.tokens().surface_muted),
                Some(theme.tokens().surface_hover),
                ButtonShadow::Flat,
            ),
            ButtonKind::Danger => (
                Some(theme.tokens().danger),
                theme.tokens().text_on_accent,
                Some(theme.tokens().danger),
                Some(theme.tokens().danger_hover),
                ButtonShadow::Normal,
            ),
            ButtonKind::DangerTinted => (
                Some(theme.tokens().danger_tint),
                theme.tokens().danger,
                Some(theme.tokens().danger_tint),
                Some(theme.tokens().danger_tint_hover),
                ButtonShadow::Flat,
            ),
            ButtonKind::Ghost => (
                None,
                theme.tokens().text_muted,
                None,
                Some(theme.tokens().surface_hover),
                ButtonShadow::Flat,
            ),
        };
        let foreground = self.foreground.unwrap_or(foreground);
        let shadow = self.shadow.unwrap_or(shadow);
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        self.label.hash(&mut hasher);
        let id = ("glass-button", hasher.finish());
        let mut button = div()
            .id(id)
            .h(px(height))
            .px(px(padding))
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(if self.pill || theme.is_liquid_glass() {
                999.
            } else {
                7.
            }))
            .text_color(rgb(foreground))
            .text_size(px(font_size))
            .font_weight(gpui::FontWeight::MEDIUM)
            .gap(px(6.))
            .children(self.icon.map(|icon| icon.render(font_size)));
        let liquid = theme.is_liquid_glass();
        if liquid && self.kind == ButtonKind::Glass {
            button = button
                .bg(rgba(if theme.is_dark() {
                    0xffffff1a
                } else {
                    0xffffffc8
                }))
                .border_1()
                .border_color(rgba(theme.glass_line()))
                .shadow(super::glass_control_shadows(theme, false));
        } else {
            if let Some(background) = background {
                button = button.bg(rgb(background));
            }
            if let Some(border) = border {
                button = button.border_1().border_color(rgb(border));
            }
        }
        button = if self.truncate_label {
            button
                .min_w_0()
                .overflow_hidden()
                .child(div().min_w_0().truncate().child(self.label))
        } else {
            button.child(self.label)
        };
        button = button.children(
            self.disclosure
                .map(|expanded| Icon::disclosure(font_size, expanded)),
        );
        if self.disabled {
            button = button.opacity(0.45);
        } else {
            button = button
                .cursor_pointer()
                .hover(move |style| match hover {
                    Some(hover) => style.bg(rgb(hover)),
                    None => style,
                })
                .active(move |style| style.opacity(0.82));
        }
        if liquid && self.kind == ButtonKind::Primary {
            button = button.shadow(super::glass_control_shadows(theme, true));
        } else if !(liquid && self.kind == ButtonKind::Glass) {
            button = match shadow {
                ButtonShadow::Flat => button,
                ButtonShadow::Subtle => button.shadow_xs(),
                ButtonShadow::Normal => button.shadow_md(),
            };
        }
        button
    }
}

impl IntoElement for Button {
    type Element = gpui::Stateful<gpui::Div>;

    fn into_element(self) -> Self::Element {
        self.render()
    }
}
