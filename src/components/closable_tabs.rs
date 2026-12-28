use std::rc::Rc;

use gpui::{
    AnyElement, App, IntoElement, MouseButton, MouseDownEvent, ParentElement, Pixels, Point,
    SharedString, Styled, Window, div, prelude::*, px, rgb, rgba,
};

use super::{Icon, IconButton};
use crate::theme::ThemePreset;

type TabHandler = Rc<dyn Fn(u64, &mut Window, &mut App)>;
type AddHandler = Rc<dyn Fn(&mut Window, &mut App)>;
/// 右键点击标签时回调：(标签 id, 鼠标位置)，菜单由调用方渲染。
type ContextHandler = Rc<dyn Fn(u64, Point<Pixels>, &mut Window, &mut App)>;

/// 空间不足时标签可压缩到的最小宽度，保证关闭按钮仍然可见。
const MIN_TAB_WIDTH: f32 = 64.;
/// 标签在空间充足时的最大宽度。
const MAX_TAB_WIDTH: f32 = 240.;

/// A tab with a stable identity, label, and optional leading icon.
pub struct ClosableTab {
    pub id: u64,
    pub label: SharedString,
    pub icon: Option<Icon>,
    pub icon_color: Option<u32>,
    pub status_dot: Option<u32>,
    pub badge: Option<SharedString>,
    pub tooltip: Option<SharedString>,
    pub modified: bool,
}

impl ClosableTab {
    pub fn new(id: u64, label: impl Into<SharedString>) -> Self {
        Self {
            id,
            label: label.into(),
            icon: None,
            icon_color: None,
            status_dot: None,
            badge: None,
            tooltip: None,
            modified: false,
        }
    }

    /// Marks the tab as having unsaved changes.
    pub fn modified(mut self, modified: bool) -> Self {
        self.modified = modified;
        self
    }

    pub fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }

    pub fn icon_color(mut self, color: u32) -> Self {
        self.icon_color = Some(color);
        self
    }

    pub fn status_dot(mut self, color: u32) -> Self {
        self.status_dot = Some(color);
        self
    }

    pub fn badge(mut self, badge: impl Into<SharedString>) -> Self {
        self.badge = Some(badge.into());
        self
    }

    pub fn tooltip(mut self, tooltip: impl Into<SharedString>) -> Self {
        self.tooltip = Some(tooltip.into());
        self
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ClosableTabsVariant {
    /// Traditional folder-style tabs flush with the panel below.
    #[default]
    Folder,
    /// Compact rounded pill tabs floating inside the panel header.
    Pill,
    /// Multi-document pill tabs with elevated active surface and hover-revealed close icons.
    DocumentPill,
}

/// A document-style card with closable folder tabs. The active tab shares the
/// card surface and merges seamlessly into the panel below; the parent owns
/// selection and removal.
pub struct ClosableTabs {
    tabs: Vec<ClosableTab>,
    selected: Option<u64>,
    theme: ThemePreset,
    variant: ClosableTabsVariant,
    on_select: Option<TabHandler>,
    on_close: Option<TabHandler>,
    on_context: Option<ContextHandler>,
    on_add: Option<AddHandler>,
    contents: Vec<(u64, AnyElement)>,
    empty_content: Option<AnyElement>,
    fill_height: bool,
    content_padding: f32,
    trailing: Option<AnyElement>,
}

impl ClosableTabs {
    pub fn new(tabs: impl IntoIterator<Item = ClosableTab>) -> Self {
        Self {
            tabs: tabs.into_iter().collect(),
            selected: None,
            theme: ThemePreset::default(),
            variant: ClosableTabsVariant::Folder,
            on_select: None,
            on_close: None,
            on_context: None,
            on_add: None,
            contents: Vec::new(),
            empty_content: None,
            fill_height: false,
            content_padding: 20.,
            trailing: None,
        }
    }

    pub fn selected(mut self, selected: Option<u64>) -> Self {
        self.selected = selected;
        self
    }

    pub fn theme(mut self, theme: ThemePreset) -> Self {
        self.theme = theme;
        self
    }

    pub fn variant(mut self, variant: ClosableTabsVariant) -> Self {
        self.variant = variant;
        self
    }

    pub fn pills(mut self, pills: bool) -> Self {
        self.variant = if pills {
            ClosableTabsVariant::Pill
        } else {
            ClosableTabsVariant::Folder
        };
        self
    }

    /// Fills the parent's height and lets the selected content use the remaining space.
    pub fn fill_height(mut self) -> Self {
        self.fill_height = true;
        self
    }

    /// Sets the content panel's padding in pixels. Defaults to 20px.
    pub fn content_padding(mut self, padding: f32) -> Self {
        self.content_padding = padding.max(0.);
        self
    }

    /// Fixed actions to the right of the scrollable tab strip.
    pub fn trailing(mut self, actions: impl IntoElement) -> Self {
        self.trailing = Some(actions.into_any_element());
        self
    }

    /// Registers the panel content shown when the tab with this id is active.
    pub fn content(mut self, id: u64, content: impl IntoElement) -> Self {
        self.contents.push((id, content.into_any_element()));
        self
    }

    /// Registers fallback content shown in the panel when no tab is selected
    /// or the selected tab has no registered content.
    pub fn empty_content(mut self, content: impl IntoElement) -> Self {
        self.empty_content = Some(content.into_any_element());
        self
    }

    pub fn on_select(mut self, handler: impl Fn(u64, &mut Window, &mut App) + 'static) -> Self {
        self.on_select = Some(Rc::new(handler));
        self
    }

    pub fn on_close(mut self, handler: impl Fn(u64, &mut Window, &mut App) + 'static) -> Self {
        self.on_close = Some(Rc::new(handler));
        self
    }

    /// 右键点击标签时回调，调用方负责在给定位置渲染上下文菜单。
    pub fn on_context(
        mut self,
        handler: impl Fn(u64, Point<Pixels>, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_context = Some(Rc::new(handler));
        self
    }

    /// Shows a trailing plus button. The caller owns creating or opening the new tab.
    /// The button remains available when all tabs are closed.
    pub fn on_add(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_add = Some(Rc::new(handler));
        self
    }

    pub fn render(mut self) -> gpui::Div {
        if self.tabs.is_empty()
            && self.on_add.is_none()
            && self.trailing.is_none()
            && self.empty_content.is_none()
        {
            return div();
        }
        let p = self.theme.palette();
        let dark = self.theme.is_dark();
        let mut active_content = None;
        if let Some(selected) = self.selected
            && let Some(index) = self.contents.iter().position(|(id, _)| *id == selected)
        {
            active_content = Some(self.contents.remove(index).1);
        }

        let is_pill = self.variant == ClosableTabsVariant::Pill;
        let is_doc_pill = self.variant == ClosableTabsVariant::DocumentPill;
        let is_folder = self.variant == ClosableTabsVariant::Folder;
        let solid_ide = self.theme.is_solid_ide_dark();
        let is_jb_dark = self.theme == ThemePreset::JetBrainsDark;
        let is_islands = self.theme.uses_floating_islands();
        let is_liquid = self.theme.is_liquid_glass();
        let tokens = self.theme.tokens();
        let header_bg = if is_liquid {
            rgba(0x00000000)
        } else if is_jb_dark {
            rgb(p.workspace)
        } else if solid_ide {
            rgb(p.panel)
        } else if is_pill {
            if dark {
                rgba(0xffffff0b)
            } else {
                rgb(p.surface)
            }
        } else if is_doc_pill {
            if dark { rgba(0xffffff03) } else { rgb(p.panel) }
        } else if dark {
            rgba(0xffffff03)
        } else {
            rgb(p.canvas)
        };
        let header_border = if is_islands {
            tokens.border_subtle
        } else {
            p.border
        };
        let header_radius = px(if is_liquid {
            15.
        } else if is_islands {
            9.
        } else {
            12.
        });
        let mut strip = div()
            .id("glass-closable-tabs")
            .w_full()
            .min_w_0()
            .flex_shrink_0()
            .h(px(if is_pill { 36. } else { 44. }))
            .when(self.trailing.is_none(), |strip| {
                strip
                    .rounded_t(header_radius)
                    .bg(header_bg)
                    .border_b_1()
                    .border_color(rgb(header_border))
            })
            .when(is_pill, |strip| strip.py(px(5.)).px(px(8.)).items_center())
            .when(is_doc_pill, |strip| {
                strip.py(px(7.)).px(px(8.)).items_center()
            })
            .when(is_folder, |strip| strip.pt(px(6.)).px(px(6.)).items_end())
            // 标签变多时优先压缩自身宽度，只有压缩到最小宽度仍然放不下时才横向滚动。
            .max_w_full()
            .overflow_x_scroll()
            .flex()
            .gap_1()
            .text_size(px(12.5));

        let has_tabs = !self.tabs.is_empty();
        for tab in self.tabs {
            let active = self.selected == Some(tab.id);
            let select = self.on_select.clone();
            let close = self.on_close.clone();
            let group_name: SharedString = format!("closable-tab-{}", tab.id).into();
            let mut label = div()
                .min_w_0()
                .flex()
                .items_center()
                .gap(px(if is_doc_pill { 6. } else { 8. }));
            if let Some(dot_color) = tab.status_dot {
                label = label.child(
                    div()
                        .size(px(6.))
                        .rounded_full()
                        .flex_shrink_0()
                        .bg(rgb(dot_color)),
                );
            } else if let Some(icon) = tab.icon {
                let svg = icon.render(14.).flex_shrink_0();
                let svg = if let Some(color) = tab.icon_color {
                    svg.text_color(rgb(color))
                } else {
                    svg
                };
                label = label.child(svg);
            }
            label = label.child(div().min_w_0().truncate().child(tab.label));
            if let Some(badge) = tab.badge {
                label = label.child(
                    div()
                        .flex_shrink_0()
                        .px(px(4.))
                        .py(px(1.))
                        .rounded(px(4.))
                        .bg(if dark {
                            rgba(0xffffff10)
                        } else {
                            rgb(p.surface_subtle)
                        })
                        .text_size(px(10.))
                        .text_color(rgb(p.text_muted))
                        .child(badge),
                );
            }
            if tab.modified {
                label = label.child(
                    div()
                        .text_size(px(10.))
                        .text_color(rgb(p.accent))
                        .child("●"),
                );
            }

            let mut item = div()
                .id(("glass-closable-tab", tab.id))
                .debug_selector(move || format!("glass-closable-tab:{}", tab.id))
                .group(group_name.clone())
                .when_some(tab.tooltip, |item, tip| {
                    let theme = self.theme;
                    item.tooltip(move |_, cx| {
                        super::tooltip::tooltip_view(tip.clone(), theme, cx)
                    })
                })
                .h(px(if is_pill {
                    26.
                } else if is_doc_pill {
                    28.
                } else {
                    37.
                }))
                // 不再固定宽度：标签多时按比例压缩，标签少时最多 240px。
                .min_w(px(if is_pill {
                    72.
                } else if is_doc_pill {
                    104.
                } else {
                    MIN_TAB_WIDTH
                }))
                .max_w(px(if is_pill {
                    180.
                } else if is_doc_pill {
                    210.
                } else {
                    MAX_TAB_WIDTH
                }))
                .px(px(if is_pill {
                    10.
                } else if is_doc_pill {
                    9.
                } else {
                    12.
                }))
                .flex_shrink_1()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(if is_doc_pill { 6. } else { 8. }))
                .overflow_hidden()
                .when(is_pill || is_doc_pill, |item| {
                    item.rounded(px(if is_liquid { 999. } else { 7. }))
                })
                .when(is_folder, |item| item.rounded_t(px(9.)))
                .when(is_jb_dark && is_doc_pill, |item| item.relative())
                .when(active, |item| {
                    item.bg(if is_liquid {
                        rgba(if dark { 0xffffff1e } else { 0xffffffd8 })
                    } else if is_jb_dark && is_doc_pill {
                        rgb(p.surface_subtle)
                    } else if let Some(tab_bg) = self.theme.active_tab_bg() {
                        rgb(tab_bg)
                    } else if is_pill {
                        if dark {
                            rgba(0xffffff18)
                        } else {
                            rgb(p.accent_tint)
                        }
                    } else if is_doc_pill {
                        if dark {
                            rgba(0xffffff16)
                        } else {
                            rgb(p.surface)
                        }
                    } else if dark {
                        rgba(0xffffff0b)
                    } else {
                        rgb(p.surface)
                    })
                    .when(is_liquid && (is_pill || is_doc_pill), |item| {
                        item.border_1()
                            .border_color(rgba(self.theme.glass_line()))
                            .shadow_xs()
                    })
                    .when(is_doc_pill && !is_jb_dark && !is_liquid, |item| {
                        item.border_1()
                            .border_color(if dark {
                                rgba(0xffffff18)
                            } else {
                                rgb(p.border)
                            })
                            .when(!dark, |i| i.shadow_sm())
                    })
                    .when(is_jb_dark && is_doc_pill, |item| {
                        item.child(
                            div()
                                .absolute()
                                .left(px(7.))
                                .right(px(7.))
                                .bottom_0()
                                .h(px(2.))
                                .rounded_full()
                                .bg(rgb(p.accent)),
                        )
                    })
                    .when(is_folder, |item| item.mb(px(-1.)))
                    .font_weight(gpui::FontWeight::MEDIUM)
                })
                .when(dark && is_folder, |item| {
                    item.border_t_2().border_color(if active {
                        rgb(p.accent)
                    } else {
                        rgba(0x00000000)
                    })
                })
                .text_color(rgb(if active || (!dark && !is_doc_pill) {
                    p.text
                } else {
                    p.text_muted
                }))
                .cursor_pointer()
                .when(!active, |item| {
                    item.hover(move |style| {
                        let style = style.bg(if is_pill || is_doc_pill {
                            if dark {
                                rgba(0xffffff0a)
                            } else {
                                rgb(p.surface_subtle)
                            }
                        } else if dark {
                            rgba(0xffffff08)
                        } else {
                            rgb(p.surface)
                        });
                        if is_doc_pill {
                            style.text_color(rgb(p.text))
                        } else {
                            style
                        }
                    })
                })
                .child(label);

            if let Some(handler) = select {
                let id = tab.id;
                item = item.on_click(move |_, window, cx| handler(id, window, cx));
            }

            if let Some(handler) = self.on_context.clone() {
                let id = tab.id;
                item = item.on_mouse_down(
                    MouseButton::Right,
                    move |event: &MouseDownEvent, window, cx| {
                        cx.stop_propagation();
                        handler(id, event.position, window, cx);
                    },
                );
            }

            let id = tab.id;
            item = item.child(
                div()
                    .id(("close-glass-closable-tab", tab.id))
                    .size(px(if is_doc_pill { 18. } else { 20. }))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(5.))
                    .text_color(rgb(p.text_muted))
                    .when(is_doc_pill && !active, |btn| {
                        btn.opacity(0.)
                            .group_hover(group_name, |style| style.opacity(1.))
                    })
                    .hover(move |style| {
                        style.bg(if dark {
                            rgba(0xffffff12)
                        } else {
                            rgb(p.surface_subtle)
                        })
                    })
                    .on_click(move |_, window, cx| {
                        cx.stop_propagation();
                        if let Some(handler) = close.clone() {
                            handler(id, window, cx);
                        }
                    })
                    .child(Icon::Close.render(11.)),
            );
            strip = strip.child(item);
        }

        if let Some(handler) = self.on_add {
            strip = strip.child(
                div()
                    .flex_shrink_0()
                    .px_1()
                    .h(px(if is_pill {
                        26.
                    } else if is_doc_pill {
                        28.
                    } else {
                        37.
                    }))
                    .flex()
                    .items_center()
                    .child(
                        IconButton::new(Icon::Plus, "新建标签页")
                            .plain()
                            .theme(self.theme)
                            .render()
                            .on_click(move |_, window, cx| {
                                cx.stop_propagation();
                                handler(window, cx);
                            }),
                    ),
            );
        }

        let mut card = div()
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .when(self.fill_height, |card| {
                card.h_full().flex_1().min_h_0().overflow_hidden()
            })
            .when(dark && !(self.fill_height && is_islands), |card| {
                card.rounded(px(12.))
                    .border_1()
                    .border_color(rgba(0xffffff14))
            });
        card = if let Some(trailing) = self.trailing {
            card.child(
                div()
                    .debug_selector(|| "closable-tabs-header".into())
                    .h(px(if is_pill { 36. } else { 44. }))
                    .rounded_t(header_radius)
                    .bg(header_bg)
                    .border_b_1()
                    .border_color(rgb(header_border))
                    .w_full()
                    .min_w_0()
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .child(strip.w_0().flex_1().when(has_tabs, |s| s.min_w(px(140.))))
                    .child(
                        div()
                            .id("closable-tabs-trailing")
                            .min_w_0()
                            .flex_shrink_1()
                            .overflow_x_scroll()
                            .whitespace_nowrap()
                            .when(is_folder, |d| d.pt(px(6.)))
                            .px_2()
                            .child(trailing),
                    ),
            )
        } else {
            card.child(strip)
        };
        let mut panel = div()
            .w_full()
            .min_h(px(96.))
            .rounded_b(px(12.))
            .bg(if is_jb_dark {
                rgb(p.workspace)
            } else if solid_ide {
                rgb(p.panel)
            } else if dark {
                rgba(0xffffff0b)
            } else {
                rgb(p.surface)
            })
            .p(px(self.content_padding))
            .when(self.fill_height, |panel| {
                panel
                    .flex_1()
                    .h(px(0.))
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .overflow_hidden()
            })
            .text_size(px(13.))
            .text_color(rgb(p.text));
        if let Some(content) = active_content {
            use gpui::AnimationExt as _;
            let anim_id = ("closable-tabs-content", self.selected.unwrap_or(0));
            panel = panel.child(
                div()
                    .size_full()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .child(content)
                    .with_animation(
                        anim_id,
                        gpui::Animation::new(std::time::Duration::from_millis(110))
                            .with_easing(gpui::ease_out_quint()),
                        |view, t| view.opacity(0.84 + 0.16 * t),
                    ),
            );
        } else if let Some(empty) = self.empty_content {
            panel = panel.child(
                div()
                    .size_full()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .child(empty),
            );
        }
        card.child(panel)
    }
}

impl IntoElement for ClosableTabs {
    type Element = gpui::Div;

    fn into_element(self) -> Self::Element {
        self.render()
    }
}
