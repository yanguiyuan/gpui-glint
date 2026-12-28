use crate::theme::ThemePreset;
use std::ops::Range;
use std::path::Path;
use std::sync::Arc;

use gpui::{
    App, Bounds, ClipboardEntry, ClipboardItem, Context, Element, ElementId, ElementInputHandler,
    Entity, EntityInputHandler, EventEmitter, FocusHandle, Focusable, GlobalElementId, ImageFormat,
    ImageSource, InspectorElementId, InteractiveElement, IntoElement, KeyBinding, LayoutId,
    LineLayout, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement, Pixels,
    Render, SharedString, StatefulInteractiveElement, Style, Styled, TextAlign, TextRun,
    UTF16Selection, UnderlineStyle, Window, WrappedLine, actions, div, fill, point, px, relative,
    rgb, size,
};

mod clipboard_image;
mod editing;
mod element;
#[cfg(target_os = "macos")]
mod macos_pasteboard;
#[cfg(test)]
mod tests;

pub use clipboard_image::PastedImage;
use clipboard_image::clipboard_images;
#[cfg(target_os = "macos")]
use clipboard_image::MAX_PASTE_IMAGE_BYTES;
#[cfg(test)]
use clipboard_image::{AttachmentThumbnail, image_format_for};

actions!(
    glass_prompt_editor,
    [
        Backspace,
        Delete,
        Left,
        Right,
        Up,
        Down,
        SelectLeft,
        SelectRight,
        SelectUp,
        SelectDown,
        SelectAll,
        Home,
        End,
        Paste,
        Cut,
        Copy,
        Newline
    ]
);


/// Events emitted by [`PromptEditor`] for paste content it does not edit as text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PromptEditorEvent {
    TextAttached(super::ComposerReference),
    /// One or more images were pasted; the editor text is left untouched.
    ImagePasted(Vec<PastedImage>),
    PasteFailed(SharedString),
    ReferenceHovered(SharedString),
}

impl EventEmitter<PromptEditorEvent> for PromptEditor {}


/// Registers the editing shortcuts used by [`PromptEditor`]. Scoped to the
/// `GlassPromptEditor` key context so other inputs stay unaffected.
pub fn bind_prompt_editor_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("backspace", Backspace, Some("GlassPromptEditor")),
        KeyBinding::new("delete", Delete, Some("GlassPromptEditor")),
        KeyBinding::new("left", Left, Some("GlassPromptEditor")),
        KeyBinding::new("right", Right, Some("GlassPromptEditor")),
        KeyBinding::new("up", Up, Some("GlassPromptEditor")),
        KeyBinding::new("down", Down, Some("GlassPromptEditor")),
        KeyBinding::new("shift-left", SelectLeft, Some("GlassPromptEditor")),
        KeyBinding::new("shift-right", SelectRight, Some("GlassPromptEditor")),
        KeyBinding::new("shift-up", SelectUp, Some("GlassPromptEditor")),
        KeyBinding::new("shift-down", SelectDown, Some("GlassPromptEditor")),
        KeyBinding::new("cmd-a", SelectAll, Some("GlassPromptEditor")),
        KeyBinding::new("home", Home, Some("GlassPromptEditor")),
        KeyBinding::new("end", End, Some("GlassPromptEditor")),
        KeyBinding::new("cmd-v", Paste, Some("GlassPromptEditor")),
        KeyBinding::new("cmd-x", Cut, Some("GlassPromptEditor")),
        KeyBinding::new("cmd-c", Copy, Some("GlassPromptEditor")),
        KeyBinding::new("ctrl-a", SelectAll, Some("GlassPromptEditor")),
        KeyBinding::new("ctrl-v", Paste, Some("GlassPromptEditor")),
        KeyBinding::new("ctrl-x", Cut, Some("GlassPromptEditor")),
        KeyBinding::new("ctrl-c", Copy, Some("GlassPromptEditor")),
    ]);
}

/// A multi-line, auto-wrapping native text editor with IME composition,
/// selection, clipboard, and caret support. Used by [`super::Composer`].
pub struct PromptEditor {
    theme: Option<ThemePreset>,
    font_size: f32,
    min_rows: usize,
    placeholder: SharedString,
    content: SharedString,
    selected_range: Range<usize>,
    marked_range: Option<Range<usize>>,
    selection_reversed: bool,
    is_selecting: bool,
    focus_handle: FocusHandle,
    last_bounds: Option<Bounds<Pixels>>,
    lines: Vec<EditorLine>,
    /// Text tokens painted in a custom color (e.g. `@mentions`), matched
    /// against whole @mentions and registered $skill tokens in the content.
    highlights: Vec<(SharedString, u32)>,
    reference_styles: Vec<(SharedString, super::Icon, u32)>,
    reference_previews: Vec<super::ComposerReference>,
    reference_hitboxes: Vec<(Bounds<Pixels>, SharedString)>,
    hovered_reference: Option<(SharedString, Bounds<Pixels>)>,
    reference_popover_open: bool,
    reference_popover_hovered: bool,
    reference_hover_task: Option<gpui::Task<()>>,
    reference_close_task: Option<gpui::Task<()>>,
    paste_task: Option<gpui::Task<()>>,
    attach_long_pastes: bool,
    context_menu: Option<(gpui::WindowId, gpui::Point<Pixels>)>,
}

pub(crate) struct EditorLine {
    /// Byte offset of this line's first character inside the full content.
    pub start: usize,
    pub wrapped: WrappedLine,
}

impl PromptEditor {
    /// Only task composers opt into turning large clipboard text into references.
    pub fn attach_long_pastes(mut self, enabled: bool) -> Self {
        self.attach_long_pastes = enabled;
        self
    }
    pub fn theme(mut self, theme: ThemePreset) -> Self {
        self.theme = Some(theme);
        self
    }

    pub fn set_theme(&mut self, theme: ThemePreset, cx: &mut Context<Self>) {
        if self.theme != Some(theme) {
            self.theme = Some(theme);
            cx.notify();
        }
    }

    pub fn clear_theme(&mut self, cx: &mut Context<Self>) {
        if self.theme.take().is_some() {
            cx.notify();
        }
    }

    pub fn font_size(mut self, size: f32) -> Self {
        self.font_size = size.max(1.);
        self
    }

    pub fn set_font_size(&mut self, size: f32, cx: &mut Context<Self>) {
        let size = size.max(1.);
        if self.font_size != size {
            self.font_size = size;
            cx.notify();
        }
    }

    /// Paints occurrences of the given tokens (e.g. `"@Workflow"`) in the
    /// given color. Registered `$skill` tokens also use these colors; unlisted
    /// `@word` tokens fall back to the accent color. Unknown `$variables` do not.
    pub fn set_highlights(&mut self, highlights: Vec<(SharedString, u32)>, cx: &mut Context<Self>) {
        if self.highlights != highlights {
            self.highlights = highlights;
            cx.notify();
        }
    }

    pub fn set_reference_previews(
        &mut self,
        references: Vec<super::ComposerReference>,
        cx: &mut Context<Self>,
    ) {
        if self.reference_previews != references {
            self.reference_previews = references;
            cx.notify();
        }
    }
    fn close_reference_preview(&mut self, cx: &mut Context<Self>) {
        self.reference_hover_task = None;
        self.reference_close_task = None;
        self.hovered_reference = None;
        self.reference_popover_open = false;
        self.reference_popover_hovered = false;
        cx.notify();
    }
    fn delay_close_reference_preview(&mut self, cx: &mut Context<Self>) {
        self.reference_hover_task = None;
        if self.reference_close_task.is_some() || self.hovered_reference.is_none() {
            return;
        }
        let timer = cx
            .background_executor()
            .timer(std::time::Duration::from_millis(150));
        self.reference_close_task = Some(cx.spawn(async move |this, cx| {
            timer.await;
            let _ = this.update(cx, |this, cx| {
                if let Some(task) = this.reference_close_task.take() {
                    task.detach();
                }
                if !this.reference_popover_hovered {
                    this.close_reference_preview(cx);
                }
            });
        }));
    }
    pub fn set_reference_styles(
        &mut self,
        mut styles: Vec<(SharedString, super::Icon, u32)>,
        cx: &mut Context<Self>,
    ) {
        styles.retain(|(token, _, _)| token.len() > 1 && token.starts_with(['@', '$']));
        if self.reference_styles != styles {
            self.reference_styles = styles;
            cx.notify();
        }
    }
    /// Minimum visible rows before the editor stops shrinking.
    pub fn min_rows(mut self, rows: usize) -> Self {
        self.min_rows = rows.max(1);
        self
    }

    pub fn value(&self) -> &str {
        &self.content
    }

    /// Current UTF-8 selection range, for caret-aware host completions.
    pub fn selection_range(&self) -> Range<usize> {
        self.selected_range.clone()
    }

    /// Replace a valid UTF-8 range and leave the caret immediately after it.
    pub fn replace_range(
        &mut self,
        range: Range<usize>,
        text: &str,
        cx: &mut Context<Self>,
    ) -> bool {
        if range.start > range.end
            || range.end > self.content.len()
            || !self.content.is_char_boundary(range.start)
            || !self.content.is_char_boundary(range.end)
        {
            return false;
        }
        self.selected_range = range;
        self.replace_selection(text, cx);
        true
    }

    pub fn is_empty(&self) -> bool {
        self.content.is_empty()
    }

    /// Whether an IME composition is in progress; hosts should not submit mid-composition.
    pub fn is_composing(&self) -> bool {
        self.marked_range.is_some()
    }

    pub fn set_value(&mut self, value: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.paste_task = None;
        if self.hovered_reference.is_some() {
            self.close_reference_preview(cx);
        }
        let content = value.into();
        let end = content.len();
        self.content = content;
        self.lines.clear();
        self.selected_range = end..end;
        self.selection_reversed = false;
        self.marked_range = None;
        cx.notify();
    }

    pub fn set_placeholder(
        &mut self,
        placeholder: impl Into<SharedString>,
        cx: &mut Context<Self>,
    ) {
        let placeholder = placeholder.into();
        if self.placeholder != placeholder {
            self.placeholder = placeholder;
            cx.notify();
        }
    }

    pub fn new(cx: &mut Context<Self>, placeholder: impl Into<SharedString>) -> Self {
        Self {
            theme: None,
            font_size: 13.,
            min_rows: 1,
            placeholder: placeholder.into(),
            content: "".into(),
            selected_range: 0..0,
            marked_range: None,
            selection_reversed: false,
            is_selecting: false,
            focus_handle: cx.focus_handle(),
            last_bounds: None,
            lines: Vec::new(),
            highlights: Vec::new(),
            reference_styles: Vec::new(),
            reference_previews: Vec::new(),
            reference_hitboxes: Vec::new(),
            hovered_reference: None,
            reference_popover_open: false,
            reference_popover_hovered: false,
            reference_hover_task: None,
            reference_close_task: None,
            paste_task: None,
            attach_long_pastes: false,
            context_menu: None,
        }
    }

    pub(crate) fn line_height(&self) -> Pixels {
        px(self.font_size * 1.5)
    }

    fn cursor_offset(&self) -> usize {
        if self.selection_reversed {
            self.selected_range.start
        } else {
            self.selected_range.end
        }
    }

    fn offset_from_utf16(&self, offset: usize) -> usize {
        let mut utf8 = 0;
        let mut utf16 = 0;
        for ch in self.content.chars() {
            if utf16 >= offset {
                break;
            }
            utf16 += ch.len_utf16();
            utf8 += ch.len_utf8();
        }
        utf8
    }

    fn offset_to_utf16(&self, offset: usize) -> usize {
        let mut utf16 = 0;
        for ch in self.content.chars() {
            if utf16 >= offset {
                break;
            }
            utf16 += ch.len_utf16();
        }
        utf16
    }

    fn range_to_utf16(&self, range: &Range<usize>) -> Range<usize> {
        self.offset_to_utf16(range.start)..self.offset_to_utf16(range.end)
    }

    fn range_from_utf16(&self, range: &Range<usize>) -> Range<usize> {
        self.offset_from_utf16(range.start)..self.offset_from_utf16(range.end)
    }

    fn previous_boundary(&self, offset: usize) -> usize {
        self.content
            .char_indices()
            .rev()
            .find_map(|(index, _)| (index < offset).then_some(index))
            .unwrap_or(0)
    }

    fn next_boundary(&self, offset: usize) -> usize {
        self.content
            .char_indices()
            .find_map(|(index, _)| (index > offset).then_some(index))
            .unwrap_or(self.content.len())
    }

    fn move_to(&mut self, offset: usize, cx: &mut Context<Self>) {
        self.selected_range = offset..offset;
        self.selection_reversed = false;
        cx.notify();
    }

    fn select_to(&mut self, offset: usize, cx: &mut Context<Self>) {
        if self.selection_reversed {
            self.selected_range.start = offset;
        } else {
            self.selected_range.end = offset;
        }
        if self.selected_range.end < self.selected_range.start {
            self.selection_reversed = !self.selection_reversed;
            self.selected_range = self.selected_range.end..self.selected_range.start;
        }
        cx.notify();
    }

    fn replace_selection(&mut self, text: &str, cx: &mut Context<Self>) {
        if self.hovered_reference.is_some() {
            self.close_reference_preview(cx);
        }
        let range = self.selected_range.clone();
        self.content = format!(
            "{}{}{}",
            &self.content[..range.start],
            text,
            &self.content[range.end..]
        )
        .into();
        let cursor = range.start + text.len();
        self.selected_range = cursor..cursor;
        self.selection_reversed = false;
        self.marked_range = None;
        cx.notify();
    }

    /// Shape every logical line with the current wrap width. Geometry only;
    /// paint adds selection and composition runs on top.
    fn shaped_lines(&self, window: &Window) -> Vec<EditorLine> {
        let width = self
            .last_bounds
            .map(|bounds| bounds.size.width)
            .unwrap_or(px(400.))
            .max(px(1.));
        let font = window.text_style().font();
        let font_size = px(self.font_size);
        let mut lines = Vec::new();
        let mut start = 0;
        for piece in self.content.split('\n') {
            let run = TextRun {
                letter_spacing: None,
                len: piece.len(),
                font: font.clone(),
                color: gpui::black().into(),
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            if let Ok(wrapped) = window.text_system().shape_text(
                piece.to_string(),
                font_size,
                &[run],
                Some(width),
                None,
            ) {
                for wrapped in wrapped {
                    lines.push(EditorLine { start, wrapped });
                }
            }
            start += piece.len() + 1;
        }
        lines
    }

    fn total_rows(lines: &[EditorLine]) -> usize {
        lines
            .iter()
            .map(|line| line.wrapped.wrap_boundaries.len() + 1)
            .sum()
    }

    /// Byte index of the first character on visual row `row` of a line.
    fn row_start_index(line: &EditorLine, row: usize) -> usize {
        if row == 0 {
            0
        } else {
            let boundary = &line.wrapped.wrap_boundaries[row - 1];
            let run = &line.wrapped.unwrapped_layout.runs[boundary.run_ix];
            run.glyphs[boundary.glyph_ix].index
        }
    }

    /// Byte index just past the last character on visual row `row`.
    fn row_end_index(line: &EditorLine, row: usize) -> usize {
        if row < line.wrapped.wrap_boundaries.len() {
            Self::row_start_index(line, row + 1)
        } else {
            line.wrapped.len()
        }
    }

    /// Locate `offset` as (line, line byte offset, visual rows above the line).
    /// Returns `None` when no lines have been shaped yet (e.g. before the first
    /// paint, which the IME can reach while asking for the caret rect).
    fn locate<'a>(
        lines: &'a [EditorLine],
        offset: usize,
    ) -> Option<(&'a EditorLine, usize, usize)> {
        for (index, line) in lines.iter().enumerate() {
            let end = line.start + line.wrapped.len();
            if offset <= end || index == lines.len() - 1 {
                let local = offset.saturating_sub(line.start).min(line.wrapped.len());
                let rows_above = lines[..index]
                    .iter()
                    .map(|line| line.wrapped.wrap_boundaries.len() + 1)
                    .sum();
                return Some((line, local, rows_above));
            }
        }
        None
    }

    fn caret_point(&self, lines: &[EditorLine], line_height: Pixels) -> gpui::Point<Pixels> {
        let Some((line, local, rows_above)) = Self::locate(lines, self.cursor_offset()) else {
            return point(px(0.), px(0.));
        };
        line.wrapped
            .position_for_index(local, line_height)
            .map(|position| point(position.x, position.y + (rows_above as f32) * line_height))
            .unwrap_or(point(px(0.), (rows_above as f32) * line_height))
    }

    fn index_for_mouse_position(&self, position: gpui::Point<Pixels>) -> usize {
        if self.lines.is_empty() {
            return 0;
        }
        let Some(bounds) = self.last_bounds else {
            return 0;
        };
        let line_height = self.line_height();
        let x = position.x - bounds.left();
        let mut y = (position.y - bounds.top()).max(px(0.));
        let rows_total = Self::total_rows(&self.lines) as f32 * line_height;
        y = y.min(rows_total - px(0.001));
        let mut rows_above = 0usize;
        for (index, line) in self.lines.iter().enumerate() {
            let rows = line.wrapped.wrap_boundaries.len() + 1;
            let top = (rows_above as f32) * line_height;
            let is_last = index == self.lines.len() - 1;
            if y < top + (rows as f32) * line_height || is_last {
                let local_y = y - top;
                let local = line
                    .wrapped
                    .closest_index_for_position(point(x, local_y), line_height)
                    .unwrap_or_else(|closest| closest);
                return (line.start + local).min(self.content.len());
            }
            rows_above += rows;
        }
        self.content.len()
    }
}

impl Focusable for PromptEditor {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

/// Paint @mentions and explicitly registered $skill tokens at word boundaries.
/// Unknown $variables remain ordinary text; files retain the default accent.
fn mention_ranges(
    content: &str,
    highlights: &[(SharedString, u32)],
    default: u32,
) -> Vec<(Range<usize>, u32)> {
    let color_for = |token: &str| -> Option<u32> {
        highlights
            .iter()
            .find(|(text, _)| text.as_ref() == token)
            .map(|(_, color)| *color)
            .or_else(|| token.starts_with('@').then_some(default))
    };
    let mut ranges = Vec::new();
    let mut current: Option<Range<usize>> = None;
    let mut previous_whitespace = true;
    for (index, ch) in content.char_indices() {
        let next = index + ch.len_utf8();
        if let Some(range) = current.as_mut() {
            if ch.is_whitespace() {
                let finished = range.clone();
                if finished.len() > 1
                    && let Some(color) = color_for(&content[finished.clone()])
                {
                    ranges.push((finished, color));
                }
                current = None;
            } else {
                range.end = next;
            }
        } else if matches!(ch, '@' | '$') && previous_whitespace {
            current = Some(index..next);
        }
        previous_whitespace = ch.is_whitespace();
    }
    if let Some(range) = current
        && range.len() > 1
    {
        let token = &content[range.clone()];
        if let Some(color) = color_for(token) {
            ranges.push((range, color));
        }
    }
    ranges
}
