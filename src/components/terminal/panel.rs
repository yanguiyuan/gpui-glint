//! Multi-tab terminal container (`TerminalPanel`) with built-in PTY lifecycle and
//! extensible top-right toolbar registration for custom icons and elements.

use super::session::{TerminalLaunchConfig, TerminalShellConfig, next_completion_token};
use super::view::{TerminalView, TerminalViewEvent};
use crate::components::{ClosableTab, ClosableTabs, Icon, IconButton, Tooltip};
use crate::theme::ThemePreset;
use gpui::{
    AnyElement, AnyView, App, AppContext, Context, Entity, EventEmitter, FocusHandle, Focusable,
    IntoElement, Render, SharedString, Subscription, Window, div, prelude::*, px, rgb,
};
use std::path::{Path, PathBuf};
use std::rc::Rc;

/// Customizes how a [`TerminalPanel`] builds [`TerminalLaunchConfig`] for new tabs.
///
/// Arguments: `(working_directory, optional_command, optional_completion_token)`.
pub type TerminalLaunchResolver =
    Rc<dyn Fn(&Path, Option<&str>, Option<&str>) -> Result<TerminalLaunchConfig, String>>;

/// Hook invoked whenever a [`TerminalPanel`] creates a new [`TerminalView`] entity.
pub type TerminalViewCustomizer = Rc<dyn Fn(&Entity<TerminalView>, &mut App)>;

/// Optional external limit check consulted before creating or attaching a new tab.
pub type TerminalTabLimitChecker = Rc<dyn Fn(&App) -> bool>;

/// Renderable content placed in [`TerminalPanel`]'s top-right toolbar area.
#[derive(Clone)]
pub enum TerminalToolbarContent {
    Icon {
        icon: Icon,
        tooltip: SharedString,
        active: Option<Rc<dyn Fn(&App) -> bool>>,
        debug_selector: Option<SharedString>,
        on_click: Rc<dyn Fn(&mut Window, &mut App)>,
    },
    View(AnyView),
    Builder(Rc<dyn Fn(ThemePreset, &mut Window, &mut App) -> AnyElement>),
}

/// Extensible item registered into the top-right toolbar of a [`TerminalPanel`].
#[derive(Clone)]
pub struct TerminalToolbarItem {
    pub id: SharedString,
    pub order: i32,
    pub content: TerminalToolbarContent,
}

impl TerminalToolbarItem {
    /// Creates an icon button item with tooltip and click handler.
    pub fn icon(
        id: impl Into<SharedString>,
        icon: Icon,
        tooltip: impl Into<SharedString>,
        on_click: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            order: 0,
            content: TerminalToolbarContent::Icon {
                icon,
                tooltip: tooltip.into(),
                active: None,
                debug_selector: None,
                on_click: Rc::new(on_click),
            },
        }
    }

    /// Creates a toolbar entry wrapping an arbitrary GPUI view entity.
    pub fn view(id: impl Into<SharedString>, view: impl Into<AnyView>) -> Self {
        Self {
            id: id.into(),
            order: 0,
            content: TerminalToolbarContent::View(view.into()),
        }
    }

    /// Creates a toolbar entry rendered lazily by a closure.
    pub fn custom(
        id: impl Into<SharedString>,
        render_fn: impl Fn(ThemePreset, &mut Window, &mut App) -> AnyElement + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            order: 0,
            content: TerminalToolbarContent::Builder(Rc::new(render_fn)),
        }
    }

    pub fn order(mut self, order: i32) -> Self {
        self.order = order;
        self
    }

    /// Dynamically highlights an icon toolbar button when `predicate` returns `true`.
    pub fn active_fn(mut self, predicate: impl Fn(&App) -> bool + 'static) -> Self {
        if let TerminalToolbarContent::Icon { active, .. } = &mut self.content {
            *active = Some(Rc::new(predicate));
        }
        self
    }

    pub fn debug_selector(mut self, selector: impl Into<SharedString>) -> Self {
        if let TerminalToolbarContent::Icon { debug_selector, .. } = &mut self.content {
            *debug_selector = Some(selector.into());
        }
        self
    }
}

/// Configuration for [`TerminalPanel`].
#[derive(Clone)]
pub struct TerminalPanelConfig {
    pub working_directory: PathBuf,
    pub max_tabs: usize,
    pub default_tab_prefix: SharedString,
    pub show_copy_button: bool,
    pub show_clear_button: bool,
    pub auto_create_first_tab: bool,
    pub launch_env: Vec<(String, String)>,
    pub shell: Option<TerminalShellConfig>,
    pub theme: Option<ThemePreset>,
    pub launch_resolver: Option<TerminalLaunchResolver>,
    pub view_customizer: Option<TerminalViewCustomizer>,
    pub can_add_tab: Option<TerminalTabLimitChecker>,
}

impl Default for TerminalPanelConfig {
    fn default() -> Self {
        let working_directory = std::env::current_dir()
            .ok()
            .or_else(crate::paths::home_dir)
            .unwrap_or_else(|| PathBuf::from("."));
        Self {
            working_directory,
            max_tabs: 16,
            default_tab_prefix: "终端".into(),
            show_copy_button: true,
            show_clear_button: false,
            auto_create_first_tab: true,
            launch_env: Vec::new(),
            shell: None,
            theme: None,
            launch_resolver: None,
            view_customizer: None,
            can_add_tab: None,
        }
    }
}

/// Events emitted by [`TerminalPanel`] to its host layout or workspace.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TerminalPanelEvent {
    TabAdded { tab_id: u64 },
    TabClosed { tab_id: u64 },
    ActiveTabChanged { tab_id: Option<u64> },
    AllTabsClosed,
    MaxTabsReached { limit: usize },
    StatusChanged,
    Activity,
    OpenFile { path: PathBuf, line: Option<usize> },
}

struct TerminalTabEntry {
    id: u64,
    label: SharedString,
    view: Entity<TerminalView>,
    _sub: Subscription,
}

struct RegisteredToolbarEntry {
    item: TerminalToolbarItem,
    seq: u64,
}

/// Self-contained multi-tab terminal panel with built-in PTY sessions, tab controls,
/// copy/clear/restart actions, and an extensible top-right toolbar slot.
pub struct TerminalPanel {
    config: TerminalPanelConfig,
    tabs: Vec<TerminalTabEntry>,
    active_tab_id: Option<u64>,
    next_tab_number: usize,
    toolbar_items: Vec<RegisteredToolbarEntry>,
    next_toolbar_seq: u64,
    focus: FocusHandle,
}

impl EventEmitter<TerminalPanelEvent> for TerminalPanel {}

impl Focusable for TerminalPanel {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.active_terminal()
            .map(|view| view.read(cx).focus_handle(cx))
            .unwrap_or_else(|| self.focus.clone())
    }
}

impl TerminalPanel {
    pub fn new(working_directory: impl Into<PathBuf>, cx: &mut Context<Self>) -> Self {
        let config = TerminalPanelConfig {
            working_directory: working_directory.into(),
            ..TerminalPanelConfig::default()
        };
        Self::with_config(config, cx)
    }

    pub fn with_config(config: TerminalPanelConfig, cx: &mut Context<Self>) -> Self {
        let auto_open = config.auto_create_first_tab;
        let mut panel = Self {
            config,
            tabs: Vec::new(),
            active_tab_id: None,
            next_tab_number: 0,
            toolbar_items: Vec::new(),
            next_toolbar_seq: 1,
            focus: cx.focus_handle(),
        };
        if auto_open {
            panel.new_tab(None, cx);
        }
        panel
    }

    pub fn working_directory(&self) -> &PathBuf {
        &self.config.working_directory
    }

    pub fn set_working_directory(&mut self, dir: PathBuf, cx: &mut Context<Self>) {
        self.config.working_directory = dir;
        cx.notify();
    }

    pub fn set_theme(&mut self, theme: Option<ThemePreset>, cx: &mut Context<Self>) {
        if self.config.theme != theme {
            self.config.theme = theme;
            for tab in &self.tabs {
                tab.view.update(cx, |v, cx| v.set_theme(theme, cx));
            }
            cx.notify();
        }
    }

    fn build_launch_config(&self, command: Option<&str>) -> Result<TerminalLaunchConfig, String> {
        if let Some(resolver) = &self.config.launch_resolver {
            let token = command.map(|_| next_completion_token());
            let mut cfg = resolver(
                &self.config.working_directory,
                command,
                token.as_deref(),
            )?;
            if cfg.completion_token.is_none() {
                cfg.completion_token = token;
            }
            for (k, v) in &self.config.launch_env {
                cfg.env.push((k.clone(), v.clone()));
            }
            return Ok(cfg);
        }
        let mut cfg = TerminalLaunchConfig::new(self.config.working_directory.clone());
        cfg.command = command.map(str::to_owned);
        cfg.env = self.config.launch_env.clone();
        cfg.shell = self.config.shell.clone();
        Ok(cfg)
    }

    fn subscribe_tab_view(
        &self,
        view: &Entity<TerminalView>,
        cx: &mut Context<Self>,
    ) -> Subscription {
        cx.subscribe(view, |_, _, event: &TerminalViewEvent, cx| match event {
            TerminalViewEvent::StatusChanged => {
                cx.emit(TerminalPanelEvent::StatusChanged);
                cx.notify();
            }
            TerminalViewEvent::Activity => {
                cx.emit(TerminalPanelEvent::Activity);
            }
            TerminalViewEvent::OpenFile { path, line } => {
                cx.emit(TerminalPanelEvent::OpenFile {
                    path: path.clone(),
                    line: *line,
                });
            }
        })
    }

    fn can_open_another_tab(&self, cx: &App) -> bool {
        self.tabs.len() < self.config.max_tabs.max(1)
            && self
                .config
                .can_add_tab
                .as_ref()
                .is_none_or(|check| check(cx))
    }

    fn spawn_tab(
        &mut self,
        label: SharedString,
        command: Option<String>,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) -> Option<u64> {
        if !self.can_open_another_tab(cx) {
            cx.emit(TerminalPanelEvent::MaxTabsReached {
                limit: self.config.max_tabs.max(1),
            });
            return None;
        }
        let launch_result = self.build_launch_config(command.as_deref());
        let theme_override = self.config.theme;
        let working_dir = self.config.working_directory.clone();
        let view = cx.new(|cx| {
            let mut terminal = match launch_result {
                Ok(launch) => TerminalView::with_config(launch, cx),
                Err(error) => TerminalView::with_startup_error(working_dir, error, cx),
            };
            if theme_override.is_some() {
                terminal.set_theme(theme_override, cx);
            }
            terminal
        });
        if let Some(customizer) = self.config.view_customizer.clone() {
            customizer(&view, cx);
        }
        self.push_tab_entry(label, view, window, cx)
    }

    fn push_tab_entry(
        &mut self,
        label: SharedString,
        view: Entity<TerminalView>,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) -> Option<u64> {
        let tab_id = view.entity_id().as_u64();
        let sub = self.subscribe_tab_view(&view, cx);
        self.tabs.push(TerminalTabEntry {
            id: tab_id,
            label,
            view: view.clone(),
            _sub: sub,
        });
        self.active_tab_id = Some(tab_id);
        if let Some(window) = window {
            window.focus(&view.read(cx).focus_handle(cx), cx);
        }
        cx.emit(TerminalPanelEvent::TabAdded { tab_id });
        cx.emit(TerminalPanelEvent::ActiveTabChanged {
            tab_id: Some(tab_id),
        });
        cx.notify();
        Some(tab_id)
    }

    /// Attaches an externally created [`TerminalView`] (e.g. a completed or action session)
    /// into this panel as a tab.
    pub fn attach_tab(
        &mut self,
        label: impl Into<SharedString>,
        view: Entity<TerminalView>,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) -> Option<u64> {
        let id = view.entity_id().as_u64();
        if self.tabs.iter().any(|t| t.id == id) {
            self.select_tab(id, window, cx);
            return Some(id);
        }
        self.push_tab_entry(label.into(), view, window, cx)
    }

    /// Removes a tab by ID and returns its [`TerminalView`] entity, optionally stopping its PTY.
    pub fn detach_tab(
        &mut self,
        tab_id: u64,
        stop: bool,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) -> Option<Entity<TerminalView>> {
        let index = self.tabs.iter().position(|t| t.id == tab_id)?;
        let removed = self.tabs.remove(index);
        if stop {
            removed.view.update(cx, |v, cx| v.stop(cx));
        }
        cx.emit(TerminalPanelEvent::TabClosed { tab_id });

        if self.tabs.is_empty() {
            self.active_tab_id = None;
            if let Some(window) = window {
                window.focus(&self.focus, cx);
            }
            cx.emit(TerminalPanelEvent::ActiveTabChanged { tab_id: None });
            cx.emit(TerminalPanelEvent::AllTabsClosed);
        } else if self.active_tab_id == Some(tab_id) {
            let next_idx = index.min(self.tabs.len() - 1);
            let next_id = self.tabs[next_idx].id;
            let next_view = self.tabs[next_idx].view.clone();
            self.active_tab_id = Some(next_id);
            if let Some(window) = window {
                window.focus(&next_view.read(cx).focus_handle(cx), cx);
            }
            cx.emit(TerminalPanelEvent::ActiveTabChanged {
                tab_id: Some(next_id),
            });
        }
        cx.notify();
        Some(removed.view)
    }

    pub fn new_tab(
        &mut self,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) -> Option<u64> {
        self.next_tab_number = self.next_tab_number.saturating_add(1);
        let label: SharedString =
            format!("{} {}", self.config.default_tab_prefix, self.next_tab_number).into();
        self.spawn_tab(label, None, window, cx)
    }

    pub fn new_command_tab(
        &mut self,
        label: impl Into<SharedString>,
        command: impl Into<String>,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) -> Option<u64> {
        self.spawn_tab(label.into(), Some(command.into()), window, cx)
    }

    pub fn select_tab(
        &mut self,
        tab_id: u64,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        let Some(entry) = self.tabs.iter().find(|t| t.id == tab_id) else {
            return;
        };
        let changed = self.active_tab_id != Some(tab_id);
        self.active_tab_id = Some(tab_id);
        if let Some(window) = window {
            window.focus(&entry.view.read(cx).focus_handle(cx), cx);
        }
        if changed {
            cx.emit(TerminalPanelEvent::ActiveTabChanged {
                tab_id: Some(tab_id),
            });
            cx.notify();
        }
    }

    pub fn close_tab(
        &mut self,
        tab_id: u64,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        let _ = self.detach_tab(tab_id, true, window, cx);
    }

    pub fn close_active_tab(&mut self, window: Option<&mut Window>, cx: &mut Context<Self>) {
        if let Some(id) = self.active_tab_id {
            self.close_tab(id, window, cx);
        }
    }

    pub fn run_in_active_tab(&mut self, command: &str, cx: &mut Context<Self>) -> bool {
        let Some(view) = self.active_terminal() else {
            return false;
        };
        view.update(cx, |v, cx| v.run_command(command, cx));
        true
    }

    pub fn copy_active_output(&self, cx: &mut App) {
        if let Some(view) = self.active_terminal() {
            view.update(cx, |v, cx| v.copy_output(cx));
        }
    }

    pub fn clear_active_tab(&self, cx: &mut App) {
        if let Some(view) = self.active_terminal() {
            view.update(cx, |v, cx| v.clear(cx));
        }
    }

    pub fn restart_active_tab(&self, cx: &mut App) {
        if let Some(view) = self.active_terminal() {
            view.update(cx, |v, cx| v.restart(cx));
        }
    }

    pub fn stop_all(&mut self, cx: &mut Context<Self>) {
        for tab in &self.tabs {
            tab.view.update(cx, |v, cx| v.stop(cx));
        }
        cx.notify();
    }

    /// Registers or replaces an extensible item in the top-right toolbar.
    pub fn register_toolbar_item(&mut self, item: TerminalToolbarItem, cx: &mut Context<Self>) {
        let seq = self.next_toolbar_seq;
        self.next_toolbar_seq = self.next_toolbar_seq.saturating_add(1);
        if let Some(existing) = self.toolbar_items.iter_mut().find(|e| e.item.id == item.id) {
            existing.item = item;
        } else {
            self.toolbar_items.push(RegisteredToolbarEntry { item, seq });
        }
        self.toolbar_items.sort_by_key(|e| (e.item.order, e.seq));
        cx.notify();
    }

    pub fn register_toolbar_icon(
        &mut self,
        id: impl Into<SharedString>,
        icon: Icon,
        tooltip: impl Into<SharedString>,
        on_click: impl Fn(&mut Window, &mut App) + 'static,
        cx: &mut Context<Self>,
    ) {
        self.register_toolbar_item(TerminalToolbarItem::icon(id, icon, tooltip, on_click), cx);
    }

    pub fn register_toolbar_view(
        &mut self,
        id: impl Into<SharedString>,
        view: impl Into<AnyView>,
        cx: &mut Context<Self>,
    ) {
        self.register_toolbar_item(TerminalToolbarItem::view(id, view), cx);
    }

    pub fn register_toolbar_element(
        &mut self,
        id: impl Into<SharedString>,
        render_fn: impl Fn(ThemePreset, &mut Window, &mut App) -> AnyElement + 'static,
        cx: &mut Context<Self>,
    ) {
        self.register_toolbar_item(TerminalToolbarItem::custom(id, render_fn), cx);
    }

    pub fn set_toolbar_items(
        &mut self,
        items: Vec<TerminalToolbarItem>,
        cx: &mut Context<Self>,
    ) {
        self.toolbar_items.clear();
        for item in items {
            let seq = self.next_toolbar_seq;
            self.next_toolbar_seq = self.next_toolbar_seq.saturating_add(1);
            self.toolbar_items.push(RegisteredToolbarEntry { item, seq });
        }
        self.toolbar_items.sort_by_key(|e| (e.item.order, e.seq));
        cx.notify();
    }

    pub fn clear_toolbar_items(&mut self, cx: &mut Context<Self>) {
        if !self.toolbar_items.is_empty() {
            self.toolbar_items.clear();
            cx.notify();
        }
    }

    pub fn tabs(&self) -> Vec<(u64, SharedString, Entity<TerminalView>)> {
        self.tabs
            .iter()
            .map(|t| (t.id, t.label.clone(), t.view.clone()))
            .collect()
    }

    pub fn first_tab_view(&self) -> Option<Entity<TerminalView>> {
        self.tabs.first().map(|t| t.view.clone())
    }

    pub fn unregister_toolbar_item(&mut self, id: &str, cx: &mut Context<Self>) -> bool {
        let Some(pos) = self
            .toolbar_items
            .iter()
            .position(|e| e.item.id.as_ref() == id)
        else {
            return false;
        };
        self.toolbar_items.remove(pos);
        cx.notify();
        true
    }

    pub fn toolbar_item_ids(&self) -> Vec<&str> {
        self.toolbar_items
            .iter()
            .map(|e| e.item.id.as_ref())
            .collect()
    }

    pub fn tab_count(&self) -> usize {
        self.tabs.len()
    }

    pub fn active_tab_id(&self) -> Option<u64> {
        self.active_tab_id
    }

    pub fn active_terminal(&self) -> Option<Entity<TerminalView>> {
        self.active_tab_id
            .and_then(|id| self.tabs.iter().find(|t| t.id == id))
            .or_else(|| self.tabs.first())
            .map(|t| t.view.clone())
    }

    pub fn is_running(&self, cx: &App) -> bool {
        self.tabs.iter().any(|tab| tab.view.read(cx).is_running())
    }

    fn render_toolbar(
        &self,
        theme: ThemePreset,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let p = theme.palette();
        let mut bar = div()
            .id("glint-terminal-toolbar")
            .debug_selector(|| "glint-terminal-toolbar".into())
            .flex()
            .items_center()
            .gap_1p5();

        if self.config.show_copy_button {
            let weak_copy = cx.entity().downgrade();
            let btn = IconButton::new(Icon::Copy, "复制输出")
                .plain()
                .theme(theme)
                .render()
                .id("glint-terminal-copy-output")
                .on_click(move |_, _, cx| {
                    let _ = weak_copy.update(cx, |this, cx| this.copy_active_output(cx));
                });
            bar = bar.child(Tooltip::new(btn, "复制输出").theme(theme).render(cx));
        }

        if self.config.show_clear_button {
            let weak_clear = cx.entity().downgrade();
            let btn = IconButton::new(Icon::Trash, "清屏")
                .plain()
                .theme(theme)
                .render()
                .id("glint-terminal-clear-btn")
                .on_click(move |_, _, cx| {
                    let _ = weak_clear.update(cx, |this, cx| this.clear_active_tab(cx));
                });
            bar = bar.child(Tooltip::new(btn, "清屏").theme(theme).render(cx));
        }

        let extras: Vec<TerminalToolbarItem> = self
            .toolbar_items
            .iter()
            .map(|e| e.item.clone())
            .collect();
        for item in extras {
            let el: AnyElement = match item.content {
                TerminalToolbarContent::Icon {
                    icon,
                    tooltip,
                    active,
                    debug_selector,
                    on_click,
                } => {
                    let is_active = active.as_ref().is_some_and(|pred| pred(cx));
                    let selector = debug_selector.unwrap_or_else(|| item.id.clone());
                    let btn = IconButton::new(icon, tooltip.clone())
                        .plain()
                        .theme(theme)
                        .render()
                        .id(SharedString::from(format!("glint-term-tb-{}", item.id)))
                        .debug_selector(move || selector.to_string())
                        .when(is_active, |b| {
                            b.bg(rgb(p.accent_tint)).text_color(rgb(p.accent))
                        })
                        .on_click(move |_, window, cx| {
                            on_click(window, cx);
                        });
                    Tooltip::new(btn, tooltip)
                        .theme(theme)
                        .render(cx)
                        .into_any_element()
                }
                TerminalToolbarContent::View(view) => view.into_any_element(),
                TerminalToolbarContent::Builder(builder) => builder(theme, window, cx),
            };
            bar = bar.child(el);
        }

        bar
    }
}

impl Render for TerminalPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = crate::theme::resolve_theme(self.config.theme, cx);
        let p = theme.palette();
        let active_id = self
            .active_tab_id
            .filter(|id| self.tabs.iter().any(|t| t.id == *id))
            .or_else(|| self.tabs.first().map(|t| t.id));
        let active_view = active_id
            .and_then(|id| self.tabs.iter().find(|t| t.id == id))
            .map(|t| t.view.clone());

        let tabs: Vec<ClosableTab> = self
            .tabs
            .iter()
            .map(|entry| {
                let state = entry.view.read(cx);
                let running = state.is_running();
                let tab_label = if active_id == Some(entry.id) && !running {
                    SharedString::from(format!("{} · {}", entry.label, state.status_label()))
                } else {
                    entry.label.clone()
                };
                let tab = ClosableTab::new(entry.id, tab_label);
                if running {
                    tab.status_dot(0x22c55e)
                } else if state.completed_successfully() {
                    tab.icon(Icon::CheckCircle)
                } else {
                    tab.icon(Icon::Shell)
                }
            })
            .collect();

        let weak_select = cx.entity().downgrade();
        let weak_close = cx.entity().downgrade();
        let weak_add = cx.entity().downgrade();
        let weak_empty_add = cx.entity().downgrade();

        let toolbar = self.render_toolbar(theme, window, cx);
        let mut tab_bar = ClosableTabs::new(tabs)
            .selected(active_id)
            .pills(true)
            .theme(theme)
            .fill_height()
            .content_padding(0.0)
            .trailing(toolbar)
            .on_select(move |id, window, cx| {
                let _ = weak_select.update(cx, |this, cx| {
                    this.select_tab(id, Some(window), cx);
                });
            })
            .on_close(move |id, window, cx| {
                let _ = weak_close.update(cx, |this, cx| {
                    this.close_tab(id, Some(window), cx);
                });
            })
            .on_add(move |window, cx| {
                let _ = weak_add.update(cx, |this, cx| {
                    this.new_tab(Some(window), cx);
                });
            });

        if let (Some(id), Some(view)) = (active_id, active_view) {
            tab_bar = tab_bar.content(id, view);
        } else {
            tab_bar = tab_bar.empty_content(
                div()
                    .size_full()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap_2()
                    .text_size(px(12.5))
                    .text_color(rgb(p.text_muted))
                    .child("暂无打开的终端会话")
                    .child(
                        div()
                            .id("glint-terminal-empty-new")
                            .px_3()
                            .py_1()
                            .rounded(px(6.))
                            .bg(rgb(p.surface_subtle))
                            .border_1()
                            .border_color(rgb(p.border))
                            .text_color(rgb(p.text))
                            .cursor_pointer()
                            .hover(|s| s.border_color(rgb(p.accent)))
                            .on_click(move |_, window, cx| {
                                let _ = weak_empty_add.update(cx, |this, cx| {
                                    this.new_tab(Some(window), cx);
                                });
                            })
                            .child("新建终端"),
                    ),
            );
        }

        div()
            .id("glint-terminal-panel")
            .debug_selector(|| "glint-terminal-panel".into())
            .size_full()
            .min_h_0()
            .flex()
            .flex_col()
            .overflow_hidden()
            .track_focus(&self.focus)
            .child(tab_bar)
    }
}
