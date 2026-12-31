//! Command registration, shortcut validation/formatting, and keybinding helpers for [`super::IslandLayout`].

use super::actions::{ActionDispatcher, RunCommand};
use crate::components::{CommandItem, Icon};
use gpui::{App, KeyBinding, Keystroke, NoAction, SharedString, Window};
use std::rc::Rc;

/// Default GPUI key context attached to [`super::IslandLayout`]'s root element.
pub const ISLAND_LAYOUT_KEY_CONTEXT: &str = "IslandLayout";

/// Cross-platform keyboard shortcut specification bound to a [`LayoutCommand`].
///
/// Uses GPUI keystroke syntax (e.g. `"secondary-b"`, `"secondary-shift-p"`, or chords
/// like `"secondary-k secondary-s"`). `"primary-"` prefixes are normalized to
/// `"secondary-"` (`cmd` on macOS, `ctrl` on Windows/Linux).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shortcut {
    pub keystrokes: SharedString,
    pub context: Option<SharedString>,
    pub display_label: Option<SharedString>,
}

impl Shortcut {
    pub fn new(keystrokes: impl AsRef<str>) -> Self {
        let normalized = normalize_keystrokes(keystrokes.as_ref());
        Self {
            keystrokes: normalized.into(),
            context: Some(ISLAND_LAYOUT_KEY_CONTEXT.into()),
            display_label: None,
        }
    }

    pub fn primary(key: &str) -> Self {
        Self::new(format!("secondary-{key}"))
    }

    pub fn primary_shift(key: &str) -> Self {
        Self::new(format!("secondary-shift-{key}"))
    }

    pub fn primary_alt(key: &str) -> Self {
        Self::new(format!("secondary-alt-{key}"))
    }

    pub fn context(mut self, context: impl Into<SharedString>) -> Self {
        self.context = Some(context.into());
        self
    }

    /// Binds this shortcut globally with no key-context restriction.
    pub fn global(mut self) -> Self {
        self.context = None;
        self
    }

    pub fn label(mut self, display_label: impl Into<SharedString>) -> Self {
        self.display_label = Some(display_label.into());
        self
    }

    /// Validates that every whitespace-separated chord token parses via [`Keystroke::parse`].
    pub fn validate(&self) -> Result<(), String> {
        let trimmed = self.keystrokes.trim();
        if trimmed.is_empty() {
            return Err("shortcut keystrokes must not be empty".to_owned());
        }
        for token in trimmed.split_whitespace() {
            Keystroke::parse(token)
                .map_err(|err| format!("invalid keystroke `{token}` in `{trimmed}`: {err}"))?;
        }
        Ok(())
    }

    /// Formats this shortcut for UI display using platform-native modifier glyphs/names.
    pub fn formatted_label(&self) -> SharedString {
        if let Some(label) = &self.display_label {
            return label.clone();
        }
        let formatted: Vec<String> = self
            .keystrokes
            .split_whitespace()
            .filter_map(|token| Keystroke::parse(token).ok().map(format_keystroke))
            .collect();
        if formatted.is_empty() {
            self.keystrokes.clone()
        } else {
            formatted.join(" ").into()
        }
    }
}

impl From<&str> for Shortcut {
    fn from(value: &str) -> Self {
        Self::new(value)
    }
}

impl From<String> for Shortcut {
    fn from(value: String) -> Self {
        Self::new(value)
    }
}

fn normalize_keystrokes(raw: &str) -> String {
    raw.split_whitespace()
        .map(|token| {
            if let Some(rest) = token.strip_prefix("primary-") {
                format!("secondary-{rest}")
            } else {
                token.replace("-primary-", "-secondary-")
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn format_key_name(key: &str) -> String {
    match key.to_ascii_lowercase().as_str() {
        "escape" => "Esc".to_owned(),
        "enter" | "return" => "Enter".to_owned(),
        "space" => "Space".to_owned(),
        "backspace" => "Backspace".to_owned(),
        "delete" => "Delete".to_owned(),
        "tab" => "Tab".to_owned(),
        "left" => "←".to_owned(),
        "right" => "→".to_owned(),
        "up" => "↑".to_owned(),
        "down" => "↓".to_owned(),
        other if other.len() == 1 => other.to_ascii_uppercase(),
        other => other.to_owned(),
    }
}

fn format_keystroke(ks: Keystroke) -> String {
    let key = format_key_name(&ks.key);
    if cfg!(target_os = "macos") {
        let mut out = String::new();
        if ks.modifiers.control {
            out.push('⌃');
        }
        if ks.modifiers.alt {
            out.push('⌥');
        }
        if ks.modifiers.shift {
            out.push('⇧');
        }
        if ks.modifiers.platform {
            out.push('⌘');
        }
        out.push_str(&key);
        out
    } else {
        let mut parts = Vec::with_capacity(5);
        if ks.modifiers.control {
            parts.push("Ctrl");
        }
        if ks.modifiers.alt {
            parts.push("Alt");
        }
        if ks.modifiers.shift {
            parts.push("Shift");
        }
        if ks.modifiers.platform {
            parts.push("Meta");
        }
        parts.push(&key);
        parts.join("+")
    }
}

/// Execution behavior attached to a [`LayoutCommand`].
#[derive(Clone)]
pub enum CommandHandler {
    Action(Rc<dyn Fn() -> Box<dyn gpui::Action>>),
    Callback(Rc<dyn Fn(&mut Window, &mut App)>),
}

/// Declarative command registered into [`super::IslandLayout`], optionally bound to shortcuts.
#[derive(Clone)]
pub struct LayoutCommand {
    pub id: SharedString,
    pub label: SharedString,
    pub description: Option<SharedString>,
    pub group: SharedString,
    pub category: SharedString,
    pub keywords: SharedString,
    pub icon: Option<Icon>,
    pub shortcuts: Vec<Shortcut>,
    pub enabled: Option<Rc<dyn Fn(&App) -> bool>>,
    pub order: i32,
    pub handler: Option<CommandHandler>,
}

impl LayoutCommand {
    pub fn new(id: impl Into<SharedString>, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            description: None,
            group: SharedString::default(),
            category: SharedString::default(),
            keywords: SharedString::default(),
            icon: None,
            shortcuts: Vec::new(),
            enabled: None,
            order: 0,
            handler: None,
        }
    }

    pub fn description(mut self, description: impl Into<SharedString>) -> Self {
        self.description = Some(description.into());
        self
    }

    pub fn group(mut self, group: impl Into<SharedString>) -> Self {
        self.group = group.into();
        self
    }

    pub fn category(mut self, category: impl Into<SharedString>) -> Self {
        self.category = category.into();
        self
    }

    pub fn keywords(mut self, keywords: impl Into<SharedString>) -> Self {
        self.keywords = keywords.into();
        self
    }

    pub fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }

    pub fn order(mut self, order: i32) -> Self {
        self.order = order;
        self
    }

    pub fn shortcut(mut self, shortcut: impl Into<Shortcut>) -> Self {
        self.shortcuts.push(shortcut.into());
        self
    }

    pub fn shortcuts(mut self, shortcuts: impl IntoIterator<Item = Shortcut>) -> Self {
        self.shortcuts.extend(shortcuts);
        self
    }

    pub fn enabled_fn(mut self, predicate: impl Fn(&App) -> bool + 'static) -> Self {
        self.enabled = Some(Rc::new(predicate));
        self
    }

    /// Binds this command to dispatch a typed GPUI action through the layout's [`ActionDispatcher`].
    pub fn action<A: gpui::Action + Clone>(mut self, action: A) -> Self {
        self.handler = Some(CommandHandler::Action(Rc::new(move || {
            Box::new(action.clone())
        })));
        self
    }

    /// Binds this command to invoke a callback outside any `IslandLayout` borrow.
    pub fn on_run(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.handler = Some(CommandHandler::Callback(Rc::new(handler)));
        self
    }

    pub fn is_enabled(&self, cx: &App) -> bool {
        self.enabled.as_ref().is_none_or(|pred| pred(cx))
    }

    pub fn primary_shortcut_label(&self) -> Option<SharedString> {
        self.shortcuts.first().map(Shortcut::formatted_label)
    }

    pub fn to_command_item(&self, cx: &App) -> CommandItem {
        let mut item = CommandItem::new(self.id.clone(), self.label.clone())
            .group(self.group.clone())
            .category(self.category.clone())
            .keywords(self.keywords.clone())
            .disabled(!self.is_enabled(cx));
        if let Some(desc) = &self.description {
            item = item.description(desc.clone());
        }
        if let Some(icon) = self.icon {
            item = item.icon(icon);
        }
        if let Some(shortcut) = self.primary_shortcut_label() {
            item = item.shortcut(shortcut);
        }
        item
    }
}

pub(super) struct PreparedCommandExecution {
    pub handler: CommandHandler,
    pub actions: ActionDispatcher,
}

impl PreparedCommandExecution {
    pub(super) fn run(self, window: &mut Window, cx: &mut App) {
        match self.handler {
            CommandHandler::Action(make_action) => {
                let action = make_action();
                self.actions.dispatch_boxed(action.as_ref(), window, cx);
            }
            CommandHandler::Callback(callback) => {
                callback(window, cx);
            }
        }
    }
}

pub(super) fn bind_command_shortcuts(
    command_id: &SharedString,
    shortcuts: &[Shortcut],
    cx: &mut App,
) -> Result<(), String> {
    if shortcuts.is_empty() {
        return Ok(());
    }
    for shortcut in shortcuts {
        shortcut.validate()?;
    }
    let bindings: Vec<KeyBinding> = shortcuts
        .iter()
        .map(|s| {
            KeyBinding::new(
                s.keystrokes.as_ref(),
                RunCommand::new(command_id.clone()),
                s.context.as_deref(),
            )
        })
        .collect();
    cx.bind_keys(bindings);
    Ok(())
}

pub(super) fn unbind_command_shortcuts(shortcuts: &[Shortcut], cx: &mut App) {
    let bindings: Vec<KeyBinding> = shortcuts
        .iter()
        .filter(|s| s.validate().is_ok())
        .map(|s| KeyBinding::new(s.keystrokes.as_ref(), NoAction, s.context.as_deref()))
        .collect();
    if !bindings.is_empty() {
        cx.bind_keys(bindings);
    }
}
