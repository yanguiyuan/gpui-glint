use super::{Avatar, Icon, PastedImage, PromptEditor, PromptEditorEvent};
use crate::theme::ThemePreset;
use gpui::prelude::FluentBuilder;
use gpui::{
    Animation, AnimationExt as _, App, AppContext, BoxShadow, ColorExt, Context, Entity,
    EventEmitter, FocusHandle, Focusable, InteractiveElement, IntoElement, KeyBinding, MouseButton,
    ObjectFit, ParentElement, Render, SharedString, StatefulInteractiveElement, Styled,
    StyledImage, Subscription, Window, actions, deferred, div, img, point, px, relative, rgb, rgba,
};
use std::{collections::HashMap, ops::Range};

/// A standalone @ token around the caret, excluding email addresses.
fn context_query_range(text: &str, caret: usize) -> Option<Range<usize>> {
    if !text.is_char_boundary(caret) {
        return None;
    }
    let prefix = &text[..caret];
    let start = prefix
        .char_indices()
        .rev()
        .find(|(_, ch)| ch.is_whitespace())
        .map_or(0, |(index, ch)| index + ch.len_utf8());
    if !prefix[start..].starts_with('@') {
        return None;
    }
    let end = text[caret..]
        .char_indices()
        .find(|(_, ch)| ch.is_whitespace())
        .map_or(text.len(), |(index, _)| caret + index);
    Some(start..end)
}

actions!(glass_composer, [Submit]);

/// Registers the composer shortcuts: Enter / ⌘-Enter submit, Shift-Enter
/// inserts a newline. Scoped to the `GlassComposer` key context.
pub fn bind_composer_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("enter", Submit, Some("GlassComposer")),
        KeyBinding::new("cmd-enter", Submit, Some("GlassComposer")),
        KeyBinding::new("ctrl-enter", Submit, Some("GlassComposer")),
        KeyBinding::new(
            "shift-enter",
            super::prompt_editor::Newline,
            Some("GlassComposer"),
        ),
    ]);
}

/// A labeled accessory on the composer's bottom bar. Left chips typically
/// trigger attachments or modes; menu chips sit next to the send button.
///
/// Chips created with [`ComposerChip::option`] behave as selects: clicking
/// opens an option menu above the chip, the selected label replaces the
/// chip's own label, and the choice is reported through
/// [`ComposerEvent::ChipSelected`].
#[derive(Clone, Debug)]
pub struct ComposerChip {
    pub id: SharedString,
    pub icon: Option<Icon>,
    pub label: Option<SharedString>,
    /// Icon and label color override, e.g. a warning tint for permission chips.
    pub tint: Option<u32>,
    /// Highlighted toggle state for binary mode chips (e.g. side-question mode).
    pub active: bool,
    pub chevron: bool,
    pub options: Vec<ComposerOption>,
    pub option_avatars: HashMap<SharedString, Avatar>,
    pub default_selected: Option<SharedString>,
}

impl ComposerChip {
    pub fn new(id: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            icon: None,
            label: None,
            tint: None,
            active: false,
            chevron: false,
            options: Vec::new(),
            option_avatars: HashMap::new(),
            default_selected: None,
        }
    }

    pub fn active(mut self, active: bool) -> Self {
        self.active = active;
        self
    }

    pub fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }

    pub fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = Some(label.into());
        self
    }

    pub fn tint(mut self, tint: u32) -> Self {
        self.tint = Some(tint);
        self
    }

    pub fn chevron(mut self) -> Self {
        self.chevron = true;
        self
    }

    /// Adds a selectable option. One or more options turn the chip into a select.
    pub fn option(
        mut self,
        value: impl Into<SharedString>,
        label: impl Into<SharedString>,
    ) -> Self {
        self.options.push(ComposerOption {
            value: value.into(),
            label: label.into(),
            group: None,
            chip_label: None,
            category: None,
            badge: None,
        });
        self
    }

    /// Adds a selectable option with a compact label for the toolbar chip.
    pub fn option_with_chip_label(
        mut self,
        value: impl Into<SharedString>,
        label: impl Into<SharedString>,
        chip_label: impl Into<SharedString>,
    ) -> Self {
        self.options.push(ComposerOption {
            value: value.into(),
            label: label.into(),
            group: None,
            chip_label: Some(chip_label.into()),
            category: None,
            badge: None,
        });
        self
    }

    /// Adds a selectable option belonging to a named group (e.g. a provider).
    pub fn grouped_option(
        mut self,
        group: impl Into<SharedString>,
        value: impl Into<SharedString>,
        label: impl Into<SharedString>,
    ) -> Self {
        self.options.push(ComposerOption {
            value: value.into(),
            label: label.into(),
            group: Some(group.into()),
            chip_label: None,
            category: None,
            badge: None,
        });
        self
    }

    /// Adds a selectable option belonging to a group, with a custom chip label
    /// to display on the toolbar button when selected.
    pub fn grouped_option_with_chip_label(
        mut self,
        group: impl Into<SharedString>,
        value: impl Into<SharedString>,
        label: impl Into<SharedString>,
        chip_label: impl Into<SharedString>,
    ) -> Self {
        self.options.push(ComposerOption {
            value: value.into(),
            label: label.into(),
            group: Some(group.into()),
            chip_label: Some(chip_label.into()),
            category: None,
            badge: None,
        });
        self
    }

    /// Adds a grouped option with category tab membership, optional right-side badge,
    /// and a compact toolbar chip label.
    pub fn grouped_option_with_meta(
        mut self,
        category: impl Into<SharedString>,
        group: impl Into<SharedString>,
        value: impl Into<SharedString>,
        label: impl Into<SharedString>,
        chip_label: impl Into<SharedString>,
        badge: Option<SharedString>,
    ) -> Self {
        self.options.push(ComposerOption {
            value: value.into(),
            label: label.into(),
            group: Some(group.into()),
            chip_label: Some(chip_label.into()),
            category: Some(category.into()),
            badge,
        });
        self
    }

    /// Avatar for a select option, used in both the chip and its menu row.
    pub fn option_avatar(mut self, value: impl Into<SharedString>, avatar: Avatar) -> Self {
        self.option_avatars.insert(value.into(), avatar);
        self
    }

    /// Pre-selects an option by value; defaults to the first option.
    pub fn default_selected(mut self, value: impl Into<SharedString>) -> Self {
        self.default_selected = Some(value.into());
        self
    }
}

/// One selectable value inside a [`ComposerChip`] select.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ComposerOption {
    pub value: SharedString,
    pub label: SharedString,
    pub group: Option<SharedString>,
    pub chip_label: Option<SharedString>,
    pub category: Option<SharedString>,
    pub badge: Option<SharedString>,
}

/// One row of the context panel: an optional icon, a label, and an optional
/// grayed description.
#[derive(Clone, Debug)]
pub struct ComposerContextEntry {
    pub id: SharedString,
    pub icon: Option<Icon>,
    pub label: SharedString,
    pub description: Option<SharedString>,
    /// Icon and inserted-mention color; falls back to the accent color.
    pub color: Option<u32>,
    /// Whether selecting this entry inserts a mention, or only emits an event.
    pub insert_mention: bool,
}

impl ComposerContextEntry {
    pub fn new(id: impl Into<SharedString>, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            icon: None,
            label: label.into(),
            description: None,
            color: None,
            insert_mention: true,
        }
    }

    pub fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }

    pub fn description(mut self, description: impl Into<SharedString>) -> Self {
        self.description = Some(description.into());
        self
    }

    /// Use false for entries that open a picker before inserting a mention.
    pub fn insert_mention(mut self, enabled: bool) -> Self {
        self.insert_mention = enabled;
        self
    }

    pub fn color(mut self, color: u32) -> Self {
        self.color = Some(color);
        self
    }
}

/// A titled (or untitled) group of [`ComposerContextEntry`]s in the panel.
#[derive(Clone, Debug)]
pub struct ComposerContextSection {
    pub title: Option<SharedString>,
    pub entries: Vec<ComposerContextEntry>,
}

impl ComposerContextSection {
    pub fn new(
        title: impl Into<SharedString>,
        entries: impl IntoIterator<Item = ComposerContextEntry>,
    ) -> Self {
        Self {
            title: Some(title.into()),
            entries: entries.into_iter().collect(),
        }
    }

    pub fn untitled(entries: impl IntoIterator<Item = ComposerContextEntry>) -> Self {
        Self {
            title: None,
            entries: entries.into_iter().collect(),
        }
    }
}

/// Measured context usage supplied by the host. A zero capacity hides the
/// indicator; the component never estimates token counts from prompt text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ComposerContextUsage {
    pub used_tokens: u64,
    pub capacity_tokens: u64,
}

impl ComposerContextUsage {
    pub fn new(used_tokens: u64, capacity_tokens: u64) -> Self {
        Self {
            used_tokens,
            capacity_tokens,
        }
    }

    pub fn remaining_tokens(self) -> u64 {
        self.capacity_tokens.saturating_sub(self.used_tokens)
    }

    pub fn remaining_percent(self) -> u8 {
        if self.capacity_tokens == 0 {
            return 0;
        }
        (self.remaining_tokens() as f64 / self.capacity_tokens as f64 * 100.).round() as u8
    }

    fn used_ratio(self) -> f32 {
        if self.capacity_tokens == 0 {
            return 0.;
        }
        (self.used_tokens as f64 / self.capacity_tokens as f64).clamp(0., 1.) as f32
    }

    fn label(self) -> String {
        format!(
            "上下文剩余 {}% · 已使用 {} / {} tokens",
            self.remaining_percent(),
            self.used_tokens,
            self.capacity_tokens
        )
    }
}

/// A visible indicator even when a server has not supplied both numbers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ComposerContextState {
    Initial {
        capacity_tokens: Option<u64>,
    },
    Known(ComposerContextUsage),
    Unknown {
        used_tokens: Option<u64>,
        capacity_tokens: Option<u64>,
    },
}
impl ComposerContextState {
    fn ratio(self) -> f32 {
        match self {
            Self::Known(usage) => usage.used_ratio(),
            Self::Unknown { .. } | Self::Initial { .. } => 0.,
        }
    }
    fn label(self) -> String {
        match self {
            Self::Initial {
                capacity_tokens: Some(capacity),
            } => format!("新会话 · 上下文剩余 100% · 窗口 {capacity} tokens（尚未发送请求）"),
            Self::Initial {
                capacity_tokens: None,
            } => "新会话 · 上下文窗口未知，可在模型设置中填写".into(),
            Self::Known(usage) => format!("{} · 服务端统计，不含未发送草稿", usage.label()),
            Self::Unknown {
                used_tokens,
                capacity_tokens,
            } => match (used_tokens, capacity_tokens) {
                (Some(used), _) => {
                    format!("已使用 {used} tokens · 上下文窗口未知，可在模型设置中填写")
                }
                (_, Some(capacity)) => format!("上下文窗口 {capacity} tokens · 等待服务端返回用量"),
                _ => "上下文窗口与用量未知，可在模型设置中填写窗口上限".into(),
            },
        }
    }
}

/// A prompt ready to send: the text plus any images pasted via ⌘/Ctrl-V.
#[derive(Clone, Debug, PartialEq)]
pub struct ComposerSubmission {
    pub references: Vec<super::ComposerReference>,
    pub text: SharedString,
    pub images: Vec<PastedImage>,
}

impl ComposerSubmission {
    pub fn prompt_text(&self) -> String {
        let references: Vec<_> = self
            .references
            .iter()
            .filter(|reference| reference.is_present(&self.text))
            .map(|r| r.prompt())
            .collect();
        if references.is_empty() {
            self.text.to_string()
        } else {
            format!("{}\n\n{}", self.text, references.join("\n\n"))
        }
    }
    pub fn text(text: impl Into<SharedString>) -> Self {
        Self {
            text: text.into(),
            images: Vec::new(),
            references: Vec::new(),
        }
    }
}

#[derive(Clone, Debug)]
pub enum ComposerEvent {
    QueueSteerRequested {
        id: u64,
        submission: ComposerSubmission,
    },
    QueueAdded {
        id: u64,
        submission: ComposerSubmission,
    },
    QueueEdited {
        id: u64,
        submission: ComposerSubmission,
    },
    QueueMoved {
        source: u64,
        target: u64,
    },
    QueueSubmitted {
        id: u64,
        submission: ComposerSubmission,
    },
    QueueRemoved(u64),
    /// The prompt text changed.
    Changed(SharedString),
    AttachmentsChanged,
    ReferenceHovered(super::ComposerReference),
    AttachmentError(SharedString),
    StopRequested,
    /// An accessory chip without options was clicked; the payload is the chip id.
    ChipClicked(SharedString),
    /// A select-style chip picked a new value.
    ChipSelected {
        chip: SharedString,
        value: SharedString,
    },
    /// The prompt was submitted via the send button or the Enter shortcut.
    Submitted(ComposerSubmission),
    /// A non-blocking side question (`/btw ...` or side mode) that bypasses the queue.
    SideQuestion(ComposerSubmission),
    /// The prompt was queued because a submission is already in flight.
    Queued(ComposerSubmission),
    /// The context panel opened; hosts can refresh its entries asynchronously.
    ContextOpened,
    /// Current @query changed while the panel is open (also emitted on opening).
    ContextQueryChanged(SharedString),
    /// A context panel entry was picked. With automatic mention insertion enabled,
    /// the matching token has already been inserted by the time this is emitted.
    ContextSelected {
        id: SharedString,
        label: SharedString,
    },
}

/// An AI prompt composer: auto-growing multi-line prompt area over a toolbar
/// of accessory chips, with a busy spinner and send button on the right.
///
/// Submitting while [`Composer::busy`] queues the prompt: queued items render
/// as rows above the card with 立即 / edit / dismiss actions, and the next
/// queued prompt is submitted automatically once the host clears `busy`.
struct QueueEntry {
    scope: Option<String>,
    id: u64,
    submission: ComposerSubmission,
    label: Option<SharedString>,
}
impl std::ops::Deref for QueueEntry {
    type Target = ComposerSubmission;
    fn deref(&self) -> &Self::Target {
        &self.submission
    }
}
impl From<ComposerSubmission> for QueueEntry {
    fn from(submission: ComposerSubmission) -> Self {
        Self {
            id: 0,
            scope: None,
            submission,
            label: None,
        }
    }
}

/// A queued prompt being dragged to a new position in the queue.
#[derive(Clone)]
struct QueueDrag {
    owner: gpui::EntityId,
    id: u64,
    label: SharedString,
    theme: ThemePreset,
}
impl Render for QueueDrag {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let p = self.theme.palette();
        div()
            .px(px(12.))
            .py(px(8.))
            .rounded(px(10.))
            .bg(rgb(p.surface))
            .shadow_md()
            .text_size(px(13.))
            .text_color(rgb(p.text))
            .child(self.label.clone())
    }
}

pub struct Composer {
    editor: Entity<PromptEditor>,
    theme: Option<ThemePreset>,
    chips: Vec<ComposerChip>,
    menu_chips: Vec<ComposerChip>,
    hidden_menu_chips: std::collections::HashSet<SharedString>,
    chip_values: HashMap<SharedString, SharedString>,
    chip_menu_widths: std::cell::RefCell<HashMap<SharedString, (u64, f32)>>,
    open_chip: Option<SharedString>,
    chip_menu_category: Option<SharedString>,
    context_usage: Option<ComposerContextState>,
    queue: Vec<QueueEntry>,
    queue_editor: Option<(u64, Entity<PromptEditor>)>,
    queue_editor_references: Vec<super::ComposerReference>,
    queue_editor_subscription: Option<Subscription>,
    managed_queue: bool,
    queue_scope: Option<String>,
    paused_queues: HashMap<String, SharedString>,
    next_queue_id: u64,
    /// Images pasted with ⌘/Ctrl-V, submitted with the next send.
    attachments: Vec<PastedImage>,
    context_trigger: Option<SharedString>,
    context_title: SharedString,
    context_sections: Vec<ComposerContextSection>,
    context_hints: Vec<(SharedString, SharedString)>,
    context_open: bool,
    context_from_at: bool,
    context_selected: usize,
    context_scroll: gpui::ScrollHandle,
    todos: Vec<super::TodoListItem>,
    todos_expanded: bool,
    observed_context_query: SharedString,
    context_on_at: bool,
    observed_text: SharedString,
    mention_colors: HashMap<SharedString, u32>,
    references: Vec<super::ComposerReference>,
    busy: bool,
    stop_on_busy: bool,
    side_question_enabled: bool,
    side_mode: bool,
    disabled: bool,
    clear_on_submit: bool,
    send_enabled_override: Option<bool>,
    focus: FocusHandle,
    _subscriptions: [Subscription; 3],
}

impl EventEmitter<ComposerEvent> for Composer {}
impl Focusable for Composer {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.editor.focus_handle(cx)
    }
}

impl Composer {
    pub fn new(placeholder: impl Into<SharedString>, cx: &mut Context<Self>) -> Self {
        let editor = cx.new(|cx| {
            PromptEditor::new(cx, placeholder)
                .min_rows(2)
                .attach_long_pastes(true)
        });
        let subscription = cx.observe(&editor, |this, _, cx| {
            let text: SharedString = this.editor.read(cx).value().to_owned().into();
            if text != this.observed_text {
                if this.context_on_at
                    && !this.context_sections.is_empty()
                    && this.context_query(cx).is_some()
                {
                    this.open_context_panel(cx);
                    this.context_from_at = true;
                }
                this.observed_text = text.clone();
                cx.emit(ComposerEvent::Changed(text));
            }
            if this.context_from_at && this.context_query(cx).is_none() {
                this.close_context_panel(cx);
            }
            if this.context_open {
                this.emit_context_query(false, cx);
            }
            cx.notify();
        });
        let events = cx.subscribe(&editor, |this, _, event: &PromptEditorEvent, cx| {
            match event {
                PromptEditorEvent::TextAttached(reference) => {
                    this.references.push(reference.clone());
                    this.sync_reference_styles(cx);
                    cx.emit(ComposerEvent::AttachmentsChanged);
                }
                PromptEditorEvent::ReferenceHovered(token) => {
                    if let Some(reference) =
                        this.references.iter().find(|r| r.token == token.as_ref())
                    {
                        cx.emit(ComposerEvent::ReferenceHovered(reference.clone()));
                    }
                }
                PromptEditorEvent::ImagePasted(images) => {
                    if this.attachments.len() + images.len() > 16 {
                        cx.emit(ComposerEvent::AttachmentError(
                            "一次最多添加 16 张图片".into(),
                        ));
                        return;
                    }
                    let bytes: usize = this
                        .attachments
                        .iter()
                        .chain(images)
                        .map(|image| image.bytes().len())
                        .sum();
                    if bytes > 64 * 1024 * 1024 {
                        cx.emit(ComposerEvent::AttachmentError(
                            "附件原始数据总量超过 64MB".into(),
                        ));
                        return;
                    }
                    this.attachments.extend(images.iter().cloned());
                    cx.emit(ComposerEvent::AttachmentsChanged);
                }
                PromptEditorEvent::PasteFailed(error) => {
                    cx.emit(ComposerEvent::AttachmentError(error.clone()))
                }
            }
            cx.notify();
        });
        let theme_sub = cx.observe_global::<crate::theme::ActiveTheme>(|this, cx| {
            if this.theme.is_none() {
                this.sync_reference_styles(cx);
                cx.notify();
            }
        });
        Self {
            editor,
            theme: None,
            chips: Vec::new(),
            menu_chips: Vec::new(),
            hidden_menu_chips: Default::default(),
            chip_values: HashMap::new(),
            chip_menu_widths: Default::default(),
            open_chip: None,
            chip_menu_category: None,
            context_usage: None,
            queue: Vec::new(),
            queue_editor: None,
            queue_editor_references: Vec::new(),
            queue_editor_subscription: None,
            managed_queue: false,
            queue_scope: None,
            paused_queues: HashMap::new(),
            next_queue_id: 0,
            attachments: Vec::new(),
            context_trigger: None,
            context_title: "添加".into(),
            context_sections: Vec::new(),
            context_hints: Vec::new(),
            context_open: false,
            context_from_at: false,
            context_selected: 0,
            context_scroll: Default::default(),
            todos: Vec::new(),
            todos_expanded: false,
            observed_context_query: "".into(),
            context_on_at: false,
            observed_text: "".into(),
            mention_colors: HashMap::new(),
            references: Vec::new(),
            busy: false,
            stop_on_busy: false,
            side_question_enabled: false,
            side_mode: false,
            disabled: false,
            clear_on_submit: true,
            send_enabled_override: None,
            focus: cx.focus_handle(),
            _subscriptions: [subscription, events, theme_sub],
        }
    }

    pub fn theme(mut self, theme: ThemePreset) -> Self {
        self.theme = Some(theme);
        self
    }

    pub fn set_theme(&mut self, theme: ThemePreset, cx: &mut Context<Self>) {
        if self.theme == Some(theme) {
            return;
        }
        self.theme = Some(theme);
        self.sync_reference_styles(cx);
        self.editor
            .update(cx, |editor, cx| editor.set_theme(theme, cx));
        cx.notify();
    }

    pub fn clear_theme(&mut self, cx: &mut Context<Self>) {
        if self.theme.take().is_some() {
            self.sync_reference_styles(cx);
            self.editor.update(cx, |editor, cx| editor.clear_theme(cx));
            cx.notify();
        }
    }

    /// Accessory chips rendered on the left of the bottom bar, in order.
    pub fn chip(mut self, chip: ComposerChip) -> Self {
        self.chips.push(chip);
        self
    }

    /// Updates or appends a left-bar chip without resetting the prompt or queue.
    pub fn set_chip(&mut self, chip: ComposerChip, cx: &mut Context<Self>) {
        if let Some(index) = self.chips.iter().position(|current| current.id == chip.id) {
            self.chips[index] = chip;
        } else {
            self.chips.push(chip);
        }
        cx.notify();
    }

    pub fn set_placeholder(
        &mut self,
        placeholder: impl Into<SharedString>,
        cx: &mut Context<Self>,
    ) {
        self.editor
            .update(cx, |editor, cx| editor.set_placeholder(placeholder, cx));
        cx.notify();
    }

    /// Enables `/btw` prefix and `side_mode` non-blocking side questions.
    pub fn side_question(mut self, enabled: bool) -> Self {
        self.side_question_enabled = enabled;
        self
    }

    pub fn set_side_mode(&mut self, enabled: bool, cx: &mut Context<Self>) {
        if self.side_mode != enabled {
            self.side_mode = enabled;
            cx.notify();
        }
    }

    pub fn side_mode(&self) -> bool {
        self.side_mode
    }

    /// Accessory chips rendered on the right of the bottom bar, before the send button.
    pub fn menu_chip(mut self, chip: ComposerChip) -> Self {
        self.menu_chips.push(chip);
        self
    }

    /// Adds or replaces a toolbar menu without resetting the prompt or queue.
    /// An explicit valid default selects that value; otherwise a still-valid
    /// current selection is retained, falling back to the first option.
    pub fn set_menu_chip(&mut self, chip: ComposerChip, cx: &mut Context<Self>) {
        let valid = |value: &SharedString| chip.options.iter().any(|option| &option.value == value);
        let selected = chip
            .default_selected
            .clone()
            .filter(valid)
            .or_else(|| self.chip_values.get(&chip.id).cloned().filter(valid))
            .or_else(|| chip.options.first().map(|option| option.value.clone()));
        if let Some(value) = selected {
            self.chip_values.insert(chip.id.clone(), value);
        } else {
            self.chip_values.remove(&chip.id);
        }
        if let Some(index) = self
            .menu_chips
            .iter()
            .position(|current| current.id == chip.id)
        {
            self.menu_chips[index] = chip;
        } else {
            self.menu_chips.push(chip);
        }
        // Refreshing another toolbar menu must not dismiss the active menu.
        // Keep this menu open too while its options are still available.
        if self.open_chip.as_ref().is_some_and(|id| {
            self.chips
                .iter()
                .chain(self.menu_chips.iter())
                .find(|chip| &chip.id == id)
                .is_none_or(|chip| chip.options.is_empty())
        }) {
            self.open_chip = None;
        }
        cx.notify();
    }

    /// Changes toolbar visibility without resetting the prompt, selection or queue.
    pub fn set_menu_chip_visible(
        &mut self,
        id: impl Into<SharedString>,
        visible: bool,
        cx: &mut Context<Self>,
    ) {
        let id = id.into();
        let changed = if visible {
            self.hidden_menu_chips.remove(&id)
        } else {
            self.hidden_menu_chips.insert(id.clone())
        };
        if changed {
            if self.open_chip.as_ref() == Some(&id) {
                self.open_chip = None;
            }
            cx.notify();
        }
    }

    /// Makes the chip with this id open the context panel (the `+` /
    /// at-mention panel) instead of emitting `ChipClicked`.
    pub fn context_panel(
        mut self,
        trigger: impl Into<SharedString>,
        title: impl Into<SharedString>,
        sections: impl IntoIterator<Item = ComposerContextSection>,
    ) -> Self {
        self.context_trigger = Some(trigger.into());
        self.context_title = title.into();
        self.context_sections = sections.into_iter().collect();
        self
    }

    /// Bottom hints of the context panel, rendered as key chips with labels.
    pub fn context_hints(
        mut self,
        hints: impl IntoIterator<Item = (impl Into<SharedString>, impl Into<SharedString>)>,
    ) -> Self {
        self.context_hints = hints
            .into_iter()
            .map(|(key, label)| (key.into(), label.into()))
            .collect();
        self
    }

    /// Shows a context usage ring before the model/accessory menus.
    pub fn context_usage(mut self, usage: ComposerContextUsage) -> Self {
        self.context_usage =
            (usage.capacity_tokens > 0).then_some(ComposerContextState::Known(usage));
        self
    }

    /// Updates measured token usage; None or zero capacity hides the ring.
    pub fn set_context_usage(
        &mut self,
        usage: Option<ComposerContextUsage>,
        cx: &mut Context<Self>,
    ) {
        self.set_context_state(
            usage
                .filter(|usage| usage.capacity_tokens > 0)
                .map(ComposerContextState::Known),
            cx,
        );
    }

    pub fn set_context_state(
        &mut self,
        state: Option<ComposerContextState>,
        cx: &mut Context<Self>,
    ) {
        if self.context_usage != state {
            self.context_usage = state;
            cx.notify();
        }
    }

    /// Opens the configured context panel when typing a standalone @.
    pub fn context_on_at(mut self, enabled: bool) -> Self {
        self.context_on_at = enabled;
        self
    }

    /// Appends a colored `@label` mention token to the prompt and registers
    /// its paint color.
    pub fn add_mention(
        &mut self,
        label: impl Into<SharedString>,
        color: u32,
        cx: &mut Context<Self>,
    ) {
        self.add_context_token(format!("@{}", label.into()), color, cx);
    }

    pub fn references(&self, cx: &App) -> Vec<super::ComposerReference> {
        let text = self.editor.read(cx).value();
        self.references
            .iter()
            .filter(|r| r.is_present(&text))
            .cloned()
            .collect()
    }
    pub fn set_references(
        &mut self,
        references: Vec<super::ComposerReference>,
        cx: &mut Context<Self>,
    ) {
        for reference in &self.references {
            self.mention_colors.remove(reference.token.as_str());
        }
        self.references = references;
        self.sync_reference_styles(cx);
    }
    fn sync_reference_styles(&mut self, cx: &mut Context<Self>) {
        let color = crate::theme::resolve_theme(self.theme, cx).palette().accent;
        let mut styles: Vec<_> = self
            .references
            .iter()
            .map(|r| (SharedString::from(r.token.clone()), r.icon(), color))
            .collect();
        for (token, color) in &self.mention_colors {
            if !styles.iter().any(|(t, _, _)| t == token) {
                styles.push((
                    token.clone(),
                    if token.starts_with('$') {
                        Icon::Workflow
                    } else {
                        Icon::User
                    },
                    *color,
                ));
            }
        }
        self.editor.update(cx, |editor, cx| {
            editor.set_reference_styles(styles, cx);
            editor.set_reference_previews(self.references.clone(), cx);
        });
    }
    pub fn set_reference_preview(
        &mut self,
        source: &super::ComposerReference,
        text: &str,
        cx: &mut Context<Self>,
    ) {
        if let Some(reference) = self.references.iter_mut().find(|r| {
            r.token == source.token
                && r.path == source.path
                && r.start_line == source.start_line
                && r.end_line == source.end_line
        }) {
            reference.set_preview(text);
            self.sync_reference_styles(cx);
        }
    }
    pub fn add_reference(
        &mut self,
        mut reference: super::ComposerReference,
        cx: &mut Context<Self>,
    ) {
        if let Some(existing) = self.references.iter_mut().find(|r| {
            r.path == reference.path
                && r.start_line == reference.start_line
                && r.end_line == reference.end_line
        }) {
            reference.token = existing.token.clone();
            *existing = reference.clone();
        } else {
            let base = reference.label();
            let mut token = base.clone();
            let mut number = 2;
            while self.references.iter().any(|r| r.token == token)
                || self.mention_colors.contains_key(token.as_str())
            {
                token = format!("{base}·{number}");
                number += 1;
            }
            reference.token = token;
            self.references.push(reference.clone());
        }
        if self.context_query(cx).is_some() || !reference.is_present(self.editor.read(cx).value()) {
            let accent = crate::theme::resolve_theme(self.theme, cx).palette().accent;
            self.add_context_token(reference.token.clone(), accent, cx);
        }
        self.sync_reference_styles(cx);
        cx.emit(ComposerEvent::AttachmentsChanged);
        cx.notify();
    }

    fn context_query(&self, cx: &App) -> Option<(Range<usize>, String)> {
        let editor = self.editor.read(cx);
        let selection = editor.selection_range();
        if !self.context_on_at || !selection.is_empty() {
            return None;
        }
        let range = context_query_range(editor.value(), selection.end)?;
        let query = editor.value()[range.start + 1..selection.end].to_lowercase();
        Some((range, query))
    }
    /// Query after @ at the caret, or an empty string when no mention is active.
    pub fn context_filter(&self, cx: &App) -> String {
        self.context_query(cx)
            .map(|(_, query)| query)
            .unwrap_or_default()
    }
    fn emit_context_query(&mut self, force: bool, cx: &mut Context<Self>) {
        let query: SharedString = self.context_filter(cx).into();
        if force || query != self.observed_context_query {
            self.context_selected = 0;
            self.context_scroll.scroll_to_top_of_item(0);
            self.observed_context_query = query.clone();
            cx.emit(ComposerEvent::ContextQueryChanged(query));
        }
    }

    /// Consume only the @ query at the caret for an action-only context entry,
    /// such as changing the recipient. Other prompt text and attachments stay intact.
    pub fn clear_context_query(&mut self, cx: &mut Context<Self>) {
        if let Some((range, _)) = self.context_query(cx) {
            self.editor
                .update(cx, |editor, cx| editor.replace_range(range, "", cx));
        }
        self.close_context_panel(cx);
    }

    /// Register known context tokens for highlighting restored drafts as well as
    /// newly selected tokens. No prompt text or attachments are changed.
    pub fn register_context_tokens(
        &mut self,
        tokens: impl IntoIterator<Item = (SharedString, u32)>,
        cx: &mut Context<Self>,
    ) {
        self.mention_colors.extend(tokens);
        let highlights = self
            .mention_colors
            .iter()
            .map(|(token, color)| (token.clone(), *color))
            .collect();
        self.editor
            .update(cx, |editor, cx| editor.set_highlights(highlights, cx));
        self.sync_reference_styles(cx);
    }

    /// Append a literal context token such as `$review`, replacing a trailing
    /// standalone @ trigger. Existing text and pasted images are preserved.
    pub fn add_context_token(
        &mut self,
        token: impl Into<SharedString>,
        color: u32,
        cx: &mut Context<Self>,
    ) {
        let token = token.into();
        let query = self.context_query(cx).map(|(range, _)| range);
        if let Some(mut range) = query {
            if self.editor.read(cx).value()[range.end..].starts_with(' ') {
                range.end += 1;
            }
            let replacement = format!("{token} ");
            self.editor.update(cx, |editor, cx| {
                editor.replace_range(range, &replacement, cx);
            });
        } else {
            let mut next = self.editor.read(cx).value().to_owned();
            if !next.is_empty() && !next.ends_with(' ') && !next.ends_with('\n') {
                next.push(' ');
            }
            next.push_str(&token);
            next.push(' ');
            self.editor
                .update(cx, |editor, cx| editor.set_value(next, cx));
        }
        self.register_context_tokens([(token, color)], cx);
        cx.notify();
    }

    /// Replace dynamic context entries without closing an already open panel.
    pub fn set_context_sections(
        &mut self,
        sections: impl IntoIterator<Item = ComposerContextSection>,
        cx: &mut Context<Self>,
    ) {
        self.context_sections = sections.into_iter().collect();
        if self.context_sections.is_empty() {
            self.context_open = false;
        }
        cx.notify();
    }

    pub fn context_panel_open(&self) -> bool {
        self.context_open
    }

    pub fn set_todos(&mut self, todos: Vec<super::TodoListItem>, cx: &mut Context<Self>) {
        if self.todos != todos {
            // Progress changes must not reopen a list the user collapsed.
            if todos
                .iter()
                .all(|item| item.status == super::TodoListStatus::Completed)
            {
                self.todos_expanded = false;
            }
            self.todos = todos;
            cx.notify();
        }
    }

    pub fn open_context_panel(&mut self, cx: &mut Context<Self>) {
        if !self.context_sections.is_empty() {
            let opening = !self.context_open;
            self.context_open = true;
            self.open_chip = None;
            if opening {
                self.context_from_at = false;
                self.context_selected = 0;
                cx.emit(ComposerEvent::ContextOpened);
                self.emit_context_query(true, cx);
            }
            cx.notify();
        }
    }

    pub fn close_context_panel(&mut self, cx: &mut Context<Self>) {
        self.context_from_at = false;
        if self.context_open {
            self.context_open = false;
            cx.notify();
        }
    }

    /// Shows a spinner on the right while a request is in flight. Clearing the
    /// flag submits the oldest queued prompt, if any.
    pub fn busy(mut self, busy: bool) -> Self {
        self.busy = busy;
        self
    }

    /// Replaces send with a stop button while busy. Defaults to false so
    /// existing queue-based composers retain their submission behavior.
    pub fn stop_on_busy(mut self, enabled: bool) -> Self {
        self.stop_on_busy = enabled;
        self
    }

    /// Enables FIFO dispatch through QueueSubmitted, allowing hosts to bind each
    /// queued prompt to its original session/model. Keeps stop available separately.
    pub fn managed_queue(mut self, enabled: bool) -> Self {
        self.managed_queue = enabled;
        self
    }

    pub fn set_queue_label(
        &mut self,
        id: u64,
        label: impl Into<SharedString>,
        cx: &mut Context<Self>,
    ) {
        if let Some(entry) = self.queue.iter_mut().find(|entry| entry.id == id) {
            entry.label = Some(label.into());
            cx.notify();
        }
    }

    pub fn remove_queued(&mut self, id: u64, cx: &mut Context<Self>) {
        if let Some(index) = self.queue.iter().position(|entry| entry.id == id) {
            self.queue_remove(index, cx);
        }
    }

    pub fn set_busy(&mut self, busy: bool, cx: &mut Context<Self>) {
        self.busy = busy;
        if !busy {
            self.submit_next_queued(cx);
        }
        cx.notify();
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn set_disabled(&mut self, disabled: bool, cx: &mut Context<Self>) {
        self.disabled = disabled;
        cx.notify();
    }

    /// Whether submitting clears the prompt. Defaults to true.
    pub fn clear_on_submit(mut self, clear: bool) -> Self {
        self.clear_on_submit = clear;
        self
    }

    /// Force the send button state; by default it tracks whether the prompt
    /// has any text.
    pub fn send_enabled(mut self, enabled: bool) -> Self {
        self.send_enabled_override = Some(enabled);
        self
    }

    pub fn value(&self, cx: &App) -> SharedString {
        self.editor.read(cx).value().to_owned().into()
    }

    pub fn set_value(&mut self, text: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.editor
            .update(cx, |editor, cx| editor.set_value(text, cx));
        cx.notify();
    }

    /// Restores one conversation's text and images together. Cancels pending
    /// file pastes from the previous conversation via PromptEditor::set_value.
    pub fn set_draft(
        &mut self,
        text: impl Into<SharedString>,
        images: Vec<PastedImage>,
        cx: &mut Context<Self>,
    ) {
        let text = text.into();
        self.set_references(Vec::new(), cx);
        self.observed_text = text.clone();
        for image in std::mem::replace(&mut self.attachments, images) {
            image.remove_thumbnail(cx);
        }
        self.context_open = false;
        self.editor
            .update(cx, |editor, cx| editor.set_value(text, cx));
        cx.notify();
    }

    /// Number of prompts waiting in the queue.
    pub fn queue_len(&self) -> usize {
        self.queue.len()
    }

    /// Images pasted via ⌘/Ctrl-V that will be submitted with the next send.
    pub fn attachments(&self) -> &[PastedImage] {
        &self.attachments
    }

    /// Drops all pasted images without notifying submission flows.
    pub fn clear_attachments(&mut self, cx: &mut Context<Self>) {
        if !self.attachments.is_empty() {
            for image in self.attachments.drain(..) {
                image.remove_thumbnail(cx);
            }
            cx.emit(ComposerEvent::AttachmentsChanged);
            cx.notify();
        }
    }

    fn sendable(&self, cx: &App) -> bool {
        if self.disabled {
            return false;
        }
        match self.send_enabled_override {
            Some(enabled) => enabled,
            None => !self.editor.read(cx).is_empty() || !self.attachments.is_empty(),
        }
    }

    fn submission(&mut self, text: SharedString, cx: &mut Context<Self>) -> ComposerSubmission {
        self.submission_with_clear(text, false, cx)
    }

    fn submission_with_clear(
        &mut self,
        text: SharedString,
        force_clear: bool,
        cx: &mut Context<Self>,
    ) -> ComposerSubmission {
        let clear = force_clear || self.clear_on_submit || self.busy;
        let images = if clear {
            std::mem::take(&mut self.attachments)
        } else {
            self.attachments.clone()
        };
        if clear {
            for image in &images {
                image.remove_thumbnail(cx);
            }
        }
        let references = self
            .references
            .iter()
            .filter(|r| r.is_present(&text))
            .cloned()
            .collect();
        if clear {
            self.set_references(Vec::new(), cx);
        }
        ComposerSubmission {
            text,
            images,
            references,
        }
    }

    fn submit(&mut self, cx: &mut Context<Self>) {
        if !self.sendable(cx) || self.editor.read(cx).is_composing() {
            return;
        }
        let text: SharedString = self.editor.read(cx).value().to_owned().into();
        let side_question_text = if self.side_question_enabled {
            parse_btw_prefix(text.as_ref())
                .map(|rest| SharedString::from(rest.to_owned()))
                .or_else(|| self.side_mode.then(|| text.clone()))
        } else {
            None
        };
        if let Some(question_text) = side_question_text {
            self.editor
                .update(cx, |editor, cx| editor.set_value("", cx));
            let submission = self.submission_with_clear(question_text, true, cx);
            cx.emit(ComposerEvent::SideQuestion(submission));
            cx.notify();
            return;
        }
        if self.clear_on_submit || self.busy {
            self.editor
                .update(cx, |editor, cx| editor.set_value("", cx));
        }
        let submission = self.submission(text.clone(), cx);
        if self.busy {
            self.next_queue_id += 1;
            let id = self.next_queue_id;
            self.queue.push(QueueEntry {
                id,
                scope: self.queue_scope.clone(),
                submission: submission.clone(),
                label: None,
            });
            if self.managed_queue {
                cx.emit(ComposerEvent::QueueAdded {
                    id,
                    submission: submission.clone(),
                });
            }
            cx.emit(ComposerEvent::Queued(submission));
        } else {
            cx.emit(ComposerEvent::Submitted(submission));
        }
        cx.notify();
    }

    /// Group queued prompts by the host conversation and show only that group.
    pub fn set_queue_scope(&mut self, scope: String, cx: &mut Context<Self>) {
        if self.queue_scope.as_ref() == Some(&scope) {
            return;
        }
        self.queue_scope = Some(scope);
        self.todos_expanded = false;
        self.queue_editor = None;
        self.queue_editor_references.clear();
        self.queue_editor_subscription = None;
        cx.notify();
    }

    /// Dispatch the next queued prompt for a conversation that has become idle.
    pub fn submit_scoped_queue(&mut self, scope: &str, cx: &mut Context<Self>) {
        self.submit_next_in_scope(Some(scope), cx);
    }

    /// Hold only this conversation. Updates to busy state and background
    /// completions must not silently restart a paused queue.
    pub fn pause_scoped_queue(
        &mut self,
        scope: &str,
        reason: impl Into<SharedString>,
        cx: &mut Context<Self>,
    ) {
        if self
            .queue
            .iter()
            .any(|entry| entry.scope.as_deref() == Some(scope))
        {
            self.paused_queues
                .entry(scope.to_owned())
                .or_insert_with(|| reason.into());
            cx.notify();
        }
    }

    /// Import in saved order, allocating fresh IDs without emitting QueueAdded.
    /// A restored queue must never dispatch just because its scope became idle.
    pub fn load_paused_submission(
        &mut self,
        scope: &str,
        submission: ComposerSubmission,
        label: Option<SharedString>,
        cx: &mut Context<Self>,
    ) -> u64 {
        self.next_queue_id += 1;
        let id = self.next_queue_id;
        self.queue.push(QueueEntry {
            id,
            scope: Some(scope.to_owned()),
            submission,
            label,
        });
        self.paused_queues
            .insert(scope.to_owned(), "重启后恢复，请核对再发送".into());
        cx.notify();
        id
    }

    /// Return a managed submission whose host failed before starting a turn.
    /// Keep its original ID, references and images without touching the draft.
    pub fn restore_scoped_submission(
        &mut self,
        scope: &str,
        id: u64,
        submission: ComposerSubmission,
        reason: impl Into<SharedString>,
        cx: &mut Context<Self>,
    ) {
        if !self.managed_queue || self.queue.iter().any(|entry| entry.id == id) {
            return;
        }
        let index = self
            .queue
            .iter()
            .position(|e| e.scope.as_deref() == Some(scope))
            .unwrap_or(self.queue.len());
        self.queue.insert(
            index,
            QueueEntry {
                scope: Some(scope.to_owned()),
                id,
                submission,
                label: None,
            },
        );
        self.paused_queues.insert(scope.to_owned(), reason.into());
        cx.notify();
    }

    fn take_queue_head(&mut self, scope: &str, cx: &mut Context<Self>) {
        if self.busy
            || self.queue_editor.is_some()
            || self.queue_scope.as_deref() != Some(scope)
            || !self.paused_queues.contains_key(scope)
        {
            return;
        }
        if !self.value(cx).is_empty()
            || !self.attachments.is_empty()
            || self.editor.read(cx).is_composing()
        {
            cx.emit(ComposerEvent::AttachmentError(
                "输入框中已有草稿，请先处理草稿再取回消息。".into(),
            ));
            return;
        }
        let Some(index) = self
            .queue
            .iter()
            .position(|e| e.scope.as_deref() == Some(scope))
        else {
            return;
        };
        let submission = self.queue[index].submission.clone();
        self.queue_remove(index, cx);
        self.set_draft(submission.text, submission.images, cx);
        self.set_references(submission.references, cx);
        cx.emit(ComposerEvent::AttachmentsChanged);
    }

    fn resume_queue(&mut self, scope: &str, cx: &mut Context<Self>) {
        if self.queue_scope.as_deref() != Some(scope)
            || self.queue_editor.is_some()
            || self.paused_queues.remove(scope).is_none()
        {
            return;
        }
        if !self.busy {
            self.submit_next_queued(cx);
        }
        cx.notify();
    }

    pub fn discard_scoped_queue(&mut self, scope: &str, cx: &mut Context<Self>) {
        self.paused_queues.remove(scope);
        self.queue
            .retain(|entry| entry.scope.as_deref() != Some(scope));
        if self.queue_scope.as_deref() == Some(scope) {
            self.queue_editor = None;
            self.queue_editor_references.clear();
            self.queue_editor_subscription = None;
        }
        cx.notify();
    }

    fn submit_next_queued(&mut self, cx: &mut Context<Self>) {
        let scope = self.queue_scope.clone();
        self.submit_next_in_scope(scope.as_deref(), cx);
    }

    fn submit_next_in_scope(&mut self, scope: Option<&str>, cx: &mut Context<Self>) {
        if scope.is_some_and(|scope| self.paused_queues.contains_key(scope)) {
            return;
        }
        let Some(index) = self
            .queue
            .iter()
            .position(|entry| entry.scope.as_deref() == scope)
        else {
            return;
        };
        if self
            .queue_editor
            .as_ref()
            .is_some_and(|(id, _)| *id == self.queue[index].id)
        {
            return;
        }
        let next = self.queue.remove(index);
        cx.notify();
        if self.managed_queue {
            cx.emit(ComposerEvent::QueueSubmitted {
                id: next.id,
                submission: next.submission,
            });
        } else {
            cx.emit(ComposerEvent::Submitted(next.submission));
        }
    }

    fn queue_submit_now(&mut self, index: usize, cx: &mut Context<Self>) {
        if self.managed_queue {
            return;
        }
        if index >= self.queue.len() {
            return;
        }
        let submission = self.queue.remove(index);
        cx.emit(ComposerEvent::Submitted(submission.submission));
        cx.notify();
    }

    fn queue_edit(&mut self, index: usize, cx: &mut Context<Self>) {
        if index >= self.queue.len() {
            return;
        }
        if self.managed_queue {
            let entry = &self.queue[index];
            let text = entry.text.clone();
            self.queue_editor_references = entry.submission.references.clone();
            let override_theme = self.theme;
            let accent = crate::theme::resolve_theme(override_theme, cx).palette().accent;
            let editor = cx.new(|cx| {
                let mut editor = PromptEditor::new(cx, "编辑排队消息")
                    .min_rows(1)
                    .attach_long_pastes(true);
                if let Some(theme) = override_theme {
                    editor = editor.theme(theme);
                }
                editor.set_value(text, cx);
                editor.set_reference_styles(
                    self.queue_editor_references
                        .iter()
                        .map(|r| (r.token.clone().into(), r.icon(), accent))
                        .collect(),
                    cx,
                );
                editor.set_reference_previews(self.queue_editor_references.clone(), cx);
                editor
            });
            self.queue_editor_subscription = Some(cx.subscribe(
                &editor,
                |this, _, event: &PromptEditorEvent, cx| {
                    if let PromptEditorEvent::TextAttached(reference) = event {
                        this.queue_editor_references.push(reference.clone());
                        cx.notify();
                    }
                },
            ));
            self.queue_editor = Some((entry.id, editor));
            cx.notify();
            return;
        }
        let submission = self.queue.remove(index).submission;
        self.set_references(submission.references, cx);
        for image in std::mem::replace(&mut self.attachments, submission.images) {
            image.remove_thumbnail(cx);
        }
        cx.emit(ComposerEvent::AttachmentsChanged);
        self.editor
            .update(cx, |editor, cx| editor.set_value(submission.text, cx));
        cx.notify();
    }

    fn save_queue_edit(&mut self, cx: &mut Context<Self>) {
        let Some((id, editor)) = &self.queue_editor else {
            return;
        };
        if editor.read(cx).is_composing() {
            return;
        }
        let text: SharedString = editor.read(cx).value().to_owned().into();
        let Some(entry) = self.queue.iter_mut().find(|entry| entry.id == *id) else {
            self.queue_editor = None;
            return;
        };
        if text.trim().is_empty() && entry.images.is_empty() {
            return;
        }
        entry.submission.references = self
            .queue_editor_references
            .iter()
            .filter(|reference| reference.is_present(&text))
            .cloned()
            .collect();
        entry.submission.text = text;
        if self.managed_queue {
            cx.emit(ComposerEvent::QueueEdited {
                id: entry.id,
                submission: entry.submission.clone(),
            });
        }
        self.queue_editor = None;
        self.queue_editor_references.clear();
        self.queue_editor_subscription = None;
        if !self.busy {
            self.submit_next_queued(cx);
        }
        cx.notify();
    }

    fn cancel_queue_edit(&mut self, cx: &mut Context<Self>) {
        self.queue_editor = None;
        self.queue_editor_references.clear();
        self.queue_editor_subscription = None;
        if !self.busy {
            self.submit_next_queued(cx);
        }
        cx.notify();
    }

    fn queue_remove(&mut self, index: usize, cx: &mut Context<Self>) {
        if index < self.queue.len() {
            let removed = self.queue.remove(index);
            if let Some(scope) = &removed.scope {
                if !self
                    .queue
                    .iter()
                    .any(|entry| entry.scope.as_ref() == Some(scope))
                {
                    self.paused_queues.remove(scope);
                }
            }
            let editing = self
                .queue_editor
                .as_ref()
                .is_some_and(|(id, _)| *id == removed.id);
            if editing {
                self.queue_editor = None;
                self.queue_editor_references.clear();
                self.queue_editor_subscription = None;
            }
            if self.managed_queue {
                cx.emit(ComposerEvent::QueueRemoved(removed.id));
            }
            if editing && !self.busy {
                self.submit_next_queued(cx);
            }
            cx.notify();
        }
    }

    /// Moves queued prompt `source` into `target`'s slot. Dispatch is FIFO over this
    /// vector (see [`Self::submit_next_in_scope`]), so this changes sending order too.
    fn queue_move(&mut self, source: u64, target: u64, cx: &mut Context<Self>) {
        if source == target {
            return;
        }
        let Some(from) = self.queue.iter().position(|entry| entry.id == source) else {
            return;
        };
        let Some(to) = self.queue.iter().position(|entry| entry.id == target) else {
            return;
        };
        if self.queue[from].scope != self.queue[to].scope {
            return;
        }
        let entry = self.queue.remove(from);
        // Removing shifts everything after `from` down, so clamp into the new length.
        let to = to.min(self.queue.len());
        self.queue.insert(to, entry);
        if self.managed_queue {
            cx.emit(ComposerEvent::QueueMoved { source, target });
        }
        cx.notify();
    }
}


mod render;
#[cfg(test)]
mod tests;

use render::*;
