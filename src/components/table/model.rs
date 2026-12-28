use super::*;

/// A fixed-width column, or a flexible column that shares remaining width.
#[derive(Clone)]
pub struct TableColumn {
    pub label: SharedString,
    pub(super) width: f32,
    pub(super) flex_grow: f32,
    pub(super) right: bool,
    pub(super) sortable: bool,
    pub(super) control: Option<gpui::Entity<crate::components::CodeCard>>,
}
impl TableColumn {
    pub fn new(label: impl Into<SharedString>, width: f32) -> Self {
        Self {
            label: label.into(),
            width: width.max(36.),
            flex_grow: 0.,
            right: false,
            sortable: false,
            control: None,
        }
    }
    pub fn control(mut self, editor: gpui::Entity<crate::components::CodeCard>) -> Self {
        self.control = Some(editor);
        self
    }
    pub fn flexible(mut self) -> Self {
        self.flex_grow = 1.;
        self
    }
    pub fn flex_weight(mut self, weight: f32) -> Self {
        self.flex_grow = weight.max(0.);
        self
    }
    pub fn right(mut self) -> Self {
        self.right = true;
        self
    }
    pub fn sortable(mut self) -> Self {
        self.sortable = true;
        self
    }
    pub(super) fn container(&self, compact: bool) -> gpui::Div {
        let mut cell = div()
            .min_w_0()
            .px(px(if compact { 8. } else { 12. }))
            .flex()
            .items_center();
        if self.flex_grow > 0. {
            cell = cell
                .flex_grow(self.flex_grow)
                .flex_shrink_1()
                .flex_basis(gpui::relative(0.))
                .min_w(px(self.width));
        } else {
            cell = cell.w(px(self.width)).flex_shrink_0();
        }
        if self.right {
            cell = cell.justify_end();
        }
        cell
    }
}

#[derive(Clone)]
pub(super) enum CellContent {
    Text { mono: bool, muted_badge: bool },
    Resource { color: u32, icon: Option<Icon> },
    Type(ContentType),
    Status(u32),
    Editor(gpui::Entity<crate::components::CodeCard>),
    Custom(Rc<dyn Fn() -> gpui::AnyElement>),
}

/// Display content and an optional numeric sort value (seconds, bytes, etc.).
#[derive(Clone)]
pub struct TableCell {
    pub(super) text: SharedString,
    pub(super) content: CellContent,
    pub(super) number: Option<f64>,
    pub(super) search_input: Option<gpui::Entity<crate::components::TextEntry>>,
}
impl TableCell {
    pub fn text(text: impl Into<SharedString>) -> Self {
        Self {
            text: text.into(),
            content: CellContent::Text {
                mono: false,
                muted_badge: false,
            },
            number: None,
            search_input: None,
        }
    }
    pub fn mono(text: impl Into<SharedString>) -> Self {
        Self {
            content: CellContent::Text {
                mono: true,
                muted_badge: false,
            },
            ..Self::text(text)
        }
    }
    pub fn null_badge(text: impl Into<SharedString>) -> Self {
        Self {
            content: CellContent::Text {
                mono: true,
                muted_badge: true,
            },
            ..Self::text(text)
        }
    }
    pub fn resource(title: impl Into<SharedString>, thumbnail_color: u32) -> Self {
        Self {
            content: CellContent::Resource {
                color: thumbnail_color,
                icon: None,
            },
            ..Self::text(title)
        }
    }
    pub fn thumbnail_icon(mut self, icon: Icon) -> Self {
        if let CellContent::Resource { icon: current, .. } = &mut self.content {
            *current = Some(icon);
        }
        self
    }
    pub fn content_type(content_type: ContentType) -> Self {
        Self {
            content: CellContent::Type(content_type),
            ..Self::text(content_type.label())
        }
    }
    pub fn status(label: impl Into<SharedString>, color: u32) -> Self {
        Self {
            content: CellContent::Status(color),
            ..Self::text(label)
        }
    }
    pub fn editor(editor: gpui::Entity<crate::components::CodeCard>) -> Self {
        Self {
            content: CellContent::Editor(editor),
            ..Self::text("")
        }
    }
    /// Rebuild an interactive cell while preserving state in its captured entities.
    /// The factory must return a fresh element on every render.
    pub fn custom<E: IntoElement>(render: impl Fn() -> E + 'static) -> Self {
        Self {
            content: CellContent::Custom(Rc::new(move || render().into_any_element())),
            ..Self::text("")
        }
    }
    pub fn sort_number(mut self, value: f64) -> Self {
        self.number = Some(value);
        self
    }
    /// Searchable text for a custom cell whose contents are otherwise opaque to the table.
    pub fn search_text(mut self, text: impl Into<SharedString>) -> Self {
        self.text = text.into();
        self
    }
    /// Include an editable cell in filtering and highlight its matches without replacing the input.
    /// Rebuild the row when its value changes to refresh the searchable text.
    pub fn search_input(mut self, input: gpui::Entity<crate::components::TextEntry>, cx: &App) -> Self {
        self.text = input.read(cx).value().to_owned().into();
        self.search_input = Some(input);
        self
    }
    pub(super) fn compare(&self, other: &Self) -> Ordering {
        match (self.number, other.number) {
            (Some(a), Some(b)) => a.total_cmp(&b),
            (Some(_), None) => Ordering::Less,
            (None, Some(_)) => Ordering::Greater,
            _ => self.text.cmp(&other.text),
        }
    }
    pub(super) fn render(&self, theme: ThemePreset, query: &SharedString, cx: &mut App) -> gpui::Div {
        if let Some(input) = &self.search_input {
            input.update(cx, |input, cx| input.set_search_query(query.clone(), cx));
        }
        let highlighted = || {
            gpui::StyledText::new(self.text.clone()).with_highlights(
                crate::components::search_highlight::match_ranges(&self.text, query)
                    .into_iter()
                    .map(|range| {
                        (
                            range,
                            gpui::HighlightStyle {
                                background_color: Some(crate::components::search_highlight::color(
                                    theme.is_dark(),
                                )),
                                ..Default::default()
                            },
                        )
                    }),
            )
        };
        let palette = theme.palette();
        let base = div()
            .min_w_0()
            .text_size(px(13.))
            .text_color(rgb(palette.text));
        match &self.content {
            CellContent::Custom(render) => base.w_full().child(render()),
            CellContent::Editor(editor) => base.w_full().child(editor.clone()),
            CellContent::Text { mono, muted_badge } => {
                if *muted_badge {
                    base.child(
                        div()
                            .px(px(5.))
                            .py(px(1.))
                            .rounded(px(4.))
                            .bg(rgb(palette.surface_subtle))
                            .text_color(rgb(palette.text_muted))
                            .font_family("Menlo")
                            .text_size(px(10.5))
                            .child(highlighted()),
                    )
                } else {
                    let base = if *mono {
                        base.font_family("Menlo").text_size(px(12.))
                    } else {
                        base
                    };
                    base.child(div().truncate().child(highlighted()))
                }
            }
            CellContent::Resource { color, icon } => {
                let mut thumbnail = div()
                    .size(px(34.))
                    .flex_shrink_0()
                    .rounded(px(5.))
                    .bg(rgb(*color))
                    .flex()
                    .items_center()
                    .justify_center();
                if let Some(icon) = icon {
                    thumbnail = thumbnail.child(icon.render(15.).text_color(rgba(0xffffff55)));
                }
                base.flex()
                    .items_center()
                    .gap(px(10.))
                    .child(thumbnail)
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .font_weight(FontWeight::MEDIUM)
                            .child(highlighted()),
                    )
            }
            CellContent::Type(kind) => base
                .flex()
                .items_center()
                .gap(px(5.))
                .px(px(10.))
                .py(px(3.))
                .rounded(px(999.))
                .bg(if theme.is_dark() {
                    rgb(theme.palette().surface_subtle)
                } else {
                    rgba(0xffffffaa)
                })
                .text_color(rgb(theme.tokens().text_secondary))
                .child(
                    kind.icon()
                        .render(12.)
                        .text_color(rgb(theme.tokens().text_muted)),
                )
                .child(highlighted()),
            CellContent::Status(color) => base
                .flex()
                .items_center()
                .gap(px(6.))
                .text_color(rgb(*color))
                .child(div().size(px(8.)).rounded_full().bg(rgb(*color)))
                .child(highlighted()),
        }
    }
}

/// Menu actions are identifiers, not built-in mutations. The owner handles emitted events.
#[derive(Clone)]
pub struct TableAction {
    pub id: SharedString,
    pub label: SharedString,
    pub(super) icon: Icon,
    pub(super) color: Option<u32>,
    pub(super) danger: bool,
}
impl TableAction {
    pub fn new(id: impl Into<SharedString>, label: impl Into<SharedString>, icon: Icon) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            icon,
            color: None,
            danger: false,
        }
    }
    pub fn color(mut self, color: u32) -> Self {
        self.color = Some(color);
        self
    }
    pub fn danger(mut self) -> Self {
        self.danger = true;
        self
    }
}

/// Stable IDs preserve selection across paging, sorting, and row updates.
#[derive(Clone)]
pub struct TableRow {
    pub id: SharedString,
    pub cells: Vec<TableCell>,
    pub(super) focus: Option<FocusHandle>,
    pub(super) primary: Option<TableAction>,
    pub(super) actions: Vec<TableAction>,
}
impl TableRow {
    pub fn new(id: impl Into<SharedString>, cells: impl IntoIterator<Item = TableCell>) -> Self {
        Self {
            id: id.into(),
            cells: cells.into_iter().collect(),
            focus: None,
            primary: None,
            actions: Vec::new(),
        }
    }
    /// Control to focus when this row is appended through the add-row action.
    pub fn focus_handle(mut self, focus: FocusHandle) -> Self {
        self.focus = Some(focus);
        self
    }
    pub fn primary_action(mut self, action: TableAction) -> Self {
        self.primary = Some(action);
        self
    }
    pub fn action(mut self, action: TableAction) -> Self {
        self.actions.push(action);
        self
    }
}

pub(super) fn format_cell_preview(raw: &str) -> SharedString {
    let trimmed = raw.trim();
    let formatted = if (trimmed.starts_with('{') && trimmed.ends_with('}'))
        || (trimmed.starts_with('[') && trimmed.ends_with(']'))
    {
        serde_json::from_str::<serde_json::Value>(trimmed)
            .ok()
            .and_then(|v| serde_json::to_string_pretty(&v).ok())
            .unwrap_or_else(|| raw.to_owned())
    } else {
        raw.to_owned()
    };
    const MAX_PREVIEW_CHARS: usize = 2000;
    if formatted.chars().count() > MAX_PREVIEW_CHARS {
        let mut out: String = formatted.chars().take(MAX_PREVIEW_CHARS).collect();
        out.push_str("\n…（内容过长，右键点击“查看完整内容”可查看全部）");
        out.into()
    } else {
        formatted.into()
    }
}

pub(super) struct CellTooltip(pub(super) SharedString, pub(super) ThemePreset);

impl Render for CellTooltip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let p = self.1.palette();
        div()
            .max_w(px(520.))
            .max_h(px(360.))
            .overflow_hidden()
            .px_3()
            .py_2()
            .rounded(px(8.))
            .border_1()
            .border_color(rgb(p.border))
            .bg(rgb(p.surface))
            .shadow_md()
            .font_family("Menlo")
            .text_size(px(11.5))
            .line_height(px(16.))
            .text_color(rgb(p.text))
            .child(self.0.clone())
    }
}
