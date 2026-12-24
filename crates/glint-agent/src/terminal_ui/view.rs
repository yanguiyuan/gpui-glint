use super::*;

pub(super) struct TerminalContextMenu {
    window_id: gpui::WindowId,
    position: gpui::Point<gpui::Pixels>,
    resolved: Option<OutputLink>,
    selected: Option<String>,
    saved: Vec<(String, String)>,
}

pub(crate) struct TerminalView {
    pub(super) root: PathBuf,
    pub(super) font: gpui::Font,
    pub(super) configured_font: SharedString,
    pub(super) cell_width: f32,
    pub(super) theme: ThemePreset,
    pub(super) session: Option<Session>,
    pub(super) focus: FocusHandle,
    pub(super) _task: Option<Task<()>>,
    pub(super) error: Option<String>,
    pub(super) preedit: String,
    pub(super) bounds: gpui::Bounds<gpui::Pixels>,
    pub(super) dragging: bool,
    pub(super) exit_notified: bool,
    pub(super) stop_requested: bool,
    pub(super) command_output: bool,
    pub(super) hover_point: Option<TermPoint>,
    pub(super) hover_cells: HashSet<(i32, usize)>,
    pub(super) hover_revision: u64,
    pub(super) hover_task: Option<Task<()>>,
    pub(super) owner: Option<gpui::WeakEntity<AgentWorkspace>>,
    pub(super) context_menu: Option<TerminalContextMenu>,
    pub(super) ai_command: Option<AiCommandState>,
    pub(super) ai_command_revision: u64,
    pub(super) ai_command_task: Option<Task<()>>,
}
impl TerminalView {
    pub(super) fn new(root: PathBuf, theme: ThemePreset, cx: &mut Context<Self>) -> Self {
        Self::new_with_command(root, theme, None, cx)
    }
    pub(crate) fn new_action(
        root: PathBuf,
        command: String,
        theme: ThemePreset,
        cx: &mut Context<Self>,
    ) -> Self {
        Self::new_with_command(root, theme, Some(command), cx)
    }
    pub(super) fn new_with_command(
        root: PathBuf,
        theme: ThemePreset,
        command: Option<String>,
        cx: &mut Context<Self>,
    ) -> Self {
        let configured_font = gpui_glint::code_font::family();
        let (font, cell_width) = terminal_font(cx.text_system(), &configured_font);
        let command_output = command.is_some();
        let session_root = root.clone();
        let start = cx
            .background_executor()
            .spawn(async move { Session::start_command(&root, theme, command.as_deref()) });
        let task = cx.spawn(async move |weak, cx| {
            let receiver = match start.await {
                Ok((session, receiver)) => {
                    if weak
                        .update(cx, |this, cx| {
                            *session.listener.colors.lock().unwrap() =
                                TerminalColors::for_theme(this.theme);
                            if this.stop_requested {
                                let _ = session.sender.send(Msg::Shutdown);
                            }
                            this.session = Some(session);
                            cx.emit(StatusChanged);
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
                        cx.emit(StatusChanged);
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
                            cx.emit(WorkspaceActivity);
                        }
                        if !this.exit_notified
                            && this
                                .session
                                .as_ref()
                                .is_some_and(|s| s.listener.exited.load(Ordering::Acquire))
                        {
                            this.exit_notified = true;
                            cx.emit(StatusChanged);
                        }
                        cx.notify();
                    })
                    .is_err()
                {
                    break;
                }
            }
        });
        Self {
            root: session_root,
            font,
            configured_font,
            cell_width,
            theme,
            session: None,
            focus: cx.focus_handle(),
            _task: Some(task),
            error: None,
            preedit: String::new(),
            bounds: Default::default(),
            dragging: false,
            exit_notified: false,
            stop_requested: false,
            command_output,
            hover_point: None,
            hover_cells: HashSet::new(),
            hover_revision: 0,
            hover_task: None,
            owner: None,
            context_menu: None,
            ai_command: None,
            ai_command_revision: 0,
            ai_command_task: None,
        }
    }
    pub(crate) fn set_owner(&mut self, owner: gpui::WeakEntity<AgentWorkspace>) {
        self.owner = Some(owner);
    }
    pub(super) fn run_command(&mut self, command: &str, cx: &mut Context<Self>) {
        let Some(session) = &self.session else {
            return;
        };
        let command = command.trim();
        if command.is_empty() {
            return;
        }
        self.command_output = true;
        cx.emit(WorkspaceActivity);
        session.input(format!("{command}\r").into_bytes());
        cx.notify();
    }
    pub(crate) fn busy(&self) -> bool {
        self.error.is_none()
            && !self
                .session
                .as_ref()
                .is_some_and(|s| s.listener.exited.load(Ordering::Acquire))
    }
    pub(crate) fn completed_successfully(&self) -> bool {
        self.error.is_none()
            && !self.stop_requested
            && self.session.as_ref().is_some_and(|session| {
                session.listener.exited.load(Ordering::Acquire)
                    && *session.listener.exit_code.lock().unwrap() == Some(0)
            })
    }
    pub(crate) fn background_task_state(&self) -> gpui_glint::components::BackgroundTaskState {
        use gpui_glint::components::BackgroundTaskState as State;
        if self.busy() {
            State::Running
        } else if self.stop_requested {
            State::Cancelled
        } else if self.completed_successfully() {
            State::Completed
        } else if self.error.is_some()
            || self.session.as_ref().is_some_and(|s| {
                s.listener
                    .exit_code
                    .lock()
                    .unwrap()
                    .is_some_and(|code| code != 0)
            })
        {
            State::Failed
        } else {
            State::Finished
        }
    }
    pub(crate) fn status(&self) -> String {
        if self.error.is_some() {
            return "启动失败".into();
        }
        if let Some(session) = &self.session {
            if session.listener.exited.load(Ordering::Acquire) {
                if self.stop_requested {
                    return "已停止".into();
                }
                return session
                    .listener
                    .exit_code
                    .lock()
                    .unwrap()
                    .map(|code| {
                        format!(
                            "{} · 退出码 {code}",
                            if code == 0 {
                                "已完成"
                            } else {
                                "运行失败"
                            }
                        )
                    })
                    .unwrap_or_else(|| "已退出".into());
            }
        }
        if self.stop_requested {
            "正在停止…".into()
        } else {
            "运行中…".into()
        }
    }
    pub(crate) fn stop(&mut self, cx: &mut Context<Self>) {
        self.stop_requested = true;
        if let Some(session) = &self.session {
            let _ = session.sender.send(Msg::Shutdown);
        }
        cx.notify();
    }
    pub(crate) fn copy_output(&self, cx: &mut App) {
        if let Some(session) = &self.session {
            let term = session.term.lock();
            let text = term.bounds_to_string(
                TermPoint::new(term.topmost_line(), Column(0)),
                TermPoint::new(term.bottommost_line(), Column(term.columns() - 1)),
            );
            cx.write_to_clipboard(gpui::ClipboardItem::new_string(text));
        }
    }
    pub(crate) fn set_theme(&mut self, theme: ThemePreset, cx: &mut Context<Self>) {
        if self.theme != theme {
            self.theme = theme;
            if let Some(session) = &self.session {
                *session.listener.colors.lock().unwrap() = TerminalColors::for_theme(theme);
            }
            cx.notify();
        }
    }
    pub(super) fn paste(&mut self, _: &Paste, _: &mut Window, cx: &mut Context<Self>) {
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
                cx.emit(WorkspaceActivity);
            }
            session.input(if bracketed {
                format!("\x1b[200~{text}\x1b[201~").into_bytes()
            } else {
                text.replace('\n', "\r").into_bytes()
            });
            cx.notify();
        }
    }
    pub(super) fn copy(&mut self, _: &Copy, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = self
            .session
            .as_ref()
            .and_then(|s| s.term.lock().selection_to_string())
        {
            cx.write_to_clipboard(gpui::ClipboardItem::new_string(text));
        }
    }
    pub(super) fn copy_or_interrupt(&mut self, _: &CopyOrInterrupt, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(session) = &self.session {
            let selected = session
                .term
                .lock()
                .selection_to_string()
                .filter(|text| !text.is_empty());
            if let Some(text) = selected {
                cx.write_to_clipboard(gpui::ClipboardItem::new_string(text));
            } else {
                self.command_output = true;
                cx.emit(WorkspaceActivity);
                session.input(vec![3]);
            }
        }
    }
    pub(super) fn dismiss_ai_command(&mut self, cx: &mut Context<Self>) {
        if self.ai_command.is_none() && self.ai_command_task.is_none() {
            return;
        }
        self.ai_command_revision = self.ai_command_revision.wrapping_add(1);
        self.ai_command_task = None;
        self.ai_command = None;
        cx.notify();
    }

    pub(super) fn accept_ai_command(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let command = match &self.ai_command {
            Some(AiCommandState::Ready { command, .. }) => command.clone(),
            _ => return,
        };
        self.dismiss_ai_command(cx);
        self.preedit.clear();
        if let Some(session) = &self.session {
            self.command_output = false;
            let bytes = replacement_input_bytes(&session.label, &command);
            session.input(bytes);
        }
        window.focus(&self.focus, cx);
        cx.notify();
    }

    pub(super) fn ai_translate(
        &mut self,
        _: &AiTranslate,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.trigger_ai_translate(window, cx);
    }

    pub(super) fn trigger_ai_translate(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        let Some(session) = &self.session else {
            self.ai_command = Some(AiCommandState::Error {
                message: "终端尚未就绪，请稍后再试".into(),
            });
            cx.notify();
            return;
        };
        let snapshot = {
            let term = session.term.lock();
            capture_terminal_prompt(&term, &self.preedit)
        };
        if snapshot.input.is_empty() {
            self.ai_command_revision = self.ai_command_revision.wrapping_add(1);
            self.ai_command_task = None;
            self.ai_command = Some(AiCommandState::Error {
                message: "请先在终端输入自然语言需求，再按 Ctrl+K 转换".into(),
            });
            cx.notify();
            return;
        }
        let Some(config) = self.owner.as_ref().and_then(|owner| {
            owner
                .read_with(cx, |host, _| host.catalog.terminal_current())
                .ok()
        }) else {
            self.ai_command = Some(AiCommandState::Error {
                message: "无法读取当前 AI 供应商配置".into(),
            });
            cx.notify();
            return;
        };
        if !config.enabled {
            self.ai_command = Some(AiCommandState::Error {
                message: "请先在设置中启用 AI 供应商".into(),
            });
            cx.notify();
            return;
        }
        let key = match config.key() {
            Ok(key) => key,
            Err(err) => {
                self.ai_command = Some(AiCommandState::Error {
                    message: format!("AI 供应商未配置密钥：{err}"),
                });
                cx.notify();
                return;
            }
        };

        self.ai_command_revision = self.ai_command_revision.wrapping_add(1);
        let revision = self.ai_command_revision;
        let query = snapshot.input.clone();
        self.ai_command = Some(AiCommandState::Loading {
            query: query.clone(),
        });

        let shell = session.label.clone();
        let root = self.root.clone();
        let messages = build_translation_messages(&shell, &root, &snapshot);
        let work = cx.background_executor().spawn(async move {
            let request =
                provider::Request::start(config, key, messages, provider::Thinking::Default)?;
            let completion = request.response().await?;
            sanitize_command_response(&completion.text)
                .ok_or_else(|| "AI 未返回可用命令，请换种描述重试".to_owned())
        });
        self.ai_command_task = Some(cx.spawn(async move |weak, cx| {
            let result = work.await;
            let _ = weak.update(cx, |this, cx| {
                if this.ai_command_revision != revision {
                    return;
                }
                if let Some(task) = this.ai_command_task.take() {
                    task.detach();
                }
                this.ai_command = Some(match result {
                    Ok(command) => AiCommandState::Ready { query, command },
                    Err(message) => AiCommandState::Error { message },
                });
                cx.notify();
            });
        }));
        cx.notify();
    }

    pub(super) fn key(&mut self, event: &gpui::KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.context_menu.is_some() && event.keystroke.key == "escape" {
            self.context_menu = None;
            cx.stop_propagation();
            cx.notify();
            return;
        }
        let key = &event.keystroke;
        if (key.modifiers.control || key.modifiers.platform)
            && !key.modifiers.shift
            && !key.modifiers.alt
            && key.key == "k"
        {
            self.trigger_ai_translate(window, cx);
            cx.stop_propagation();
            return;
        }
        if let Some(state) = &self.ai_command {
            if key.key == "escape" {
                self.dismiss_ai_command(cx);
                cx.stop_propagation();
                return;
            }
            if matches!(state, AiCommandState::Ready { .. })
                && key.key == "tab"
                && !key.modifiers.control
                && !key.modifiers.alt
                && !key.modifiers.platform
                && !key.modifiers.shift
            {
                self.accept_ai_command(window, cx);
                cx.stop_propagation();
                return;
            }
            if !matches!(state, AiCommandState::Loading { .. }) {
                self.dismiss_ai_command(cx);
            }
        }
        if !self.preedit.is_empty() {
            cx.propagate();
            return;
        }
        self.command_output = key.key == "enter";
        if self.command_output {
            cx.emit(WorkspaceActivity);
        }
        if (key.modifiers.platform || key.modifiers.control) && key.key == "v" {
            self.paste(&Paste, window, cx);
            cx.stop_propagation();
            return;
        }
        if (key.modifiers.platform || key.modifiers.control && key.modifiers.shift)
            && key.key == "c"
        {
            self.copy(&Copy, window, cx);
            cx.stop_propagation();
            return;
        }
        if key.modifiers.control && !key.modifiers.shift && !key.modifiers.alt && key.key == "c" {
            self.copy_or_interrupt(&CopyOrInterrupt, window, cx);
            cx.stop_propagation();
            return;
        }
        let application = self
            .session
            .as_ref()
            .is_some_and(|session| session.term.lock().mode().contains(TermMode::APP_CURSOR));
        let bytes = key_bytes(
            &key.key,
            key.modifiers.control,
            key.modifiers.alt,
            key.modifiers.shift,
            application,
        );
        if let Some(bytes) = bytes {
            if let Some(session) = &self.session {
                session.input(bytes);
            }
            cx.stop_propagation();
            cx.notify();
        } else {
            cx.propagate();
        }
    }
    pub(super) fn grid_point(&self, position: gpui::Point<gpui::Pixels>) -> TermPoint {
        let offset = self
            .session
            .as_ref()
            .map_or(0, |s| s.term.lock().grid().display_offset());
        let columns = (f32::from(self.bounds.size.width) / self.cell_width).max(2.) as usize;
        let rows = (f32::from(self.bounds.size.height) / CELL_H).max(1.) as usize;
        let col = ((f32::from(position.x - self.bounds.left()) / self.cell_width).max(0.) as usize)
            .min(columns - 1);
        let row =
            ((f32::from(position.y - self.bounds.top()) / CELL_H).max(0.) as usize).min(rows - 1);
        TermPoint::new(Line(row as i32 - offset as i32), Column(col))
    }

    pub(super) fn reveal_output_path(&mut self, position: gpui::Point<gpui::Pixels>, cx: &mut Context<Self>) {
        self.dragging = false;
        let Some(session) = &self.session else {
            return;
        };
        if !self.bounds.contains(&position) {
            return;
        }
        let point = self.grid_point(position);
        let (text, offset) = terminal_logical_line(&session.term.lock(), point);
        let root = self.root.clone();
        let work = cx
            .background_executor()
            .spawn(async move { resolve_output_target(&text, offset, &root) });
        cx.spawn(async move |weak, cx| {
            if let Some((link, _)) = work.await {
                match link {
                    OutputLink::Url(url) => {
                        let _ = cx.update(|cx| cx.open_url(&url));
                    }
                    OutputLink::File { path, line } => {
                        // The host owns the editor surfaces, so the terminal only
                        // reports what it resolved instead of revealing it directly.
                        let _ = weak.update(cx, |_, cx| cx.emit(OpenFile { path, line }));
                    }
                }
            }
        })
        .detach();
    }

    pub(super) fn build_context_menu_entries(
        weak: gpui::WeakEntity<Self>,
        root: &Path,
        owner: Option<gpui::WeakEntity<AgentWorkspace>>,
        resolved: Option<OutputLink>,
        selected: Option<String>,
        saved: Vec<(String, String)>,
    ) -> Vec<gpui_glint::components::PopupMenuEntry> {
        use gpui_glint::components::{PopupMenuAction, PopupMenuEntry};
        let mut items: Vec<PopupMenuEntry> = Vec::new();
        let close = |entity: &gpui::WeakEntity<Self>, cx: &mut App| {
            let _ = entity.update(cx, |this, cx| {
                this.context_menu = None;
                cx.notify();
            });
        };
        if let Some(OutputLink::Url(url)) = resolved {
            let open_url = url.clone();
            let entity = weak.clone();
            items.push(
                PopupMenuAction::new("terminal-ctx-open-url", "在浏览器中打开", move |_, cx| {
                    close(&entity, cx);
                    cx.open_url(&open_url);
                })
                .into(),
            );
            let copy_url = url;
            let entity = weak.clone();
            items.push(
                PopupMenuAction::new("terminal-ctx-copy-url", "复制链接", move |_, cx| {
                    close(&entity, cx);
                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(copy_url.clone()));
                })
                .into(),
            );
        } else if let Some(OutputLink::File { path, line }) = resolved {
            let reveal_path = path.clone();
            let reveal_label = if cfg!(target_os = "macos") {
                "在访达中显示"
            } else if cfg!(target_os = "windows") {
                "在文件资源管理器中显示"
            } else {
                "在文件管理器中显示"
            };
            let entity = weak.clone();
            items.push(
                PopupMenuAction::new("terminal-ctx-reveal", reveal_label, move |_, cx| {
                    close(&entity, cx);
                    cx.reveal_path(&reveal_path);
                })
                .into(),
            );
            let open_file = OpenFile {
                path: path.clone(),
                line,
            };
            if open_file.preview_target(root).is_some() {
                let emit_path = path.clone();
                let entity = weak.clone();
                items.push(
                    PopupMenuAction::new("terminal-ctx-open", "在编辑器中打开", move |_, cx| {
                        let _ = entity.update(cx, |this, cx| {
                            this.context_menu = None;
                            cx.emit(OpenFile {
                                path: emit_path.clone(),
                                line,
                            });
                            cx.notify();
                        });
                    })
                    .into(),
                );
            }
            let copy_path = path.to_string_lossy().into_owned();
            let entity = weak.clone();
            items.push(
                PopupMenuAction::new("terminal-ctx-copy-path", "复制路径", move |_, cx| {
                    close(&entity, cx);
                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(copy_path.clone()));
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
                PopupMenuAction::new("terminal-ctx-copy", "复制", move |_, cx| {
                    close(&entity, cx);
                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(copy_text.clone()));
                })
                .into(),
            );
            let send_text = text.clone();
            let entity = weak.clone();
            items.push(
                PopupMenuAction::new("terminal-ctx-send-to-chat", "发送到对话", move |_, cx| {
                    let _ = entity.update(cx, |this, cx| {
                        this.context_menu = None;
                        cx.emit(SendToChat {
                            label: "终端输出.txt".into(),
                            content: send_text.clone(),
                        });
                        cx.notify();
                    });
                })
                .into(),
            );
        }
        if !items.is_empty() {
            items.push(PopupMenuEntry::Separator);
        }
        let entity = weak.clone();
        let ai_label = if cfg!(target_os = "macos") {
            "AI 转换为命令"
        } else {
            "AI 转换为命令 (Ctrl+K)"
        };
        let mut ai_action =
            PopupMenuAction::new("terminal-ctx-ai-translate", ai_label, move |window, cx| {
                let _ = entity.update(cx, |this, cx| {
                    this.context_menu = None;
                    this.trigger_ai_translate(window, cx);
                    cx.notify();
                });
            });
        if cfg!(target_os = "macos") {
            ai_action = ai_action.command_key('k');
        }
        items.push(ai_action.into());
        let entity = weak.clone();
        items.push(
            PopupMenuAction::new("terminal-ctx-paste", "粘贴", move |window, cx| {
                let _ = entity.update(cx, |this, cx| {
                    this.context_menu = None;
                    this.paste(&Paste, window, cx);
                    cx.notify();
                });
            })
            .into(),
        );
        if let Some(owner) = owner {
            items.push(PopupMenuEntry::Separator);
            items.push(PopupMenuEntry::Heading("快捷指令".into()));
            for (idx, (name, command)) in saved.into_iter().take(12).enumerate() {
                let entity = weak.clone();
                let run_cmd = command.clone();
                items.push(
                    PopupMenuAction::new(
                        format!("terminal-ctx-quick-run-{idx}"),
                        name,
                        move |_, cx| {
                            let _ = entity.update(cx, |this, cx| {
                                this.context_menu = None;
                                this.run_command(&run_cmd, cx);
                                cx.notify();
                            });
                        },
                    )
                    .detail(command)
                    .into(),
                );
            }
            let single_line = selected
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
            let action_root = root.to_path_buf();
            let entity = weak.clone();
            items.push(
                PopupMenuAction::new("terminal-ctx-quick-save", save_label, move |window, cx| {
                    close(&entity, cx);
                    let _ = owner.update(cx, |host, cx| {
                        host.edit_project_action_with_command(
                            action_root.clone(),
                            prefill.clone(),
                            window,
                            cx,
                        );
                    });
                })
                .into(),
            );
        }
        items
    }

    pub(super) fn open_context_menu(
        &mut self,
        position: gpui::Point<gpui::Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use gpui_glint::components::open_context_popup;
        let Some(session) = &self.session else {
            return;
        };
        self.context_menu = None;
        // Compute grid_point before locking session.term because grid_point locks it too.
        let point = self
            .bounds
            .contains(&position)
            .then(|| self.grid_point(position));
        let (line_snapshot, selected) = {
            let term = session.term.lock();
            let line_snapshot = point.map(|point| terminal_logical_line(&term, point));
            let selected = term.selection_to_string().filter(|s| !s.is_empty());
            (line_snapshot, selected)
        };
        let root = self.root.clone();
        let owner = self.owner.clone();
        let saved = owner
            .as_ref()
            .and_then(|owner| {
                owner
                    .read_with(cx, |host, _| host.quick_commands_for_project(&root))
                    .ok()
            })
            .unwrap_or_default();
        let handle = window.window_handle();
        let resolve_root = root.clone();
        let work = cx.background_executor().spawn(async move {
            line_snapshot
                .and_then(|(text, offset)| resolve_output_target(&text, offset, &resolve_root))
        });
        cx.spawn(async move |weak, cx| {
            let resolved = work.await.map(|(link, _)| link);
            let _ = cx.update_window(handle, |_, window, cx| {
                let items = Self::build_context_menu_entries(
                    weak.clone(),
                    &root,
                    owner.clone(),
                    resolved.clone(),
                    selected.clone(),
                    saved.clone(),
                );
                if !open_context_popup(items, position, window, cx) {
                    let window_id = window.window_handle().window_id();
                    let _ = weak.update(cx, |this, cx| {
                        this.context_menu = Some(TerminalContextMenu {
                            window_id,
                            position,
                            resolved,
                            selected,
                            saved,
                        });
                        cx.notify();
                    });
                }
            });
        })
        .detach();
    }

    pub(super) fn context_menu_view(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<gpui::AnyElement> {
        let state = self.context_menu.as_ref()?;
        if state.window_id != window.window_handle().window_id() {
            return None;
        }
        let items = Self::build_context_menu_entries(
            cx.weak_entity(),
            &self.root,
            self.owner.clone(),
            state.resolved.clone(),
            state.selected.clone(),
            state.saved.clone(),
        );
        let menu = gpui_glint::components::context_menu_surface_with_preferences(
            "terminal-context-menu",
            self.theme,
            240.,
            cx,
        )
        .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_scroll_wheel(|_, _, cx| cx.stop_propagation())
        .on_mouse_down_out(cx.listener(|this, _, _, cx| {
            this.context_menu = None;
            cx.notify();
        }))
        .children(items.into_iter().map(|entry| entry.render(self.theme)));
        Some(
            gpui::deferred(
                gpui::anchored()
                    .position(state.position)
                    .snap_to_window_with_margin(px(8.))
                    .child(menu),
            )
            .with_priority(80)
            .into_any_element(),
        )
    }

    pub(super) fn clear_path_hover(&mut self) {
        self.hover_revision = self.hover_revision.wrapping_add(1);
        self.hover_task = None;
        self.hover_point = None;
        self.hover_cells.clear();
    }

    pub(super) fn update_path_hover(&mut self, position: gpui::Point<gpui::Pixels>, cx: &mut Context<Self>) {
        if !self.bounds.contains(&position) {
            if self.hover_point.is_some() {
                self.clear_path_hover();
                cx.notify();
            }
            return;
        }
        let point = self.grid_point(position);
        if self.hover_point == Some(point)
            || self.hover_cells.contains(&(point.line.0, point.column.0))
        {
            return;
        }
        self.clear_path_hover();
        self.hover_point = Some(point);
        let Some(session) = &self.session else {
            return;
        };
        let snapshot = terminal_line_snapshot(&session.term.lock(), point);
        let root = self.root.clone();
        let revision = self.hover_revision;
        self.hover_task = Some(cx.spawn(async move |weak, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(60))
                .await;
            let cells = cx
                .background_executor()
                .spawn(async move {
                    let Some((_, range)) =
                        resolve_output_target(&snapshot.text, snapshot.offset, &root)
                    else {
                        return HashSet::new();
                    };
                    snapshot
                        .cells
                        .into_iter()
                        .filter_map(|(point, bytes)| {
                            (bytes.start < range.end && bytes.end > range.start)
                                .then_some((point.line.0, point.column.0))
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
    pub(super) fn paint(
        &mut self,
        bounds: gpui::Bounds<gpui::Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let configured = gpui_glint::code_font::family();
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
        let colors = TerminalColors::for_theme(self.theme);
        let Some(session) = &self.session else {
            return;
        };
        let cols = ((f32::from(bounds.size.width) / self.cell_width) as usize).clamp(2, 500);
        let rows = ((f32::from(bounds.size.height) / CELL_H) as usize).clamp(1, 300);
        session.resize(cols, rows, self.cell_width);
        let term = session.term.lock();
        let content = term.renderable_content();
        let mut glyphs: Vec<(gpui::Point<gpui::Pixels>, u32, bool, String)> = Vec::new();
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
            let (mut fg, mut bg) = (color(cell.fg, colors), color(cell.bg, colors));
            if cell.flags.contains(Flags::INVERSE) {
                std::mem::swap(&mut fg, &mut bg);
            }
            if selected {
                bg = colors.selection;
                fg = colors.foreground;
            }
            if bg != colors.background {
                window.paint_quad(gpui::fill(
                    gpui::Bounds::new(origin, size(px(self.cell_width), px(CELL_H))),
                    rgb(bg),
                ));
            }
            if self
                .hover_cells
                .contains(&(cell.point.line.0, cell.point.column.0))
            {
                window.paint_quad(gpui::fill(
                    gpui::Bounds::new(
                        origin + point(px(0.), px(CELL_H - 2.)),
                        size(px(self.cell_width), px(1.)),
                    ),
                    rgb(fg),
                ));
            }
            if cell.flags.intersects(
                Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER | Flags::HIDDEN,
            ) || cell.c == ' ' && cell.zerowidth().is_none()
            {
                continue;
            }
            let mut text = cell.c.to_string();
            if let Some(chars) = cell.zerowidth() {
                text.extend(chars);
            }
            glyphs.push((origin, fg, cell.flags.contains(Flags::BOLD), text));
        }
        // Paint glyphs in a second pass so background quads on WIDE_CHAR_SPACER
        // cells (such as selection highlights) never clip the right half of CJK glyphs.
        for (origin, fg, bold, text) in glyphs {
            let mut font = self.font.clone();
            if bold {
                font.weight = FontWeight::BOLD;
            }
            let run = TextRun {
                len: text.len(),
                font,
                color: gpui::rgb_to_hsla(rgb(fg)),
                background_color: None,
                underline: None,
                strikethrough: None,
                letter_spacing: None,
            };
            let line = window
                .text_system()
                .shape_line(text.into(), px(FONT_SIZE), &[run], None);
            let _ = line.paint(origin, px(CELL_H), gpui::TextAlign::Left, None, window, cx);
        }
        let cursor = content.cursor.point;
        let row = cursor.line.0 + content.display_offset as i32;
        if row >= 0 && row < rows as i32 && content.mode.contains(TermMode::SHOW_CURSOR) {
            let origin = point(
                bounds.left() + px(cursor.column.0 as f32 * self.cell_width),
                bounds.top() + px(row as f32 * CELL_H),
            );
            if self.focus.is_focused(window) {
                window.paint_quad(gpui::fill(
                    gpui::Bounds::new(origin, size(px(2.), px(CELL_H))),
                    rgb(colors.cursor),
                ));
            }
            if !self.preedit.is_empty() {
                let run = TextRun {
                    len: self.preedit.len(),
                    font: self.font.clone(),
                    color: gpui::rgb_to_hsla(rgb(colors.cursor)),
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
                let _ = line.paint(origin, px(CELL_H), gpui::TextAlign::Left, None, window, cx);
            }
        }
    }
}

pub(super) fn key_bytes(
    key: &str,
    control: bool,
    alt: bool,
    shift: bool,
    application: bool,
) -> Option<Vec<u8>> {
    let sequence = match key {
        "enter" => "\r",
        "backspace" => {
            if alt {
                "\x1b\x7f"
            } else {
                "\x7f"
            }
        }
        "escape" => "\x1b",
        "tab" => {
            if shift {
                "\x1b[Z"
            } else {
                "\t"
            }
        }
        "up" => {
            if application {
                "\x1bOA"
            } else {
                "\x1b[A"
            }
        }
        "down" => {
            if application {
                "\x1bOB"
            } else {
                "\x1b[B"
            }
        }
        "right" => {
            if application {
                "\x1bOC"
            } else {
                "\x1b[C"
            }
        }
        "left" => {
            if application {
                "\x1bOD"
            } else {
                "\x1b[D"
            }
        }
        "home" => "\x1b[H",
        "end" => "\x1b[F",
        "delete" => "\x1b[3~",
        "pageup" => "\x1b[5~",
        "pagedown" => "\x1b[6~",
        _ if control && key.len() == 1 && key.as_bytes()[0].is_ascii_alphabetic() => {
            return Some(vec![key.as_bytes()[0].to_ascii_lowercase() - b'a' + 1]);
        }
        "space" if control => return Some(vec![0]),
        _ if alt && key.chars().count() == 1 => return Some(format!("\x1b{key}").into_bytes()),
        _ => return None,
    };
    Some(sequence.as_bytes().to_vec())
}

impl Focusable for TerminalView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}