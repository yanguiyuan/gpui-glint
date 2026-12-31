//! Standalone native PTY terminal view component (`TerminalView`).

use super::session::{
    CELL_H, FONT_SIZE, TerminalColors, TerminalLaunchConfig, TerminalLineContext,
    TerminalOutputLink, TerminalSession, key_bytes, resolve_color, resolve_output_target,
    terminal_font, terminal_line_snapshot, terminal_logical_line,
};
use crate::components::{
    BackgroundTaskState, ContextMenu, PopupMenuAction, PopupMenuEntry, open_context_popup,
};
use crate::theme::ThemePreset;
use alacritty_terminal::{
    event_loop::Msg,
    grid::{Dimensions, Scroll},
    index::{Column, Line, Point as TermPoint, Side},
    selection::{Selection, SelectionType},
    term::{TermMode, cell::Flags},
};
use gpui::{
    AnyElement, App, Bounds, ClipboardItem, Context, CursorStyle, ElementInputHandler, Entity,
    EntityInputHandler, EventEmitter, FocusHandle, Focusable, Font, FontWeight, IntoElement,
    KeyBinding, MouseButton, Pixels, Point, Render, SharedString, Subscription, Task, TextAlign,
    TextRun, UTF16Selection, Window, canvas, div, fill, point, prelude::*, px, rgb, rgb_to_hsla,
    size,
};
use std::{
    collections::HashSet,
    ops::Range,
    path::{Path, PathBuf},
    rc::Rc,
};

gpui::actions!(
    glint_terminal,
    [
        TerminalPaste,
        TerminalCopy,
        TerminalCopyOrInterrupt,
        TerminalClear,
    ]
);

/// Default GPUI key context for [`TerminalView`].
pub const TERMINAL_KEY_CONTEXT: &str = "GlintTerminal";

/// Binds standard copy/paste/interrupt/clear shortcuts for [`TerminalView`].
pub fn bind_terminal_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("ctrl-c", TerminalCopyOrInterrupt, Some(TERMINAL_KEY_CONTEXT)),
        KeyBinding::new("ctrl-v", TerminalPaste, Some(TERMINAL_KEY_CONTEXT)),
        KeyBinding::new("ctrl-shift-v", TerminalPaste, Some(TERMINAL_KEY_CONTEXT)),
        KeyBinding::new("cmd-v", TerminalPaste, Some(TERMINAL_KEY_CONTEXT)),
        KeyBinding::new("ctrl-shift-c", TerminalCopy, Some(TERMINAL_KEY_CONTEXT)),
        KeyBinding::new("cmd-c", TerminalCopy, Some(TERMINAL_KEY_CONTEXT)),
        KeyBinding::new("cmd-k", TerminalClear, Some(TERMINAL_KEY_CONTEXT)),
        KeyBinding::new("ctrl-shift-k", TerminalClear, Some(TERMINAL_KEY_CONTEXT)),
    ]);
}

/// Lifecycle state of a [`TerminalView`] PTY session.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TerminalStatus {
    Starting,
    Running,
    Stopping,
    Completed(i32),
    Failed(i32),
    Exited,
    StartError(String),
}

impl TerminalStatus {
    pub fn label(&self) -> String {
        match self {
            Self::Starting => "启动中…".into(),
            Self::Running => "运行中…".into(),
            Self::Stopping => "正在停止…".into(),
            Self::Completed(code) => format!("已完成 · 退出码 {code}"),
            Self::Failed(code) => format!("运行失败 · 退出码 {code}"),
            Self::Exited => "已退出".into(),
            Self::StartError(_) => "启动失败".into(),
        }
    }

    pub fn is_running(&self) -> bool {
        matches!(self, Self::Starting | Self::Running)
    }
}

/// Events emitted by [`TerminalView`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TerminalViewEvent {
    StatusChanged,
    Activity,
    OpenFile { path: PathBuf, line: Option<usize> },
}

/// Context passed to a custom [`TerminalContextMenuBuilder`] when opening the terminal menu.
#[derive(Clone, Debug)]
pub struct TerminalContextMenuInfo {
    pub working_directory: PathBuf,
    pub selected_text: Option<String>,
    pub resolved_link: Option<TerminalOutputLink>,
}

/// Extends the terminal's built-in right-click menu with host-specific entries.
pub type TerminalContextMenuBuilder =
    Rc<dyn Fn(&TerminalContextMenuInfo, Entity<TerminalView>, &App) -> Vec<PopupMenuEntry>>;

/// Intercepts terminal key events before built-in VT handling. Return `true` to consume.
pub type TerminalKeyInterceptor = Rc<dyn Fn(&gpui::KeyDownEvent, &mut Window, &mut App) -> bool>;

/// Renders an optional overlay element above the terminal canvas.
pub type TerminalOverlayRenderer =
    Rc<dyn Fn(ThemePreset, &mut Window, &mut App) -> Option<AnyElement>>;

struct TerminalContextMenuState {
    window_id: gpui::WindowId,
    position: Point<Pixels>,
    resolved: Option<TerminalOutputLink>,
    selected: Option<String>,
}

/// Single-session native PTY terminal emulator view.
pub struct TerminalView {
    config: TerminalLaunchConfig,
    working_dir: PathBuf,
    theme_override: Option<ThemePreset>,
    debug_selector: SharedString,
    font: Font,
    configured_font: SharedString,
    cell_width: f32,
    session: Option<TerminalSession>,
    _theme_sub: Subscription,
    focus: FocusHandle,
    _session_task: Option<Task<()>>,
    error: Option<String>,
    preedit: String,
    bounds: Bounds<Pixels>,
    dragging: bool,
    exit_notified: bool,
    stop_requested: bool,
    command_output: bool,
    hover_point: Option<TermPoint>,
    hover_cells: HashSet<(i32, usize)>,
    hover_revision: u64,
    hover_task: Option<Task<()>>,
    context_menu: Option<TerminalContextMenuState>,
    context_menu_builder: Option<TerminalContextMenuBuilder>,
    key_interceptor: Option<TerminalKeyInterceptor>,
    overlay_renderer: Option<TerminalOverlayRenderer>,
}

impl EventEmitter<TerminalViewEvent> for TerminalView {}

impl Focusable for TerminalView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl TerminalView {
    pub fn new(working_directory: impl Into<PathBuf>, cx: &mut Context<Self>) -> Self {
        Self::with_config(TerminalLaunchConfig::new(working_directory), cx)
    }

    pub fn with_config(config: TerminalLaunchConfig, cx: &mut Context<Self>) -> Self {
        let working_dir = config
            .working_directory
            .clone()
            .or_else(|| std::env::current_dir().ok())
            .or_else(crate::paths::home_dir)
            .unwrap_or_else(|| PathBuf::from("."));
        Self::create_inner(config, working_dir, None, cx)
    }

    /// Creates a terminal view displaying `error` immediately when launch config resolution failed.
    pub fn with_startup_error(
        working_directory: impl Into<PathBuf>,
        error: impl Into<String>,
        cx: &mut Context<Self>,
    ) -> Self {
        let working_dir = working_directory.into();
        let config = TerminalLaunchConfig::new(working_dir.clone());
        Self::create_inner(config, working_dir, Some(error.into()), cx)
    }

    fn create_inner(
        config: TerminalLaunchConfig,
        working_dir: PathBuf,
        initial_error: Option<String>,
        cx: &mut Context<Self>,
    ) -> Self {
        let configured_font = crate::code_font::family();
        let (font, cell_width) = terminal_font(cx.text_system(), &configured_font);
        let command_output = config.command.is_some();

        let _theme_sub = cx.observe_global::<crate::theme::ActiveTheme>(|this, cx| {
            let theme = this.resolved_theme(cx);
            if let Some(session) = &this.session {
                *session.listener.colors.lock().unwrap() = TerminalColors::for_theme(theme);
            }
            cx.notify();
        });

        let mut view = Self {
            config,
            working_dir,
            theme_override: None,
            debug_selector: "glint-terminal-view".into(),
            font,
            configured_font,
            cell_width,
            session: None,
            _theme_sub,
            focus: cx.focus_handle(),
            _session_task: None,
            error: initial_error,
            preedit: String::new(),
            bounds: Bounds::default(),
            dragging: false,
            exit_notified: false,
            stop_requested: false,
            command_output,
            hover_point: None,
            hover_cells: HashSet::new(),
            hover_revision: 0,
            hover_task: None,
            context_menu: None,
            context_menu_builder: None,
            key_interceptor: None,
            overlay_renderer: None,
        };
        if view.error.is_none() {
            view.spawn_session(cx);
        }
        view
    }

    fn resolved_theme(&self, cx: &App) -> ThemePreset {
        crate::theme::resolve_theme(self.theme_override, cx)
    }

    fn spawn_session(&mut self, cx: &mut Context<Self>) {
        self.session = None;
        self.error = None;
        self.exit_notified = false;
        self.stop_requested = false;
        self.clear_path_hover();

        let theme = self.resolved_theme(cx);
        let launch = self.config.clone();
        let start = cx
            .background_executor()
            .spawn(async move { TerminalSession::start(&launch, theme) });
        let task = cx.spawn(async move |weak, cx| {
            let receiver = match start.await {
                Ok((session, receiver)) => {
                    if weak
                        .update(cx, |this, cx| {
                            *session.listener.colors.lock().unwrap() =
                                TerminalColors::for_theme(this.resolved_theme(cx));
                            if this.stop_requested {
                                let _ = session.sender.send(Msg::Shutdown);
                            }
                            this.session = Some(session);
                            cx.emit(TerminalViewEvent::StatusChanged);
                            cx.notify();
                        })
                        .is_err()
                    {
                        return;
                    }
                    receiver
                }
                Err(error) => {
                    let _ = weak.update(cx, |this, cx| {
                        this.error = Some(error);
                        cx.emit(TerminalViewEvent::StatusChanged);
                        cx.notify();
                    });
                    return;
                }
            };
            while receiver.recv().await.is_ok() {
                if weak
                    .update(cx, |this, cx| {
                        this.clear_path_hover();
                        if this.command_output {
                            cx.emit(TerminalViewEvent::Activity);
                        }
                        if !this.exit_notified
                            && this.session.as_ref().is_some_and(TerminalSession::exited)
                        {
                            this.exit_notified = true;
                            cx.emit(TerminalViewEvent::StatusChanged);
                        }
                        cx.notify();
                    })
                    .is_err()
                {
                    break;
                }
            }
        });
        self._session_task = Some(task);
    }

    pub fn working_directory(&self) -> &Path {
        &self.working_dir
    }

    pub fn shell_label(&self) -> Option<&str> {
        self.session.as_ref().map(|s| s.label.as_str())
    }

    pub fn set_debug_selector(&mut self, selector: impl Into<SharedString>) {
        self.debug_selector = selector.into();
    }

    pub fn set_context_menu_builder(&mut self, builder: Option<TerminalContextMenuBuilder>) {
        self.context_menu_builder = builder;
    }

    pub fn set_key_interceptor(&mut self, interceptor: Option<TerminalKeyInterceptor>) {
        self.key_interceptor = interceptor;
    }

    pub fn set_overlay_renderer(&mut self, renderer: Option<TerminalOverlayRenderer>) {
        self.overlay_renderer = renderer;
    }

    pub fn clear_preedit(&mut self, cx: &mut Context<Self>) {
        if !self.preedit.is_empty() {
            self.preedit.clear();
            cx.notify();
        }
    }

    pub fn prompt_context(&self) -> Option<TerminalLineContext> {
        self.session
            .as_ref()
            .map(|s| s.capture_line_context(&self.preedit))
    }

    pub fn stop_requested(&self) -> bool {
        self.stop_requested
    }

    pub fn is_session_ready(&self) -> bool {
        self.session.is_some()
    }

    pub fn cell_width(&self) -> f32 {
        self.cell_width
    }

    pub fn font(&self) -> &Font {
        &self.font
    }

    pub fn bounds(&self) -> Bounds<Pixels> {
        self.bounds
    }

    pub fn theme(&self, cx: &App) -> ThemePreset {
        self.resolved_theme(cx)
    }

    pub fn screen_text(&self) -> String {
        self.session
            .as_ref()
            .map(|s| {
                s.term
                    .lock()
                    .grid()
                    .display_iter()
                    .map(|cell| cell.c)
                    .collect()
            })
            .unwrap_or_default()
    }

    pub fn columns(&self) -> usize {
        self.session
            .as_ref()
            .map(|s| s.term.lock().columns())
            .unwrap_or(0)
    }

    pub fn background_task_state(&self) -> BackgroundTaskState {
        if self.is_running() {
            BackgroundTaskState::Running
        } else if self.stop_requested {
            BackgroundTaskState::Cancelled
        } else if self.completed_successfully() {
            BackgroundTaskState::Completed
        } else if matches!(
            self.status(),
            TerminalStatus::Failed(_) | TerminalStatus::StartError(_)
        ) {
            BackgroundTaskState::Failed
        } else {
            BackgroundTaskState::Finished
        }
    }

    pub fn set_theme(&mut self, theme: Option<ThemePreset>, cx: &mut Context<Self>) {
        if self.theme_override != theme {
            self.theme_override = theme;
            let resolved = self.resolved_theme(cx);
            if let Some(session) = &self.session {
                *session.listener.colors.lock().unwrap() = TerminalColors::for_theme(resolved);
            }
            cx.notify();
        }
    }

    pub fn status(&self) -> TerminalStatus {
        if let Some(err) = &self.error {
            return TerminalStatus::StartError(err.clone());
        }
        if let Some(session) = &self.session {
            if session.exited() {
                if self.stop_requested {
                    return TerminalStatus::Exited;
                }
                return match session.exit_code() {
                    Some(0) => TerminalStatus::Completed(0),
                    Some(code) => TerminalStatus::Failed(code),
                    None => TerminalStatus::Exited,
                };
            }
            if self.stop_requested {
                TerminalStatus::Stopping
            } else {
                TerminalStatus::Running
            }
        } else if self.stop_requested {
            TerminalStatus::Stopping
        } else {
            TerminalStatus::Starting
        }
    }

    pub fn status_label(&self) -> String {
        if self.stop_requested && self.session.as_ref().is_some_and(TerminalSession::exited) {
            "已停止".into()
        } else {
            self.status().label()
        }
    }

    pub fn is_running(&self) -> bool {
        self.error.is_none()
            && !self.stop_requested
            && !self.session.as_ref().is_some_and(TerminalSession::exited)
    }

    pub fn completed_successfully(&self) -> bool {
        matches!(self.status(), TerminalStatus::Completed(0))
    }

    pub fn run_command(&mut self, command: &str, cx: &mut Context<Self>) {
        let Some(session) = &self.session else {
            return;
        };
        let trimmed = command.trim();
        if trimmed.is_empty() {
            return;
        }
        self.command_output = true;
        cx.emit(TerminalViewEvent::Activity);
        session.input(format!("{trimmed}\r").into_bytes());
        cx.notify();
    }

    pub fn send_input(&mut self, bytes: Vec<u8>, cx: &mut Context<Self>) {
        if let Some(session) = &self.session {
            session.input(bytes);
            cx.notify();
        }
    }

    pub fn clear(&mut self, cx: &mut Context<Self>) {
        if let Some(session) = &self.session {
            session.clear();
            self.clear_path_hover();
            cx.notify();
        }
    }

    pub fn copy_output(&self, cx: &mut App) {
        if let Some(session) = &self.session {
            let term = session.term.lock();
            let text = term.bounds_to_string(
                TermPoint::new(term.topmost_line(), Column(0)),
                TermPoint::new(term.bottommost_line(), Column(term.columns() - 1)),
            );
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        }
    }

    pub fn stop(&mut self, cx: &mut Context<Self>) {
        self.stop_requested = true;
        if let Some(session) = &self.session {
            let _ = session.sender.send(Msg::Shutdown);
        }
        cx.emit(TerminalViewEvent::StatusChanged);
        cx.notify();
    }

    pub fn restart(&mut self, cx: &mut Context<Self>) {
        self.spawn_session(cx);
        cx.emit(TerminalViewEvent::StatusChanged);
        cx.notify();
    }

    fn on_paste(&mut self, _: &TerminalPaste, _: &mut Window, cx: &mut Context<Self>) {
        if let (Some(session), Some(text)) = (
            &self.session,
            cx.read_from_clipboard().and_then(|item| item.text()),
        ) {
            let text = text.replace('\x1b', "").replace("\r\n", "\n");
            let bracketed = session
                .term
                .lock()
                .mode()
                .contains(TermMode::BRACKETED_PASTE);
            self.command_output = !bracketed && text.contains(['\r', '\n']);
            if self.command_output {
                cx.emit(TerminalViewEvent::Activity);
            }
            session.input(if bracketed {
                format!("\x1b[200~{text}\x1b[201~").into_bytes()
            } else {
                text.replace('\n', "\r").into_bytes()
            });
            cx.notify();
        }
    }

    fn on_copy(&mut self, _: &TerminalCopy, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = self
            .session
            .as_ref()
            .and_then(|s| s.term.lock().selection_to_string())
        {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        }
    }

    fn on_copy_or_interrupt(
        &mut self,
        _: &TerminalCopyOrInterrupt,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(session) = &self.session {
            let selected = session
                .term
                .lock()
                .selection_to_string()
                .filter(|text| !text.is_empty());
            if let Some(text) = selected {
                cx.write_to_clipboard(ClipboardItem::new_string(text));
            } else {
                self.command_output = true;
                cx.emit(TerminalViewEvent::Activity);
                session.input(vec![3]);
            }
        }
    }

    fn on_clear(&mut self, _: &TerminalClear, _: &mut Window, cx: &mut Context<Self>) {
        self.clear(cx);
    }

    fn on_key(&mut self, event: &gpui::KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.context_menu.is_some() && event.keystroke.key == "escape" {
            self.context_menu = None;
            cx.stop_propagation();
            cx.notify();
            return;
        }
        if let Some(interceptor) = self.key_interceptor.clone()
            && interceptor(event, window, cx)
        {
            cx.stop_propagation();
            return;
        }
        if !self.preedit.is_empty() {
            cx.propagate();
            return;
        }
        let key = &event.keystroke;
        self.command_output = key.key == "enter";
        if self.command_output {
            cx.emit(TerminalViewEvent::Activity);
        }
        if (key.modifiers.platform || key.modifiers.control) && key.key == "v" {
            self.on_paste(&TerminalPaste, window, cx);
            cx.stop_propagation();
            return;
        }
        if (key.modifiers.platform || (key.modifiers.control && key.modifiers.shift))
            && key.key == "c"
        {
            self.on_copy(&TerminalCopy, window, cx);
            cx.stop_propagation();
            return;
        }
        if key.modifiers.control && !key.modifiers.shift && !key.modifiers.alt && key.key == "c" {
            self.on_copy_or_interrupt(&TerminalCopyOrInterrupt, window, cx);
            cx.stop_propagation();
            return;
        }
        let application = self
            .session
            .as_ref()
            .is_some_and(|session| session.term.lock().mode().contains(TermMode::APP_CURSOR));
        if let Some(bytes) = key_bytes(
            &key.key,
            key.modifiers.control,
            key.modifiers.alt,
            key.modifiers.shift,
            application,
        ) {
            if let Some(session) = &self.session {
                session.input(bytes);
            }
            cx.stop_propagation();
            cx.notify();
        } else {
            cx.propagate();
        }
    }

    fn grid_point(&self, position: Point<Pixels>) -> TermPoint {
        let offset = self
            .session
            .as_ref()
            .map_or(0, |s| s.term.lock().grid().display_offset());
        let columns = (f32::from(self.bounds.size.width) / self.cell_width).max(2.0) as usize;
        let rows = (f32::from(self.bounds.size.height) / CELL_H).max(1.0) as usize;
        let col = ((f32::from(position.x - self.bounds.left()) / self.cell_width).max(0.0)
            as usize)
            .min(columns - 1);
        let row = ((f32::from(position.y - self.bounds.top()) / CELL_H).max(0.0) as usize)
            .min(rows - 1);
        TermPoint::new(Line(row as i32 - offset as i32), Column(col))
    }

    fn reveal_output_path(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        self.dragging = false;
        let Some(session) = &self.session else {
            return;
        };
        if !self.bounds.contains(&position) {
            return;
        }
        let pt = self.grid_point(position);
        let (text, offset) = terminal_logical_line(&session.term.lock(), pt);
        let root = self.working_dir.clone();
        let allow_local = !self.config.disable_local_path_links;
        let work = cx
            .background_executor()
            .spawn(async move { resolve_output_target(&text, offset, &root, allow_local) });
        cx.spawn(async move |weak, cx| {
            if let Some((link, _)) = work.await {
                match link {
                    TerminalOutputLink::Url(url) => {
                        let _ = cx.update(|cx| cx.open_url(&url));
                    }
                    TerminalOutputLink::File { path, line } => {
                        let _ = weak.update(cx, |_, cx| {
                            cx.emit(TerminalViewEvent::OpenFile { path, line });
                        });
                    }
                }
            }
        })
        .detach();
    }

    fn build_context_menu_entries(
        weak: gpui::WeakEntity<Self>,
        working_directory: &Path,
        resolved: Option<TerminalOutputLink>,
        selected: Option<String>,
        extra_builder: Option<&TerminalContextMenuBuilder>,
        cx: &App,
    ) -> Vec<PopupMenuEntry> {
        let mut items: Vec<PopupMenuEntry> = Vec::new();
        let close = |entity: &gpui::WeakEntity<Self>, cx: &mut App| {
            let _ = entity.update(cx, |this, cx| {
                this.context_menu = None;
                cx.notify();
            });
        };
        if let Some(TerminalOutputLink::Url(url)) = &resolved {
            let open_url = url.clone();
            let entity = weak.clone();
            items.push(
                PopupMenuAction::new("glint-term-open-url", "在浏览器中打开", move |_, cx| {
                    close(&entity, cx);
                    cx.open_url(&open_url);
                })
                .into(),
            );
            let copy_url = url.clone();
            let entity = weak.clone();
            items.push(
                PopupMenuAction::new("glint-term-copy-url", "复制链接", move |_, cx| {
                    close(&entity, cx);
                    cx.write_to_clipboard(ClipboardItem::new_string(copy_url.clone()));
                })
                .into(),
            );
        } else if let Some(TerminalOutputLink::File { path, line }) = &resolved {
            let reveal_path = path.clone();
            let entity = weak.clone();
            items.push(
                PopupMenuAction::new(
                    "glint-term-reveal",
                    crate::desktop::reveal_in_file_manager_label(),
                    move |_, cx| {
                        close(&entity, cx);
                        cx.reveal_path(&reveal_path);
                    },
                )
                .into(),
            );
            let emit_path = path.clone();
            let line = *line;
            let entity = weak.clone();
            items.push(
                PopupMenuAction::new("glint-term-open-file", "在编辑器中打开", move |_, cx| {
                    let _ = entity.update(cx, |this, cx| {
                        this.context_menu = None;
                        cx.emit(TerminalViewEvent::OpenFile {
                            path: emit_path.clone(),
                            line,
                        });
                        cx.notify();
                    });
                })
                .into(),
            );
            let copy_path = crate::paths::display_path(path);
            let entity = weak.clone();
            items.push(
                PopupMenuAction::new("glint-term-copy-path", "复制路径", move |_, cx| {
                    close(&entity, cx);
                    cx.write_to_clipboard(ClipboardItem::new_string(copy_path.clone()));
                })
                .into(),
            );
        }
        if let Some(text) = &selected {
            if !items.is_empty() {
                items.push(PopupMenuEntry::Separator);
            }
            let copy_text = text.clone();
            let entity = weak.clone();
            items.push(
                PopupMenuAction::new("glint-term-copy", "复制", move |_, cx| {
                    close(&entity, cx);
                    cx.write_to_clipboard(ClipboardItem::new_string(copy_text.clone()));
                })
                .into(),
            );
        }
        if !items.is_empty() {
            items.push(PopupMenuEntry::Separator);
        }
        let entity = weak.clone();
        items.push(
            PopupMenuAction::new("glint-term-paste", "粘贴", move |window, cx| {
                let _ = entity.update(cx, |this, cx| {
                    this.context_menu = None;
                    this.on_paste(&TerminalPaste, window, cx);
                    cx.notify();
                });
            })
            .into(),
        );
        let entity = weak.clone();
        items.push(
            PopupMenuAction::new("glint-term-copy-all", "复制全部输出", move |_, cx| {
                let _ = entity.update(cx, |this, cx| {
                    this.context_menu = None;
                    this.copy_output(cx);
                    cx.notify();
                });
            })
            .into(),
        );
        if let (Some(builder), Some(view)) = (extra_builder, weak.upgrade()) {
            let info = TerminalContextMenuInfo {
                working_directory: working_directory.to_path_buf(),
                selected_text: selected,
                resolved_link: resolved,
            };
            let extra_items = builder(&info, view, cx);
            if !extra_items.is_empty() {
                items.push(PopupMenuEntry::Separator);
                items.extend(extra_items);
            }
        }
        items.push(PopupMenuEntry::Separator);
        let entity = weak.clone();
        items.push(
            PopupMenuAction::new("glint-term-clear", "清屏", move |_, cx| {
                let _ = entity.update(cx, |this, cx| {
                    this.context_menu = None;
                    this.clear(cx);
                });
            })
            .into(),
        );
        let entity = weak;
        items.push(
            PopupMenuAction::new("glint-term-restart", "重启会话", move |_, cx| {
                let _ = entity.update(cx, |this, cx| {
                    this.context_menu = None;
                    this.restart(cx);
                });
            })
            .into(),
        );
        items
    }

    fn open_context_menu(
        &mut self,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(session) = &self.session else {
            return;
        };
        self.context_menu = None;
        let pt = self
            .bounds
            .contains(&position)
            .then(|| self.grid_point(position));
        let (line_snapshot, selected) = {
            let term = session.term.lock();
            let line_snapshot = pt.map(|p| terminal_logical_line(&term, p));
            let selected = term.selection_to_string().filter(|s| !s.is_empty());
            (line_snapshot, selected)
        };
        let root = self.working_dir.clone();
        let allow_local = !self.config.disable_local_path_links;
        let extra_builder = self.context_menu_builder.clone();
        let handle = window.window_handle();
        let resolve_root = root.clone();
        let work = cx.background_executor().spawn(async move {
            line_snapshot
                .and_then(|(text, offset)| resolve_output_target(&text, offset, &resolve_root, allow_local))
        });
        cx.spawn(async move |weak, cx| {
            let resolved = work.await.map(|(link, _)| link);
            let _ = cx.update_window(handle, |_, window, cx| {
                let items = Self::build_context_menu_entries(
                    weak.clone(),
                    &root,
                    resolved.clone(),
                    selected.clone(),
                    extra_builder.as_ref(),
                    cx,
                );
                if !open_context_popup(items, position, window, cx) {
                    let window_id = window.window_handle().window_id();
                    let _ = weak.update(cx, |this, cx| {
                        this.context_menu = Some(TerminalContextMenuState {
                            window_id,
                            position,
                            resolved,
                            selected,
                        });
                        cx.notify();
                    });
                }
            });
        })
        .detach();
    }

    fn context_menu_view(&self, window: &Window, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        let state = self.context_menu.as_ref()?;
        if state.window_id != window.window_handle().window_id() {
            return None;
        }
        let items = Self::build_context_menu_entries(
            cx.weak_entity(),
            &self.working_dir,
            state.resolved.clone(),
            state.selected.clone(),
            self.context_menu_builder.as_ref(),
            cx,
        );
        let theme = self.resolved_theme(cx);
        let weak_dismiss = cx.entity().downgrade();
        Some(
            ContextMenu::new("glint-terminal-context-menu", state.position)
                .width(220.0)
                .theme(theme)
                .priority(140)
                .on_dismiss(move |_, cx| {
                    let _ = weak_dismiss.update(cx, |this, cx| {
                        this.context_menu = None;
                        cx.notify();
                    });
                })
                .children(items.into_iter().map(|entry| entry.render(theme)))
                .render(cx),
        )
    }

    fn clear_path_hover(&mut self) {
        self.hover_revision = self.hover_revision.wrapping_add(1);
        self.hover_task = None;
        self.hover_point = None;
        self.hover_cells.clear();
    }

    fn update_path_hover(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        if !self.bounds.contains(&position) {
            if self.hover_point.is_some() {
                self.clear_path_hover();
                cx.notify();
            }
            return;
        }
        let pt = self.grid_point(position);
        if self.hover_point == Some(pt) || self.hover_cells.contains(&(pt.line.0, pt.column.0)) {
            return;
        }
        self.clear_path_hover();
        self.hover_point = Some(pt);
        let Some(session) = &self.session else {
            return;
        };
        let snapshot = terminal_line_snapshot(&session.term.lock(), pt);
        let root = self.working_dir.clone();
        let allow_local = !self.config.disable_local_path_links;
        let revision = self.hover_revision;
        self.hover_task = Some(cx.spawn(async move |weak, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(60))
                .await;
            let cells = cx
                .background_executor()
                .spawn(async move {
                    let Some((_, range)) = resolve_output_target(
                        &snapshot.text,
                        snapshot.offset,
                        &root,
                        allow_local,
                    ) else {
                        return HashSet::new();
                    };
                    snapshot
                        .cells
                        .into_iter()
                        .filter_map(|(p, bytes)| {
                            (bytes.start < range.end && bytes.end > range.start)
                                .then_some((p.line.0, p.column.0))
                        })
                        .collect()
                })
                .await;
            let _ = weak.update(cx, |this, cx| {
                if this.hover_revision == revision {
                    if let Some(task) = this.hover_task.take() {
                        task.detach();
                    }
                    this.hover_cells = cells;
                    cx.notify();
                }
            });
        }));
        cx.notify();
    }

    fn paint(&mut self, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let configured = crate::code_font::family();
        if configured != self.configured_font {
            let (font, cell_width) = terminal_font(window.text_system(), &configured);
            self.font = font;
            self.cell_width = cell_width;
            self.configured_font = configured;
        }
        if self.bounds != bounds {
            self.clear_path_hover();
        }
        self.bounds = bounds;
        let colors = TerminalColors::for_theme(self.resolved_theme(cx));
        let Some(session) = &self.session else {
            return;
        };
        let cols = ((f32::from(bounds.size.width) / self.cell_width) as usize).clamp(2, 500);
        let rows = ((f32::from(bounds.size.height) / CELL_H) as usize).clamp(1, 300);
        session.resize(cols, rows, self.cell_width);

        let term = session.term.lock();
        let content = term.renderable_content();
        let mut glyphs: Vec<(Point<Pixels>, u32, bool, String)> = Vec::new();
        for cell in content.display_iter {
            let row = cell.point.line.0 + content.display_offset as i32;
            if row < 0 || row >= rows as i32 || cell.point.column.0 >= cols {
                continue;
            }
            let origin = point(
                bounds.left() + px(cell.point.column.0 as f32 * self.cell_width),
                bounds.top() + px(row as f32 * CELL_H),
            );
            let selected = content
                .selection
                .is_some_and(|selection| selection.contains(cell.point));
            let (mut fg, mut bg) = (
                resolve_color(cell.fg, colors),
                resolve_color(cell.bg, colors),
            );
            if cell.flags.contains(Flags::INVERSE) {
                std::mem::swap(&mut fg, &mut bg);
            }
            if selected {
                bg = colors.selection;
                fg = colors.foreground;
            }
            if bg != colors.background {
                window.paint_quad(fill(
                    Bounds::new(origin, size(px(self.cell_width), px(CELL_H))),
                    rgb(bg),
                ));
            }
            if self
                .hover_cells
                .contains(&(cell.point.line.0, cell.point.column.0))
            {
                window.paint_quad(fill(
                    Bounds::new(
                        origin + point(px(0.0), px(CELL_H - 2.0)),
                        size(px(self.cell_width), px(1.0)),
                    ),
                    rgb(fg),
                ));
            }
            if cell.flags.intersects(
                Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER | Flags::HIDDEN,
            ) || (cell.c == ' ' && cell.zerowidth().is_none())
            {
                continue;
            }
            let mut text = cell.c.to_string();
            if let Some(chars) = cell.zerowidth() {
                text.extend(chars);
            }
            glyphs.push((origin, fg, cell.flags.contains(Flags::BOLD), text));
        }

        // Paint glyphs in a second pass so wide CJK chars are never clipped by spacer quads.
        for (origin, fg, bold, text) in glyphs {
            let mut font = self.font.clone();
            if bold {
                font.weight = FontWeight::BOLD;
            }
            let run = TextRun {
                len: text.len(),
                font,
                color: rgb_to_hsla(rgb(fg)),
                background_color: None,
                underline: None,
                strikethrough: None,
                letter_spacing: None,
            };
            let line = window
                .text_system()
                .shape_line(text.into(), px(FONT_SIZE), &[run], None);
            let _ = line.paint(origin, px(CELL_H), TextAlign::Left, None, window, cx);
        }

        let cursor = content.cursor.point;
        let row = cursor.line.0 + content.display_offset as i32;
        if row >= 0 && row < rows as i32 && content.mode.contains(TermMode::SHOW_CURSOR) {
            let origin = point(
                bounds.left() + px(cursor.column.0 as f32 * self.cell_width),
                bounds.top() + px(row as f32 * CELL_H),
            );
            if self.focus.is_focused(window) {
                window.paint_quad(fill(
                    Bounds::new(origin, size(px(2.0), px(CELL_H))),
                    rgb(colors.cursor),
                ));
            }
            if !self.preedit.is_empty() {
                let run = TextRun {
                    len: self.preedit.len(),
                    font: self.font.clone(),
                    color: rgb_to_hsla(rgb(colors.cursor)),
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                    letter_spacing: None,
                };
                let line = window.text_system().shape_line(
                    self.preedit.clone().into(),
                    px(FONT_SIZE),
                    &[run],
                    None,
                );
                let _ = line.paint(origin, px(CELL_H), TextAlign::Left, None, window, cx);
            }
        }
    }
}

impl Render for TerminalView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.resolved_theme(cx);
        let colors = TerminalColors::for_theme(theme);
        let context_menu = self.context_menu_view(window, cx);
        let overlay = self
            .overlay_renderer
            .clone()
            .and_then(|render_fn| render_fn(theme, window, cx));
        let selector = self.debug_selector.clone();
        let input = cx.entity();
        let paint = input.clone();
        let focus = self.focus.clone();

        div()
            .id(selector.clone())
            .debug_selector(move || selector.to_string())
            .relative()
            .size_full()
            .min_h_0()
            .p(px(8.0))
            .flex()
            .flex_col()
            .overflow_hidden()
            .bg(rgb(colors.background))
            .when(!self.hover_cells.is_empty(), |el| {
                el.cursor(CursorStyle::PointingHand)
            })
            .key_context(TERMINAL_KEY_CONTEXT)
            .track_focus(&self.focus)
            .on_action(cx.listener(Self::on_paste))
            .on_action(cx.listener(Self::on_copy))
            .on_action(cx.listener(Self::on_copy_or_interrupt))
            .on_action(cx.listener(Self::on_clear))
            .on_key_down(cx.listener(Self::on_key))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &gpui::MouseDownEvent, window, cx| {
                    window.focus(&this.focus, cx);
                    if event.modifiers.shift
                        || event.modifiers.control
                        || event.modifiers.platform
                    {
                        this.reveal_output_path(event.position, cx);
                        cx.stop_propagation();
                        return;
                    }
                    this.clear_path_hover();
                    this.dragging = true;
                    let pt = this.grid_point(event.position);
                    let selection_type = match event.click_count {
                        0 | 1 => SelectionType::Simple,
                        2 => SelectionType::Semantic,
                        _ => SelectionType::Lines,
                    };
                    if let Some(session) = &this.session {
                        session.term.lock().selection =
                            Some(Selection::new(selection_type, pt, Side::Left));
                    }
                    cx.stop_propagation();
                    cx.notify();
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, event: &gpui::MouseDownEvent, window, cx| {
                    window.focus(&this.focus, cx);
                    this.open_context_menu(event.position, window, cx);
                    cx.stop_propagation();
                }),
            )
            .on_mouse_move(cx.listener(|this, event: &gpui::MouseMoveEvent, _, cx| {
                if this.dragging {
                    let pt = this.grid_point(event.position);
                    if let Some(session) = &this.session
                        && let Some(selection) = &mut session.term.lock().selection
                    {
                        selection.update(pt, Side::Right);
                    }
                    cx.notify();
                } else {
                    this.update_path_hover(event.position, cx);
                }
            }))
            .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                if !hovered && this.hover_point.is_some() {
                    this.clear_path_hover();
                    cx.notify();
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, _| this.dragging = false),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _, _, _| this.dragging = false),
            )
            .on_scroll_wheel(cx.listener(|this, event: &gpui::ScrollWheelEvent, _, cx| {
                this.clear_path_hover();
                if let Some(session) = &this.session {
                    let delta = event.delta.pixel_delta(px(CELL_H));
                    session.term.lock().scroll_display(Scroll::Delta(
                        (f32::from(delta.y) / CELL_H).round() as i32,
                    ));
                }
                cx.stop_propagation();
                cx.notify();
            }))
            .when_some(self.error.clone(), |view, error| {
                view.child(div().p_3().text_color(rgb(colors.ansi[1])).child(error))
            })
            .when(self.session.is_none() && self.error.is_none(), |view| {
                view.child(
                    div()
                        .p_3()
                        .text_color(rgb(colors.foreground))
                        .child("正在启动终端…"),
                )
            })
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, _, window, cx| {
                        window.handle_input(
                            &focus,
                            ElementInputHandler::new(bounds, input.clone()),
                            cx,
                        );
                        paint.update(cx, |this, cx| this.paint(bounds, window, cx));
                    },
                )
                .w_full()
                .flex_1()
                .min_h_0(),
            )
            .children(overlay)
            .children(context_menu)
    }
}

impl EntityInputHandler for TerminalView {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        actual: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        *actual = Some(range.clone());
        Some(String::from_utf16_lossy(
            &self
                .preedit
                .encode_utf16()
                .skip(range.start)
                .take(range.len())
                .collect::<Vec<_>>(),
        ))
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        let end = self.preedit.encode_utf16().count();
        Some(UTF16Selection {
            range: end..end,
            reversed: false,
        })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        (!self.preedit.is_empty()).then(|| 0..self.preedit.encode_utf16().count())
    }

    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.preedit.clear();
        cx.notify();
    }

    fn replace_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        text: &str,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.preedit.clear();
        if let Some(session) = &self.session {
            self.command_output = text.contains(['\r', '\n']);
            if self.command_output {
                cx.emit(TerminalViewEvent::Activity);
            }
            session.input(text.as_bytes().to_vec());
        }
        cx.notify();
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        text: &str,
        _: Option<Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.preedit = text.into();
        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        _: Range<usize>,
        bounds: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let caret = self
            .session
            .as_ref()
            .map(|s| s.term.lock().grid().cursor.point)
            .unwrap_or_default();
        Some(Bounds::new(
            point(
                bounds.left() + px(caret.column.0 as f32 * self.cell_width),
                bounds.top() + px(caret.line.0.max(0) as f32 * CELL_H),
            ),
            size(px(self.cell_width), px(CELL_H)),
        ))
    }

    fn character_index_for_point(
        &mut self,
        _: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        Some(0)
    }
}
