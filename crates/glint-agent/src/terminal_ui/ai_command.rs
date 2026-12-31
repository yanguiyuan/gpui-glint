//! Business-specific AI natural-language-to-command overlay attached to
//! `gpui_glint::components::TerminalView` via its key-interceptor and overlay hooks.

use super::*;
use gpui_glint::components::TerminalLineContext;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum AiCommandState {
    Loading { query: String },
    Ready { query: String, command: String },
    Error { message: String },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct TerminalPromptSnapshot {
    pub(super) input: String,
    pub(super) context_lines: Vec<String>,
}

pub(super) fn snapshot_from_line_context(ctx: &TerminalLineContext) -> TerminalPromptSnapshot {
    TerminalPromptSnapshot {
        input: extract_prompt_input(&ctx.current_line, &ctx.preedit),
        context_lines: ctx.preceding_lines.clone(),
    }
}

/// Strip the shell prompt prefix from the current logical terminal line and
/// return the unexecuted user input (including any uncommitted IME preedit).
pub(super) fn extract_prompt_input(line: &str, preedit: &str) -> String {
    let trimmed_end = line.trim_end();
    let keep_space = !preedit.is_empty() && line.len() > trimmed_end.len();
    let mut combined =
        String::with_capacity(trimmed_end.len() + usize::from(keep_space) + preedit.len());
    combined.push_str(trimmed_end);
    if keep_space {
        combined.push(' ');
    }
    combined.push_str(preedit);
    let text = combined.trim_start();
    if text.is_empty() {
        return String::new();
    }

    // 1. PowerShell prompt: `PS C:\path> ...` or `PS /path> ...`
    if let Some(rest) = text.strip_prefix("PS ")
        && let Some(pos) = rest.find('>')
    {
        return rest[pos + 1..].trim().to_owned();
    }

    // 2. Windows CMD prompt: `C:\path>...`
    let bytes = text.as_bytes();
    if bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && (bytes[2] == b'\\' || bytes[2] == b'/')
        && let Some(pos) = text.find('>')
    {
        return text[pos + 1..].trim().to_owned();
    }

    // 3. Standalone prompt marker at start of line (e.g. Git Bash `$ `, zsh `% `, starship `❯ `)
    for marker in ["$ ", "# ", "% ", "> ", "❯ ", "➜ ", "λ "] {
        if let Some(rest) = text.strip_prefix(marker) {
            return rest.trim().to_owned();
        }
    }
    if matches!(text, "$" | "#" | "%" | ">" | "❯" | "➜" | "λ") {
        return String::new();
    }

    // 4. Single-line prompt with user/host/path prefix before a prompt sigil.
    let prefix_limit = text
        .char_indices()
        .find(|(_, ch)| !ch.is_ascii() && !matches!(ch, '❯' | '➜' | 'λ' | '✗' | '✓'))
        .map(|(idx, _)| idx)
        .unwrap_or(text.len());
    let prefix = &text[..prefix_limit];
    for sigil in ["$ ", "# ", "% ", "❯ ", "λ "] {
        if let Some(pos) = prefix.find(sigil) {
            return text[pos + sigil.len()..].trim().to_owned();
        }
    }

    text.trim().to_owned()
}

pub(super) fn build_translation_messages(
    shell: &str,
    root: &Path,
    snapshot: &TerminalPromptSnapshot,
) -> Vec<serde_json::Value> {
    let context = if snapshot.context_lines.is_empty() {
        String::new()
    } else {
        snapshot.context_lines.join("\n")
    };
    let system = "你是终端命令翻译助手。根据当前操作系统、Shell 类型、工作目录和终端提示符上下文，将用户的自然语言需求翻译为一条可直接执行的终端命令。\
规则：\
1. 只输出最终的一条单行命令，不要包含任何解释、前后缀、注释、提示符（如 $ 或 >）或 Markdown 代码块标记。\
2. 命令必须严格适配目标 Shell 与操作系统环境（例如 Windows Git Bash / MINGW64 环境查看全部 Windows 进程优先使用 `ps -W` 或 `tasklist`，PowerShell 使用原生 cmdlet，macOS/Linux 使用标准命令）。\
3. 不要编造不存在的路径；如果需求有歧义，优先给出最常用、安全、只读的命令。";

    let user = serde_json::json!({
        "os": std::env::consts::OS,
        "arch": std::env::consts::ARCH,
        "shell": shell,
        "workspace_dir": root.display().to_string(),
        "prompt_context": context,
        "request": snapshot.input,
    })
    .to_string();

    vec![
        serde_json::json!({ "role": "system", "content": system }),
        serde_json::json!({ "role": "user", "content": user }),
    ]
}

/// Clean an LLM response into a single runnable command line without newlines
/// or escape sequences so accepting via Tab never auto-executes it.
pub(super) fn sanitize_command_response(raw: &str) -> Option<String> {
    let text = raw.trim();
    if text.is_empty() {
        return None;
    }
    if text.starts_with("```") {
        let mut lines = text.lines();
        let _opening = lines.next();
        let collected: Vec<&str> = lines
            .take_while(|line| !line.trim_start().starts_with("```"))
            .collect();
        let joined = collected.join("\n");
        return sanitize_command_inner(&joined);
    }
    sanitize_command_inner(text)
}

fn sanitize_command_inner(text: &str) -> Option<String> {
    let candidate = text
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty() && !line.starts_with('#'))?;

    let mut cleaned = candidate.trim();
    if cleaned.starts_with('`') && cleaned.ends_with('`') && cleaned.len() >= 2 {
        cleaned = cleaned[1..cleaned.len() - 1].trim();
    }
    for prefix in ["$ ", "> ", "PS> "] {
        if let Some(rest) = cleaned.strip_prefix(prefix) {
            cleaned = rest.trim();
        }
    }

    let safe: String = cleaned
        .chars()
        .filter(|ch| !matches!(ch, '\r' | '\n' | '\x1b' | '\0'))
        .collect();
    let safe = safe.trim().to_owned();
    (!safe.is_empty()).then_some(safe)
}

/// Build PTY bytes that clear the unexecuted natural language on the current
/// prompt line and insert `command` without pressing Enter.
pub(super) fn replacement_input_bytes(shell_label: &str, command: &str) -> Vec<u8> {
    let lower = shell_label.to_ascii_lowercase();
    let clear_seq: &[u8] = if lower.contains("powershell") || lower.contains("cmd") {
        b"\x1b"
    } else {
        b"\x05\x15"
    };
    let mut bytes = Vec::with_capacity(clear_seq.len() + command.len());
    bytes.extend_from_slice(clear_seq);
    bytes.extend_from_slice(command.as_bytes());
    bytes
}

pub(super) struct AiCommandBar {
    terminal: gpui::WeakEntity<TerminalView>,
    root: PathBuf,
    ai_provider: Option<provider::Config>,
    state: Option<AiCommandState>,
    shell_label: String,
    revision: u64,
    task: Option<Task<()>>,
}

impl AiCommandBar {
    pub(super) fn new(terminal: gpui::WeakEntity<TerminalView>, root: PathBuf) -> Self {
        Self {
            terminal,
            root,
            ai_provider: None,
            state: None,
            shell_label: "Shell".into(),
            revision: 0,
            task: None,
        }
    }

    pub(super) fn set_provider(&mut self, config: Option<provider::Config>) {
        self.ai_provider = config;
    }

    fn notify_terminal(&self, cx: &mut App) {
        let _ = self.terminal.update(cx, |_, cx| cx.notify());
    }

    pub(super) fn dismiss(&mut self, cx: &mut Context<Self>) {
        if self.state.is_none() && self.task.is_none() {
            return;
        }
        self.revision = self.revision.wrapping_add(1);
        self.task = None;
        self.state = None;
        self.notify_terminal(cx);
        cx.notify();
    }

    pub(super) fn accept(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let command = match &self.state {
            Some(AiCommandState::Ready { command, .. }) => command.clone(),
            _ => return,
        };
        let bytes = replacement_input_bytes(&self.shell_label, &command);
        let term = self.terminal.clone();
        self.dismiss(cx);
        window.defer(cx, move |window, cx| {
            let _ = term.update(cx, |view, cx| {
                view.clear_preedit(cx);
                view.send_input(bytes, cx);
                window.focus(&view.focus_handle(cx), cx);
            });
        });
    }

    pub(super) fn trigger(
        &mut self,
        provider_override: Option<provider::Config>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if provider_override.is_some() {
            self.ai_provider = provider_override;
        }
        let weak_self = cx.entity().downgrade();
        let term = self.terminal.clone();
        window.defer(cx, move |window, cx| {
            let ctx = term
                .read_with(cx, |view, _| view.prompt_context())
                .ok()
                .flatten();
            let _ = term.update(cx, |view, cx| {
                window.focus(&view.focus_handle(cx), cx);
            });
            let _ = weak_self.update(cx, |this, cx| {
                this.start_with_context(ctx, cx);
            });
        });
    }

    fn start_with_context(
        &mut self,
        line_ctx: Option<TerminalLineContext>,
        cx: &mut Context<Self>,
    ) {
        let Some(line_ctx) = line_ctx else {
            self.state = Some(AiCommandState::Error {
                message: "终端尚未就绪，请稍后再试".into(),
            });
            self.notify_terminal(cx);
            cx.notify();
            return;
        };
        self.shell_label = line_ctx.shell_label.clone();
        let snapshot = snapshot_from_line_context(&line_ctx);
        if snapshot.input.is_empty() {
            self.revision = self.revision.wrapping_add(1);
            self.task = None;
            self.state = Some(AiCommandState::Error {
                message: "请先在终端输入自然语言需求，再按 Ctrl+K 转换".into(),
            });
            self.notify_terminal(cx);
            cx.notify();
            return;
        }
        let Some(config) = self.ai_provider.clone() else {
            self.state = Some(AiCommandState::Error {
                message: "无法读取当前 AI 供应商配置".into(),
            });
            self.notify_terminal(cx);
            cx.notify();
            return;
        };
        if !config.enabled {
            self.state = Some(AiCommandState::Error {
                message: "请先在设置中启用 AI 供应商".into(),
            });
            self.notify_terminal(cx);
            cx.notify();
            return;
        }
        let key = match config.key() {
            Ok(key) => key,
            Err(err) => {
                self.state = Some(AiCommandState::Error {
                    message: format!("AI 供应商未配置密钥：{err}"),
                });
                self.notify_terminal(cx);
                cx.notify();
                return;
            }
        };

        self.revision = self.revision.wrapping_add(1);
        let revision = self.revision;
        let query = snapshot.input.clone();
        self.state = Some(AiCommandState::Loading {
            query: query.clone(),
        });
        let messages = build_translation_messages(&self.shell_label, &self.root, &snapshot);
        let work = cx.background_executor().spawn(async move {
            let request =
                provider::Request::start(config, key, messages, provider::Thinking::Default)?;
            let completion = request.response().await?;
            sanitize_command_response(&completion.text)
                .ok_or_else(|| "AI 未返回可用命令，请换种描述重试".to_owned())
        });
        self.task = Some(cx.spawn(async move |weak, cx| {
            let result = work.await;
            let _ = weak.update(cx, |this, cx| {
                if this.revision != revision {
                    return;
                }
                if let Some(task) = this.task.take() {
                    task.detach();
                }
                this.state = Some(match result {
                    Ok(command) => AiCommandState::Ready { query, command },
                    Err(message) => AiCommandState::Error { message },
                });
                this.notify_terminal(cx);
                cx.notify();
            });
        }));
        self.notify_terminal(cx);
        cx.notify();
    }

    pub(super) fn handle_key(
        &mut self,
        event: &gpui::KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let key = &event.keystroke;
        if (key.modifiers.control || key.modifiers.platform)
            && !key.modifiers.shift
            && !key.modifiers.alt
            && key.key == "k"
        {
            self.trigger(None, window, cx);
            return true;
        }
        if let Some(state) = &self.state {
            if key.key == "escape" {
                self.dismiss(cx);
                return true;
            }
            if matches!(state, AiCommandState::Ready { .. })
                && key.key == "tab"
                && !key.modifiers.control
                && !key.modifiers.alt
                && !key.modifiers.platform
                && !key.modifiers.shift
            {
                self.accept(window, cx);
                return true;
            }
            if !matches!(state, AiCommandState::Loading { .. }) {
                self.dismiss(cx);
            }
        }
        false
    }

    pub(super) fn render_overlay(
        &self,
        theme: ThemePreset,
        cx: &mut Context<Self>,
    ) -> Option<gpui::AnyElement> {
        let state = self.state.as_ref()?;
        let p = theme.palette();
        let t = theme.tokens();
        let font_family = gpui_glint::code_font::family();
        let card = div()
            .id("terminal-ai-command-bar")
            .debug_selector(|| "terminal-ai-command-bar".into())
            .absolute()
            .left(px(10.))
            .right(px(10.))
            .bottom(px(10.))
            .px(px(12.))
            .py(px(8.))
            .rounded(px(8.))
            .bg(rgb(p.surface))
            .border_1()
            .border_color(rgb(p.accent))
            .shadow_md()
            .flex()
            .items_center()
            .gap(px(10.))
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation());

        let badge = div()
            .px(px(6.))
            .py(px(2.))
            .rounded(px(4.))
            .bg(rgb(p.accent_tint))
            .text_size(px(11.))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(rgb(p.accent))
            .child("AI");

        let body: gpui::AnyElement = match state {
            AiCommandState::Loading { query } => div()
                .flex_1()
                .min_w_0()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(
                    div()
                        .text_size(px(12.))
                        .text_color(rgb(p.text))
                        .child("正在生成终端命令…"),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_size(px(12.))
                        .text_color(rgb(p.text_muted))
                        .child(query.clone()),
                )
                .child(
                    div()
                        .id("terminal-ai-cancel")
                        .px(px(8.))
                        .py(px(3.))
                        .rounded(px(5.))
                        .border_1()
                        .border_color(rgb(p.border))
                        .text_size(px(11.))
                        .text_color(rgb(p.text_muted))
                        .cursor_pointer()
                        .on_click(cx.listener(|this, _, _, cx| this.dismiss(cx)))
                        .child("Esc 取消"),
                )
                .into_any_element(),
            AiCommandState::Ready { command, .. } => div()
                .flex_1()
                .min_w_0()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .font_family(font_family)
                        .text_size(px(13.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(rgb(p.text))
                        .child(command.clone()),
                )
                .child(
                    div()
                        .id("terminal-ai-accept")
                        .px(px(9.))
                        .py(px(3.))
                        .rounded(px(5.))
                        .bg(rgb(p.accent))
                        .text_size(px(11.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(gpui::white())
                        .cursor_pointer()
                        .on_click(cx.listener(|this, _, window, cx| this.accept(window, cx)))
                        .child("Tab 采纳"),
                )
                .child(
                    div()
                        .id("terminal-ai-dismiss")
                        .px(px(8.))
                        .py(px(3.))
                        .rounded(px(5.))
                        .border_1()
                        .border_color(rgb(p.border))
                        .text_size(px(11.))
                        .text_color(rgb(p.text_muted))
                        .cursor_pointer()
                        .on_click(cx.listener(|this, _, _, cx| this.dismiss(cx)))
                        .child("Esc 取消"),
                )
                .into_any_element(),
            AiCommandState::Error { message } => div()
                .flex_1()
                .min_w_0()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_size(px(12.))
                        .text_color(rgb(t.danger))
                        .child(message.clone()),
                )
                .child(
                    div()
                        .id("terminal-ai-error-close")
                        .px(px(8.))
                        .py(px(3.))
                        .rounded(px(5.))
                        .border_1()
                        .border_color(rgb(p.border))
                        .text_size(px(11.))
                        .text_color(rgb(p.text_muted))
                        .cursor_pointer()
                        .on_click(cx.listener(|this, _, _, cx| this.dismiss(cx)))
                        .child("Esc 关闭"),
                )
                .into_any_element(),
        };

        Some(card.child(badge).child(body).into_any_element())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extract_prompt_input_handles_common_shells() {
        assert_eq!(
            extract_prompt_input("$ 查看当前运行的进程有那些   ", ""),
            "查看当前运行的进程有那些"
        );
        assert_eq!(
            extract_prompt_input("PS D:\\Workspace\\gpui-glint> 查看占用 8080 端口的进程", ""),
            "查看占用 8080 端口的进程"
        );
        assert_eq!(
            extract_prompt_input("C:\\Users\\dev>列出当前目录所有文件", ""),
            "列出当前目录所有文件"
        );
        assert_eq!(
            extract_prompt_input("user@host:~/repo$ 查找大于 > 10MB 的日志", ""),
            "查找大于 > 10MB 的日志"
        );
        assert_eq!(extract_prompt_input("$    ", ""), "");
        assert_eq!(extract_prompt_input("$ ", "查看进程"), "查看进程");
    }

    #[test]
    fn sanitize_command_strips_fences_prompts_and_newlines() {
        assert_eq!(
            sanitize_command_response("```bash\n$ ps -W\n```").as_deref(),
            Some("ps -W")
        );
        assert_eq!(
            sanitize_command_response("`tasklist`").as_deref(),
            Some("tasklist")
        );
        assert_eq!(
            sanitize_command_response("ls -la\nrm -rf /").as_deref(),
            Some("ls -la")
        );
        assert_eq!(sanitize_command_response("   \n# comment only"), None);
    }
}
