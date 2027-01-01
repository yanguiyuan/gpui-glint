//! Thin business wrapper over `gpui_glint::components::{TerminalPanel, TerminalView}`.
//!
//! Adds `glint-agent`-specific shell launch resolution (SSH, Git Bash, PowerShell,
//! Vault env vars), AI natural-language command translation overlay, quick-command
//! context menu items, and repository/action toolbar controls.

use super::*;
use gpui_glint::components::{
    PopupMenuAction, PopupMenuEntry, TerminalContextMenuInfo, TerminalPanel,
};
use std::{collections::HashMap, path::Path};

pub(crate) type TerminalView = gpui_glint::components::TerminalView;
pub(crate) use gpui_glint::components::terminal_output_color as output_color;

/// A resolved terminal output path the host should reveal in its own surfaces.
pub(crate) struct OpenFile {
    pub path: PathBuf,
    pub line: Option<usize>,
}

impl OpenFile {
    pub(crate) fn preview_target(&self, root: &Path) -> Option<crate::file_preview::Target> {
        if self.path.extension().is_some_and(|ext| {
            ["exe", "dmg", "pkg", "app"]
                .iter()
                .any(|candidate| ext.eq_ignore_ascii_case(candidate))
        }) {
            return None;
        }
        Some(crate::file_preview::Target {
            root: Some(root.to_path_buf()),
            path: self.path.to_string_lossy().into_owned(),
            line: self.line,
            end_line: None,
        })
    }
}

pub fn bind_keys(cx: &mut App) {
    gpui_glint::components::bind_terminal_keys(cx);
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Position {
    Bottom,
    #[default]
    Right,
}

pub(super) const TERMINAL_DEFAULT_HEIGHT: f32 = 240.;
pub(super) const TERMINAL_MIN_HEIGHT: f32 = 120.;
pub(super) const TERMINAL_MAX_HEIGHT: f32 = 640.;
const TERMINAL_DIVIDER_HEIGHT: f32 = 5.;

#[derive(Default)]
pub struct State {
    pub open: bool,
    pub bottom: bool,
    pub(super) panels: HashMap<PathBuf, Entity<TerminalPanel>>,
    pub(super) finished: HashMap<PathBuf, Entity<TerminalView>>,
    ai_bars: HashMap<gpui::EntityId, Entity<ai_command::AiCommandBar>>,
    live_tab_ids: std::rc::Rc<std::cell::RefCell<std::collections::HashSet<u64>>>,
    was_bottom_open: bool,
    bottom_closing_until: Option<std::time::Instant>,
    bottom_closing_task: Option<gpui::Task<()>>,
    pub(super) bottom_height: f32,
    pub(super) bottom_resize: Option<(gpui::Pixels, f32)>,
}

impl State {
    pub fn new(position: Position) -> Self {
        Self {
            bottom: position == Position::Bottom,
            bottom_height: TERMINAL_DEFAULT_HEIGHT,
            ..Default::default()
        }
    }

    pub(super) fn bottom_height(&self) -> f32 {
        if self.bottom_height > 0. {
            self.bottom_height
                .clamp(TERMINAL_MIN_HEIGHT, TERMINAL_MAX_HEIGHT)
        } else {
            TERMINAL_DEFAULT_HEIGHT
        }
    }

    pub(super) fn total_tab_count(&self, cx: &App) -> usize {
        self.panels.values().map(|p| p.read(cx).tab_count()).sum()
    }
}

use crate::provider_catalog::TextModel as TranslationModel;

impl AgentWorkspace {
    fn terminal_translation(&self, cx: &App) -> Result<TranslationModel, String> {
        let session = self.history.active;
        let (id, model) = if let Some(agent) = &self.catalog.terminal_external_agent {
            (agent.clone(), Some(self.catalog.terminal_model.clone()))
        } else if self.catalog.terminal_provider.is_some() {
            return Ok(TranslationModel::Builtin(self.catalog.terminal_current()));
        } else if let Some(agent) = self.session_external_agent(session) {
            (agent, self.session_external_model(session))
        } else {
            return self
                .session_model(session, self.provider.clone())
                .map(TranslationModel::Builtin);
        };
        TranslationModel::external(
            &self.external_agent_ui.read(cx).catalog,
            id,
            model,
            self.catalog.terminal_external_agent.is_some(),
        )
    }
}

pub(super) fn attach_agent_hooks(
    terminal: &Entity<TerminalView>,
    root: PathBuf,
    host_weak: gpui::WeakEntity<AgentWorkspace>,
    cx: &mut App,
) {
    let ai_bar = cx.new(|_| ai_command::AiCommandBar::new(terminal.downgrade(), root.clone()));
    let ai_for_init = ai_bar.clone();
    let term_id = terminal.entity_id();
    let host_for_init = host_weak.clone();
    cx.defer(move |cx| {
        let _ = host_for_init.update(cx, |host, _| {
            host.terminal_ui.ai_bars.insert(term_id, ai_for_init);
        });
    });

    let ai_for_key = ai_bar.clone();
    let host_for_key = host_weak.clone();
    let ai_for_overlay = ai_bar.clone();
    let host_for_menu = host_weak.clone();
    let menu_root = root;

    terminal.update(cx, |view, _| {
        view.set_debug_selector("project-terminal-input");
        view.set_key_interceptor(Some(std::rc::Rc::new(move |event, window, cx| {
            let key = &event.keystroke;
            if (key.modifiers.control || key.modifiers.platform)
                && !key.modifiers.shift
                && !key.modifiers.alt
                && key.key == "k"
            {
                let provider = host_for_key
                    .read_with(cx, |host, cx| host.terminal_translation(cx))
                    .unwrap_or_else(|_| Err("无法读取当前模型配置".into()));
                ai_for_key.update(cx, |bar, cx| bar.trigger(provider, window, cx));
                return true;
            }
            ai_for_key.update(cx, |bar, cx| bar.handle_key(event, window, cx))
        })));
        view.set_overlay_renderer(Some(std::rc::Rc::new(move |theme, _, cx| {
            ai_for_overlay.update(cx, |bar, cx| bar.render_overlay(theme, cx))
        })));
        view.set_context_menu_builder(Some(std::rc::Rc::new(
            move |info: &TerminalContextMenuInfo, term_entity: Entity<TerminalView>, cx: &App| {
                let mut entries: Vec<PopupMenuEntry> = Vec::new();
                if let Some(text) = &info.selected_text {
                    let send_text = text.clone();
                    let host = host_for_menu.clone();
                    let project = menu_root.clone();
                    entries.push(
                        PopupMenuAction::new("terminal-ctx-send-to-chat", "发送到对话", move |_, cx| {
                            let _ = host.update(cx, |this, cx| {
                                this.send_context_to_chat_for(
                                    Some(&project),
                                    "终端输出.txt".into(),
                                    send_text.clone(),
                                    cx,
                                );
                            });
                        })
                        .into(),
                    );
                }

                let ai_label = if cfg!(target_os = "macos") {
                    "AI 转换为命令"
                } else {
                    "AI 转换为命令 (Ctrl+K)"
                };
                let ai_bar_entity = ai_bar.clone();
                let host_ai = host_for_menu.clone();
                let mut ai_action =
                    PopupMenuAction::new("terminal-ctx-ai-translate", ai_label, move |window, cx| {
                        let provider = host_ai
                            .read_with(cx, |host, cx| host.terminal_translation(cx))
                            .unwrap_or_else(|_| Err("无法读取当前模型配置".into()));
                        ai_bar_entity.update(cx, |bar, cx| bar.trigger(provider, window, cx));
                    });
                if cfg!(target_os = "macos") {
                    ai_action = ai_action.command_key('k');
                }
                entries.push(ai_action.into());

                let saved = host_for_menu
                    .read_with(cx, |host, _| host.quick_commands_for_project(&menu_root))
                    .unwrap_or_default();
                entries.push(PopupMenuEntry::Separator);
                entries.push(PopupMenuEntry::Heading("快捷指令".into()));
                for (idx, (name, command)) in saved.into_iter().take(12).enumerate() {
                    let target = term_entity.clone();
                    let run_cmd = command.clone();
                    entries.push(
                        PopupMenuAction::new(
                            format!("terminal-ctx-quick-run-{idx}"),
                            name,
                            move |_, cx| {
                                target.update(cx, |view, cx| view.run_command(&run_cmd, cx));
                            },
                        )
                        .detail(command)
                        .into(),
                    );
                }
                let single_line = info
                    .selected_text
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty() && !s.contains(['\0', '\n', '\r']))
                    .map(str::to_owned);
                let save_label = if single_line.is_some() {
                    "保存为快捷指令…"
                } else {
                    "新建快捷指令…"
                };
                let prefill = single_line.unwrap_or_default();
                let action_root = menu_root.clone();
                let host_edit = host_for_menu.clone();
                entries.push(
                    PopupMenuAction::new("terminal-ctx-quick-save", save_label, move |window, cx| {
                        let handle = window.window_handle();
                        let root = action_root.clone();
                        let prefill = prefill.clone();
                        let host = host_edit.clone();
                        cx.defer(move |cx| {
                            let _ = cx.update_window(handle, |_, window, cx| {
                                let _ = host.update(cx, |this, cx| {
                                    this.edit_project_action_with_command(
                                        root, prefill, window, cx,
                                    );
                                });
                            });
                        });
                    })
                    .into(),
                );
                entries
            },
        )));
    });
}

pub(crate) fn create_agent_terminal(
    root: PathBuf,
    command: Option<String>,
    host_weak: gpui::WeakEntity<AgentWorkspace>,
    cx: &mut App,
) -> Entity<TerminalView> {
    let token = command
        .as_ref()
        .map(|_| format!("glint-action-{}", uuid::Uuid::new_v4()));
    let launch = session::resolve_launch_config(&root, command.as_deref(), token.as_deref());
    let terminal = cx.new(|cx| match launch {
        Ok(cfg) => TerminalView::with_config(cfg, cx),
        Err(err) => TerminalView::with_startup_error(root.clone(), err, cx),
    });
    attach_agent_hooks(&terminal, root, host_weak, cx);
    terminal
}

mod ai_command;
mod session;
mod workspace;

#[cfg(test)]
mod tests;
