//! Standalone L2 document symbol outline panel (`SymbolOutlineView`).
//!
//! Displays live local or LSP-upgraded symbols with depth indentation, filtering,
//! source-order vs alphabetical sorting, active cursor tracking, and click-to-jump.

use crate::lsp::{DocumentSymbolItem, active_symbol_for_line};
use gpui::{
    App, AppContext as _, Context, Entity, EventEmitter, Focusable, FontWeight,
    InteractiveElement, IntoElement, ParentElement, Render, ScrollHandle,
    StatefulInteractiveElement, Styled, Window, div, prelude::*, px, rgb,
};
use gpui_glint::components::{Icon, IconButton, TextEntry, Tooltip};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OutlineSortMode {
    Position,
    Name,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SymbolOutlineEvent {
    JumpToLine(usize),
    Close,
}

pub struct SymbolOutlineView {
    path: Option<String>,
    symbols: Vec<DocumentSymbolItem>,
    from_lsp: bool,
    cursor_line: usize,
    sort_mode: OutlineSortMode,
    filter: Entity<TextEntry>,
    scroll: ScrollHandle,
    _filter_subscription: gpui::Subscription,
}

impl EventEmitter<SymbolOutlineEvent> for SymbolOutlineView {}

impl SymbolOutlineView {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let filter = cx.new(|cx| TextEntry::new(cx, "筛选符号…", "").font_size(12.));
        let sub = cx.observe(&filter, |_, _, cx| cx.notify());
        Self {
            path: None,
            symbols: Vec::new(),
            from_lsp: false,
            cursor_line: 1,
            sort_mode: OutlineSortMode::Position,
            filter,
            scroll: ScrollHandle::new(),
            _filter_subscription: sub,
        }
    }

    pub fn set_symbols(
        &mut self,
        path: Option<String>,
        symbols: Vec<DocumentSymbolItem>,
        from_lsp: bool,
        cx: &mut Context<Self>,
    ) {
        let path_changed = self.path != path;
        if !path_changed && self.symbols == symbols && self.from_lsp == from_lsp {
            return;
        }
        self.path = path;
        self.symbols = symbols;
        self.from_lsp = from_lsp;
        if path_changed {
            self.scroll.set_offset(gpui::point(px(0.), px(0.)));
        }
        cx.notify();
    }

    pub fn set_cursor_line(&mut self, line: usize, cx: &mut Context<Self>) {
        if self.cursor_line != line {
            self.cursor_line = line;
            cx.notify();
        }
    }

    pub fn current_symbol(&self) -> Option<&DocumentSymbolItem> {
        let idx = active_symbol_for_line(&self.symbols, self.cursor_line)?;
        self.symbols.get(idx)
    }

    pub fn symbol_count(&self) -> usize {
        self.symbols.len()
    }

    pub fn focus_filter(&self, window: &mut Window, cx: &mut App) {
        window.focus(&self.filter.focus_handle(cx), cx);
    }

    pub fn clear(&mut self, cx: &mut Context<Self>) {
        if self.path.is_none() && self.symbols.is_empty() && !self.from_lsp {
            return;
        }
        self.path = None;
        self.symbols.clear();
        self.from_lsp = false;
        self.scroll.set_offset(gpui::point(px(0.), px(0.)));
        cx.notify();
    }

    fn toggle_sort(&mut self, cx: &mut Context<Self>) {
        self.sort_mode = match self.sort_mode {
            OutlineSortMode::Position => OutlineSortMode::Name,
            OutlineSortMode::Name => OutlineSortMode::Position,
        };
        cx.notify();
    }

    fn visible_indices(&self, cx: &App) -> Vec<usize> {
        let query = self.filter.read(cx).value().trim().to_ascii_lowercase();
        let mut indices: Vec<usize> = self
            .symbols
            .iter()
            .enumerate()
            .filter(|(_, sym)| {
                query.is_empty()
                    || sym.name.to_ascii_lowercase().contains(&query)
                    || sym
                        .detail
                        .as_deref()
                        .is_some_and(|d| d.to_ascii_lowercase().contains(&query))
            })
            .map(|(idx, _)| idx)
            .collect();
        if self.sort_mode == OutlineSortMode::Name {
            indices.sort_by(|&a, &b| {
                self.symbols[a]
                    .name
                    .to_ascii_lowercase()
                    .cmp(&self.symbols[b].name.to_ascii_lowercase())
                    .then_with(|| self.symbols[a].line.cmp(&self.symbols[b].line))
            });
        }
        indices
    }

    fn kind_color(kind: &str, theme: gpui_glint::theme::ThemePreset) -> u32 {
        let p = theme.palette();
        let t = theme.tokens();
        match kind {
            "fn" | "method" | "ctor" => p.accent,
            "struct" | "enum" | "class" => t.warning,
            "interface" => t.success,
            _ => p.text_muted,
        }
    }
}

impl Render for SymbolOutlineView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = gpui_glint::theme::active_theme(cx);
        let p = theme.palette();
        let t = theme.tokens();
        let active_idx = active_symbol_for_line(&self.symbols, self.cursor_line);
        let visible = self.visible_indices(cx);
        let total = self.symbols.len();
        let sort_tooltip = match self.sort_mode {
            OutlineSortMode::Position => "当前：源码顺序（点击按名称排序）",
            OutlineSortMode::Name => "当前：名称顺序（点击按源码排序）",
        };
        let sort_active = self.sort_mode == OutlineSortMode::Name;

        let header = div()
            .h(px(36.))
            .flex_shrink_0()
            .px(px(10.))
            .border_b_1()
            .border_color(rgb(t.border_subtle))
            .flex()
            .items_center()
            .justify_between()
            .gap(px(6.))
            .child(
                div()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap(px(5.))
                    .child(
                        div()
                            .text_size(px(12.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(p.text))
                            .child("符号大纲"),
                    )
                    .when(total > 0, |row| {
                        row.child(
                            div()
                                .px(px(5.))
                                .py(px(1.))
                                .rounded(px(4.))
                                .bg(rgb(p.surface_subtle))
                                .text_size(px(10.))
                                .text_color(rgb(p.text_muted))
                                .child(total.to_string()),
                        )
                    })
                    .when(self.from_lsp, |row| {
                        row.child(
                            div()
                                .px(px(4.))
                                .py(px(1.))
                                .rounded(px(4.))
                                .bg(rgb(p.accent_tint))
                                .text_size(px(9.5))
                                .text_color(rgb(p.accent))
                                .child("LSP"),
                        )
                    }),
            )
            .child(
                div()
                    .flex()
                    .flex_shrink_0()
                    .items_center()
                    .gap(px(2.))
                    .child(
                        Tooltip::new(
                            div()
                                .id("symbol-outline-sort")
                                .debug_selector(|| "symbol-outline-sort".into())
                                .size(px(22.))
                                .rounded(px(5.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor_pointer()
                                .text_color(rgb(if sort_active { p.accent } else { p.text_muted }))
                                .when(sort_active, |el| el.bg(rgb(p.accent_tint)))
                                .hover(|s| s.bg(rgb(p.surface_subtle)).text_color(rgb(p.text)))
                                .on_click(cx.listener(|this, _, _, cx| this.toggle_sort(cx)))
                                .child(Icon::Sort.render(13.)),
                            sort_tooltip,
                        )
                        .theme(theme)
                        .render(cx),
                    )
                    .child(
                        IconButton::new(Icon::Close, "关闭符号大纲")
                            .plain()
                            .theme(theme)
                            .render()
                            .id("symbol-outline-close")
                            .debug_selector(|| "symbol-outline-close".into())
                            .w(px(22.))
                            .h(px(22.))
                            .on_click(cx.listener(|_, _, _, cx| {
                                cx.emit(SymbolOutlineEvent::Close);
                            })),
                    ),
            );

        let filter_row = div()
            .flex_shrink_0()
            .px(px(8.))
            .py(px(6.))
            .border_b_1()
            .border_color(rgb(t.border_subtle))
            .child(div().h(px(26.)).child(self.filter.clone()));

        let list_body = if total == 0 {
            div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .px_3()
                .text_size(px(12.))
                .text_color(rgb(p.text_muted))
                .child("当前文件未解析到符号")
                .into_any_element()
        } else if visible.is_empty() {
            div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .px_3()
                .text_size(px(12.))
                .text_color(rgb(p.text_muted))
                .child("无匹配符号")
                .into_any_element()
        } else {
            let rows = visible.into_iter().map(|orig_idx| {
                let sym = &self.symbols[orig_idx];
                let is_active = active_idx == Some(orig_idx);
                let indent = if self.sort_mode == OutlineSortMode::Position {
                    (sym.depth.min(4) as f32) * 12.
                } else {
                    0.
                };
                let kind_color = Self::kind_color(sym.kind, theme);
                let target_line = sym.line;
                let line_label = format!("L{target_line}");
                let name = sym.name.clone();
                let kind = sym.kind;
                div()
                    .id(("symbol-outline-row", orig_idx))
                    .debug_selector(move || format!("symbol-outline-row-{orig_idx}"))
                    .relative()
                    .w_full()
                    .min_h(px(26.))
                    .pl(px(8. + indent))
                    .pr(px(8.))
                    .py(px(3.))
                    .rounded(px(6.))
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .cursor_pointer()
                    .when(is_active, |row| {
                        row.bg(rgb(p.accent_tint)).child(
                            div()
                                .absolute()
                                .left_0()
                                .top(px(5.))
                                .bottom(px(5.))
                                .w(px(2.))
                                .rounded(px(1.))
                                .bg(rgb(p.accent)),
                        )
                    })
                    .when(!is_active, |row| row.hover(|s| s.bg(rgb(p.surface_subtle))))
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_size(px(9.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(kind_color))
                            .child(kind),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(12.))
                            .font_weight(if is_active {
                                FontWeight::MEDIUM
                            } else {
                                FontWeight::NORMAL
                            })
                            .text_color(rgb(if is_active { p.accent } else { p.text }))
                            .child(name),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_size(px(10.))
                            .text_color(rgb(p.text_muted))
                            .child(line_label),
                    )
                    .on_click(cx.listener(move |_, _, _, cx| {
                        cx.emit(SymbolOutlineEvent::JumpToLine(target_line));
                    }))
            });
            div()
                .id("symbol-outline-list")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .track_scroll(&self.scroll)
                .p(px(5.))
                .flex()
                .flex_col()
                .gap(px(1.))
                .children(rows)
                .into_any_element()
        };

        div()
            .debug_selector(|| "symbol-outline-panel".into())
            .size_full()
            .min_w_0()
            .min_h_0()
            .flex()
            .flex_col()
            .child(header)
            .child(filter_row)
            .child(list_body)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::rc::Rc;

    #[gpui::test]
    fn symbol_outline_tracks_cursor_filters_sorts_and_emits_events(cx: &mut gpui::TestAppContext) {
        let symbols = vec![
            DocumentSymbolItem {
                name: "zeta".into(),
                kind: "fn",
                line: 1,
                detail: None,
                depth: 0,
            },
            DocumentSymbolItem {
                name: "Alpha".into(),
                kind: "struct",
                line: 10,
                detail: None,
                depth: 0,
            },
            DocumentSymbolItem {
                name: "beta".into(),
                kind: "method",
                line: 15,
                detail: Some("Alpha".into()),
                depth: 1,
            },
        ];

        let (view, window) = cx.add_window_view(|_, cx| SymbolOutlineView::new(cx));
        let jumped = Rc::new(Cell::new(None));
        let closed = Rc::new(Cell::new(0usize));
        let j = jumped.clone();
        let c = closed.clone();
        let _sub = window.update(|_, cx| {
            cx.subscribe(&view, move |_, event: &SymbolOutlineEvent, _| match event {
                SymbolOutlineEvent::JumpToLine(line) => j.set(Some(*line)),
                SymbolOutlineEvent::Close => c.set(c.get() + 1),
            })
        });

        view.update(window, |v, cx| {
            v.set_symbols(Some("/repo/a.rs".into()), symbols, true, cx);
            v.set_cursor_line(16, cx);
            assert_eq!(v.current_symbol().map(|s| s.name.as_str()), Some("beta"));
            assert_eq!(v.symbol_count(), 3);
        });
        window.run_until_parked();

        // Click row 1 ("Alpha") emits JumpToLine(10).
        let row = window.debug_bounds("symbol-outline-row-1").unwrap();
        window.simulate_click(row.center(), gpui::Modifiers::default());
        window.run_until_parked();
        assert_eq!(jumped.get(), Some(10));

        // Sort toggle switches to alphabetical order ("Alpha" before "zeta").
        let sort_btn = window.debug_bounds("symbol-outline-sort").unwrap();
        window.simulate_click(sort_btn.center(), gpui::Modifiers::default());
        window.run_until_parked();
        let alpha_y = window.debug_bounds("symbol-outline-row-1").unwrap().top();
        let zeta_y = window.debug_bounds("symbol-outline-row-0").unwrap().top();
        assert!(alpha_y < zeta_y);

        // Filter narrows visible rows.
        view.update(window, |v, cx| {
            v.filter.update(cx, |f, cx| f.set_value("zet", cx));
        });
        window.run_until_parked();
        assert!(window.debug_bounds("symbol-outline-row-0").is_some());
        assert!(window.debug_bounds("symbol-outline-row-1").is_none());

        // Close button emits Close.
        let close_btn = window.debug_bounds("symbol-outline-close").unwrap();
        window.simulate_click(close_btn.center(), gpui::Modifiers::default());
        window.run_until_parked();
        assert_eq!(closed.get(), 1);
    }
}
