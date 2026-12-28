mod model;
mod render;
mod rows_and_scroll;
#[cfg(test)]
mod tests;

pub use model::{TableAction, TableCell, TableColumn, TableRow};
use model::{CellContent, CellTooltip, format_cell_preview};
use rows_and_scroll::table_wheel_guard;

use super::{ContentType, Icon};
use crate::theme::ThemePreset;
use gpui::prelude::FluentBuilder;
use gpui::{
    App, AppContext, Context, EventEmitter, FocusHandle, Focusable, FontWeight, InteractiveElement,
    IntoElement, MouseButton, ParentElement, Render, SharedString, StatefulInteractiveElement,
    Styled, Window, deferred, div, px, rgb, rgba,
};
use std::{
    cmp::Ordering,
    collections::{BTreeSet, HashMap},
    rc::Rc,
};



#[derive(Clone, Debug)]
pub enum TableEvent {
    /// The owner creates and appends an empty row.
    AddRow,
    SelectionChanged(Vec<SharedString>),
    SortChanged {
        column: usize,
        descending: bool,
    },
    PageChanged(usize),
    Action {
        row_id: SharedString,
        action_id: SharedString,
    },
    CellContextMenu {
        row_id: SharedString,
        row_index: usize,
        column_index: usize,
        column_label: SharedString,
        value: SharedString,
        position: gpui::Point<gpui::Pixels>,
    },
}

/// A local-data table with sorting, multi-selection, pagination, and upward action menus.
/// Create as an entity, then subscribe to [`TableEvent`] for application integration.
pub struct DataTable {
    max_height: Option<f32>,
    fill_height: bool,
    embedded: bool,
    row_list: gpui::ListState,
    horizontal_scroll: gpui::ScrollHandle,
    horizontal_scrollbar_drag: super::ScrollbarState,
    list_width: Rc<std::cell::Cell<gpui::Pixels>>,
    list_dirty: bool,
    reset_scroll: bool,
    list_row_ids: Vec<SharedString>,
    row_focus: HashMap<SharedString, FocusHandle>,
    order_cache: Option<Rc<Vec<usize>>>,
    page_cache: Option<Rc<Vec<usize>>>,
    pending_reveal: Option<usize>,
    adding_row: bool,
    pending_focus: Option<SharedString>,
    search_query: SharedString,
    scrollbar_drag: Rc<std::cell::Cell<Option<gpui::Pixels>>>,
    document: bool,
    compact: bool,
    add_row_label: Option<SharedString>,
    empty_row_label: Option<SharedString>,
    columns: Vec<TableColumn>,
    rows: Vec<TableRow>,
    selected: BTreeSet<SharedString>,
    sort: Option<(usize, bool)>,
    page: usize,
    page_size: usize,
    theme: Option<ThemePreset>,
    last_theme: Option<ThemePreset>,
    menu: Option<SharedString>,
    hovered: Option<SharedString>,
    anchor: Option<SharedString>,
    focus: FocusHandle,
}
impl DataTable {
    pub fn new(
        cx: &mut Context<Self>,
        columns: impl IntoIterator<Item = TableColumn>,
        rows: impl IntoIterator<Item = TableRow>,
    ) -> Self {
        Self {
            max_height: None,
            fill_height: false,
            embedded: false,
            row_list: gpui::ListState::new(0, gpui::ListAlignment::Top, px(100.)),
            horizontal_scroll: gpui::ScrollHandle::new(),
            horizontal_scrollbar_drag: super::ScrollbarState::default(),
            list_width: Rc::new(std::cell::Cell::new(px(-1.))),
            list_dirty: true,
            reset_scroll: false,
            list_row_ids: Vec::new(),
            row_focus: HashMap::new(),
            order_cache: None,
            page_cache: None,
            pending_reveal: None,
            adding_row: false,
            pending_focus: None,
            search_query: "".into(),
            scrollbar_drag: Rc::new(std::cell::Cell::new(None)),
            document: false,
            compact: false,
            add_row_label: None,
            empty_row_label: None,
            columns: columns.into_iter().collect(),
            rows: unique_rows(rows),
            selected: BTreeSet::new(),
            sort: None,
            page: 0,
            page_size: 20,
            theme: None,
            last_theme: None,
            menu: None,
            hovered: None,
            anchor: None,
            focus: cx.focus_handle(),
        }
    }
    pub fn theme(mut self, theme: ThemePreset) -> Self {
        self.theme = Some(theme);
        self
    }
    /// Limit the full table height in logical pixels. Rows scroll vertically while
    /// the header and pagination stay visible; shorter tables keep their natural height.
    pub fn max_height(mut self, height: f32) -> Self {
        self.max_height = Some(height.max(0.));
        self
    }
    /// Let the surrounding panel supply the frame and shadow.
    pub fn embedded(mut self) -> Self {
        self.embedded = true;
        self
    }
    pub fn fill_height(mut self) -> Self {
        self.fill_height = true;
        self
    }
    /// Reduce header height and row padding for dense editable tables.
    /// Taller cell contents can still grow rows to avoid clipping.
    pub fn compact(mut self) -> Self {
        self.compact = true;
        self
    }
    /// Show a trailing action row, even when the table is empty.
    /// Activating it emits `TableEvent::AddRow`; it is not counted as data.
    pub fn add_row(mut self, label: impl Into<SharedString>) -> Self {
        self.add_row_label = Some(label.into());
        self
    }
    /// Show a single, left-aligned empty-state row instead of the large placeholder.
    /// The row spans all columns, matches normal row height, and is not selectable data.
    pub fn empty_row(mut self, label: impl Into<SharedString>) -> Self {
        self.empty_row_label = Some(label.into());
        self
    }
    /// Change the empty-state row text; `None` restores the default placeholder.
    pub fn set_empty_row(&mut self, label: Option<SharedString>, cx: &mut Context<Self>) {
        self.empty_row_label = label;
        cx.notify();
    }
    /// Document tables omit selection, row actions and pagination.
    pub fn document(mut self) -> Self {
        self.document = true;
        self.page_size = usize::MAX;
        self
    }
    pub fn page_size(mut self, size: usize) -> Self {
        self.page_size = size.max(1);
        self.page = self.page.min(self.page_count() - 1);
        self
    }
    /// Pages are zero-based.
    pub fn page(mut self, page: usize) -> Self {
        self.page = page.min(self.page_count() - 1);
        self
    }
    pub fn selected(mut self, ids: impl IntoIterator<Item = SharedString>) -> Self {
        self.selected = ids
            .into_iter()
            .filter(|id| self.rows.iter().any(|r| &r.id == id))
            .collect();
        self.anchor = self.selected.iter().next().cloned();
        self
    }
    pub fn set_theme(&mut self, theme: ThemePreset, cx: &mut Context<Self>) {
        self.theme = Some(theme);
        self.last_theme = Some(theme);
        self.row_list.remeasure();
        self.list_width.set(px(-1.));
        cx.notify();
    }
    pub fn clear_theme(&mut self, cx: &mut Context<Self>) {
        if self.theme.take().is_some() {
            let effective = crate::theme::active_theme(cx);
            self.last_theme = Some(effective);
            self.row_list.remeasure();
            self.list_width.set(px(-1.));
            cx.notify();
        }
    }
    pub fn set_rows(&mut self, rows: impl IntoIterator<Item = TableRow>, cx: &mut Context<Self>) {
        let previous_count = self.rows.len();
        self.rows = unique_rows(rows);
        if std::mem::take(&mut self.adding_row) && self.rows.len() > previous_count {
            if let Some(row) = self.rows.last() {
                self.pending_focus = Some(row.id.clone());
                // Keep a newly appended row at the end while it is being edited.
                self.sort = None;
                self.search_query = "".into();
                self.page = (self.rows.len() - 1) / self.page_size;
            }
        }
        self.order_cache = None;
        self.page_cache = None;
        self.list_dirty = true;
        let ids = self
            .rows
            .iter()
            .map(|row| &row.id)
            .collect::<std::collections::HashSet<_>>();
        self.row_focus.retain(|id, _| ids.contains(id));
        let before = self.selected.clone();
        self.selected.retain(|id| ids.contains(id));
        self.menu = None;
        self.hovered = None;
        if self.anchor.as_ref().is_some_and(|id| !ids.contains(id)) {
            self.anchor = self.selected.iter().next().cloned();
        }
        self.order();
        self.page = self.page.min(self.page_count() - 1);
        if before != self.selected {
            cx.emit(TableEvent::SelectionChanged(
                self.selected.iter().cloned().collect(),
            ));
        }
        cx.notify();
    }
    /// Update each column's `(min_width, flex_grow)` layout in place.
    pub fn set_column_layouts(&mut self, layouts: &[(f32, f32)], cx: &mut Context<Self>) {
        if layouts.len() != self.columns.len() {
            return;
        }
        let mut changed = false;
        for (column, &(width, flex_grow)) in self.columns.iter_mut().zip(layouts) {
            let width = width.max(36.);
            let flex_grow = flex_grow.max(0.);
            if (column.width - width).abs() > 0.5 || (column.flex_grow - flex_grow).abs() > 0.01 {
                column.width = width;
                column.flex_grow = flex_grow;
                changed = true;
            }
        }
        if changed {
            self.row_list.remeasure();
            self.list_width.set(px(-1.));
            cx.notify();
        }
    }
    pub fn selected_ids(&self) -> impl Iterator<Item = &SharedString> {
        self.selected.iter()
    }
    /// Case-insensitive substring matching across all searchable cells, before sorting/paging.
    pub fn set_search_query(&mut self, query: impl Into<SharedString>, cx: &mut Context<Self>) {
        let query = query.into();
        let query: SharedString = query.trim().to_owned().into();
        if self.search_query == query {
            return;
        }
        self.search_query = query;
        self.order_cache = None;
        self.page_cache = None;
        self.list_dirty = true;
        self.reset_scroll = true;
        self.page = 0;
        self.order();
        cx.notify();
    }
    pub fn matching_row_count(&self) -> usize {
        self.order_cache
            .as_ref()
            .map_or(self.rows.len(), |order| order.len())
    }
    fn page_count(&self) -> usize {
        self.matching_row_count().div_ceil(self.page_size).max(1)
    }
    fn order(&mut self) -> Rc<Vec<usize>> {
        if let Some(order) = &self.order_cache {
            return order.clone();
        }
        let query = self.search_query.to_lowercase();
        let mut indices: Vec<_> = (0..self.rows.len())
            .filter(|&index| {
                query.is_empty()
                    || self.rows[index]
                        .cells
                        .iter()
                        .any(|cell| cell.text.to_lowercase().contains(&query))
            })
            .collect();
        if let Some((column, descending)) = self.sort {
            indices.sort_by(|&a, &b| {
                let comparison = match (
                    self.rows[a].cells.get(column),
                    self.rows[b].cells.get(column),
                ) {
                    (Some(a), Some(b)) => a.compare(b),
                    _ => Ordering::Equal,
                };
                if descending {
                    comparison.reverse()
                } else {
                    comparison
                }
            });
        }
        let indices = Rc::new(indices);
        self.order_cache = Some(indices.clone());
        indices
    }
    fn select(&mut self, id: SharedString, toggle: bool, range: bool, cx: &mut Context<Self>) {
        self.menu = None;
        if range && let Some(anchor) = self.anchor.clone() {
            let order = self.order();
            let a = order.iter().position(|&i| self.rows[i].id == anchor);
            let b = order.iter().position(|&i| self.rows[i].id == id);
            if let (Some(a), Some(b)) = (a, b) {
                if !toggle {
                    self.selected.clear();
                }
                for &i in &order[a.min(b)..=a.max(b)] {
                    self.selected.insert(self.rows[i].id.clone());
                }
            }
        } else {
            if !toggle {
                self.selected.clear();
            }
            if !self.selected.remove(&id) {
                self.selected.insert(id.clone());
            }
            self.anchor = Some(id);
        }
        cx.emit(TableEvent::SelectionChanged(
            self.selected.iter().cloned().collect(),
        ));
        cx.notify();
    }
    fn change_page(&mut self, page: usize, cx: &mut Context<Self>) {
        let page = page.min(self.page_count() - 1);
        if self.page == page {
            return;
        }
        self.page = page;
        self.page_cache = None;
        self.list_dirty = true;
        self.reset_scroll = true;
        self.menu = None;
        self.hovered = None;
        cx.emit(TableEvent::PageChanged(page));
        cx.notify();
    }
    fn sort_column(&mut self, column: usize, cx: &mut Context<Self>) {
        let descending = self.sort == Some((column, false));
        self.sort = Some((column, descending));
        self.page = 0;
        self.order_cache = None;
        self.page_cache = None;
        self.list_dirty = true;
        self.reset_scroll = true;
        self.menu = None;
        self.order();
        cx.emit(TableEvent::SortChanged { column, descending });
        cx.notify();
    }

    fn keyboard(&mut self, key: &str, cx: &mut Context<Self>) {
        match key {
            "escape" => {
                self.menu = None;
                cx.notify();
            }
            "left" => self.change_page(self.page.saturating_sub(1), cx),
            "right" => self.change_page(self.page + 1, cx),
            "up" | "down" => {
                let order = self.order();
                if order.is_empty() {
                    return;
                }
                let current = self
                    .anchor
                    .as_ref()
                    .and_then(|id| order.iter().position(|&i| &self.rows[i].id == id));
                let next = match (key, current) {
                    ("up", Some(index)) => index.saturating_sub(1),
                    (_, Some(index)) => (index + 1).min(order.len() - 1),
                    _ => self.page * self.page_size,
                };
                let id = self.rows[order[next]].id.clone();
                self.change_page(next / self.page_size, cx);
                self.select(id, false, false, cx);
                if self.max_height.is_some() {
                    self.pending_reveal = Some(next % self.page_size);
                }
            }
            "enter" => {
                if let Some(id) = &self.anchor
                    && let Some(action) = self
                        .rows
                        .iter()
                        .find(|row| &row.id == id)
                        .and_then(|row| row.primary.as_ref())
                {
                    self.action(id.clone(), action.id.clone(), cx);
                }
            }
            _ => {}
        }
    }

    fn action(&mut self, row_id: SharedString, action_id: SharedString, cx: &mut Context<Self>) {
        self.menu = None;
        cx.emit(TableEvent::Action { row_id, action_id });
        cx.notify();
    }
}

impl EventEmitter<TableEvent> for DataTable {}
impl Focusable for DataTable {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

fn unique_rows(rows: impl IntoIterator<Item = TableRow>) -> Vec<TableRow> {
    let mut ids = BTreeSet::new();
    rows.into_iter()
        .filter(|row| ids.insert(row.id.clone()))
        .collect()
}

/// Condensed page links with gaps; the current page and both endpoints stay reachable.
fn page_links(current: usize, count: usize) -> Vec<Option<usize>> {
    let mut links = Vec::new();
    let mut previous = None;
    for page in 0..count {
        if count <= 5 || page == 0 || page + 1 == count || page.abs_diff(current) <= 1 {
            if previous.is_some_and(|last| page > last + 1) {
                links.push(None);
            }
            links.push(Some(page));
            previous = Some(page);
        }
    }
    links
}
