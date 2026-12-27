//! Declarative floating-island, frosted-overlay, and glass-shadow helpers
//! driven by [`crate::theme::ThemeChrome`].

use crate::theme::ThemePreset;
use gpui::{BoxShadow, Styled, point, px, rgb, rgb_to_hsla, rgba};

/// Role of a floating island container inside a workspace shell.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IslandSurface {
    Sidebar,
    Panel,
    Workspace,
}

/// Role of a floating overlay, popover, dialog, or composer card.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OverlaySurface {
    Menu,
    CommandPalette,
    Dropdown,
    Select,
    ThemeSelector,
    Popover,
    Dialog,
    Composer,
}

/// Ambient outer drop shadow plus inset top-edge specular gleam for Liquid Glass islands.
pub fn glass_island_shadows(theme: ThemePreset) -> Vec<BoxShadow> {
    let chrome = theme.chrome();
    vec![
        BoxShadow {
            inset: false,
            color: rgb_to_hsla(rgba(chrome.shadow_color)),
            offset: point(px(0.), px(4.)),
            blur_radius: px(18.),
            spread_radius: px(-4.),
        },
        BoxShadow {
            inset: true,
            color: rgb_to_hsla(rgba(chrome.rim_highlight)),
            offset: point(px(0.), px(1.)),
            blur_radius: px(1.),
            spread_radius: px(0.),
        },
    ]
}

/// Ambient shadow plus inset top specular rim for Liquid Glass buttons.
pub fn glass_control_shadows(theme: ThemePreset, primary: bool) -> Vec<BoxShadow> {
    let chrome = theme.chrome();
    let (offset_y, blur, rim) = if primary {
        (3., 10., 0xffffff4d)
    } else {
        (2., 8., chrome.rim_highlight)
    };
    vec![
        BoxShadow {
            inset: false,
            color: rgb_to_hsla(rgba(chrome.shadow_color)),
            offset: point(px(0.), px(offset_y)),
            blur_radius: px(blur),
            spread_radius: px(-2.),
        },
        BoxShadow {
            inset: true,
            color: rgb_to_hsla(rgba(rim)),
            offset: point(px(0.), px(1.)),
            blur_radius: px(1.),
            spread_radius: px(0.),
        },
    ]
}

/// Fluent styling helpers backed by [`crate::theme::ThemeChrome`].
pub trait ThemeSurfaceExt: Styled + Sized {
    /// Styles this element as a rounded floating island card for `theme`.
    fn island_surface(self, theme: ThemePreset, surface: IslandSurface) -> Self {
        let chrome = theme.chrome();
        let p = theme.palette();
        let el = self
            .rounded(px(chrome.island_radius))
            .border_1()
            .border_color(rgba(chrome.glass_line))
            .overflow_hidden();
        if chrome.liquid_glass {
            let (fill, blur) = match surface {
                IslandSurface::Sidebar => (chrome.panel_material, chrome.sidebar_blur),
                IslandSurface::Panel => (chrome.panel_material, chrome.island_blur),
                IslandSurface::Workspace => (chrome.workspace_material, chrome.island_blur),
            };
            el.bg(rgba(fill)).backdrop_blur(px(blur))
        } else {
            let fill = match surface {
                IslandSurface::Sidebar | IslandSurface::Panel => p.panel,
                IslandSurface::Workspace => p.workspace,
            };
            el.bg(rgb(fill))
        }
    }

    /// Styles this element as a floating island card with ambient shadow and
    /// inset specular rim when the theme uses Liquid Glass.
    fn island_surface_elevated(self, theme: ThemePreset, surface: IslandSurface) -> Self {
        let el = self.island_surface(theme, surface);
        if theme.chrome().liquid_glass {
            el.shadow(glass_island_shadows(theme))
        } else {
            el
        }
    }

    /// Styles this element as a frosted overlay, popover, dialog, or composer card.
    fn glass_overlay(
        self,
        theme: ThemePreset,
        surface: OverlaySurface,
        reduce_transparency: bool,
    ) -> Self {
        let chrome = theme.chrome();
        let p = theme.palette();
        let liquid = chrome.liquid_glass;
        let glass = chrome.glass_blur && !reduce_transparency;

        match surface {
            OverlaySurface::Popover | OverlaySurface::Dialog => {
                let (glass_radius, flat_radius, blur) = match surface {
                    OverlaySurface::Popover => (16., 9., 36.),
                    OverlaySurface::Dialog => (20., 12., 40.),
                    _ => unreachable!(),
                };
                if liquid {
                    let el = self
                        .rounded(px(glass_radius))
                        .border_1()
                        .border_color(rgba(chrome.glass_line))
                        .bg(rgba(chrome.menu_material));
                    if !reduce_transparency {
                        el.backdrop_blur(px(blur))
                    } else {
                        el
                    }
                } else {
                    self.rounded(px(flat_radius))
                        .border_1()
                        .border_color(rgb(p.border))
                        .bg(rgb(p.surface))
                }
            }
            OverlaySurface::Composer => {
                let el = self
                    .rounded(px(if liquid { 20. } else { 14. }))
                    .border_1()
                    .border_color(if theme.is_dark() || liquid {
                        rgba(chrome.glass_line)
                    } else {
                        rgb(p.border).into()
                    });
                if liquid && glass {
                    el.bg(rgba(chrome.menu_material)).backdrop_blur(px(32.))
                } else {
                    el.bg(rgb(p.surface))
                }
            }
            OverlaySurface::Menu
            | OverlaySurface::CommandPalette
            | OverlaySurface::Dropdown
            | OverlaySurface::Select
            | OverlaySurface::ThemeSelector => {
                let radius = match (surface, liquid) {
                    (OverlaySurface::Menu, true) => 16.,
                    (OverlaySurface::Menu, false) => 12.,
                    (OverlaySurface::CommandPalette, true) => 20.,
                    (OverlaySurface::CommandPalette, false) => 16.,
                    (OverlaySurface::Dropdown, true) => 18.,
                    (OverlaySurface::Dropdown, false) => 15.,
                    (OverlaySurface::Select, true) => 16.,
                    (OverlaySurface::Select, false) => 10.,
                    (OverlaySurface::ThemeSelector, true) => 16.,
                    (OverlaySurface::ThemeSelector, false) => 11.,
                    _ => unreachable!(),
                };
                let flat_border = if matches!(surface, OverlaySurface::Dropdown) {
                    theme.tokens().border_subtle
                } else {
                    p.border
                };
                let el = self.rounded(px(radius)).border_1().border_color(
                    if chrome.glass_blur {
                        rgba(chrome.glass_line)
                    } else {
                        rgb(flat_border).into()
                    },
                );
                if glass {
                    el.bg(rgba(chrome.menu_material))
                        .backdrop_blur(px(chrome.overlay_blur))
                } else {
                    el.bg(rgb(p.surface))
                }
            }
        }
    }
}

impl<T: Styled + Sized> ThemeSurfaceExt for T {}
