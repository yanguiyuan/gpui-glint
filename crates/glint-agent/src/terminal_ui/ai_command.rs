use super::*;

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

pub(super) fn capture_terminal_prompt<T: EventListener>(
    term: &Term<T>,
    preedit: &str,
) -> TerminalPromptSnapshot {
    let cursor = term.grid().cursor.point;
    let snapshot = terminal_line_snapshot(term, cursor);
    let first_row = snapshot
        .cells
        .first()
        .map(|(pt, _)| pt.line.0)
        .unwrap_or(cursor.line.0);

    let columns = term.columns();
    let topmost = term.topmost_line().0;
    let start_row = (first_row - 3).max(topmost);
    let mut context_lines = Vec::new();
    for row in start_row..first_row {
        let mut text = String::new();
        for col in 0..columns {
            let cell = &term.grid()[Line(row)][Column(col)];
            if cell
                .flags
                .intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER)
            {
                continue;
            }
            text.push(cell.c);
            if let Some(chars) = cell.zerowidth() {
                text.extend(chars);
            }
        }
        let trimmed = text.trim();
        if !trimmed.is_empty() {
            context_lines.push(trimmed.to_owned());
        }
    }

    let input = extract_prompt_input(&snapshot.text, preedit);
    TerminalPromptSnapshot {
        input,
        context_lines,
    }
}

/// Strip the shell prompt prefix from the current logical terminal line and
/// return the unexecuted user input (including any uncommitted IME preedit).
pub(super) fn extract_prompt_input(line: &str, preedit: &str) -> String {
    let trimmed_end = line.trim_end();
    let mut combined = String::with_capacity(trimmed_end.len() + preedit.len());
    combined.push_str(trimmed_end);
    combined.push_str(preedit);
    let text = combined.trim_start();
    if text.is_empty() {
        return String::new();
    }

    // 1. PowerShell prompt: `PS C:\path> ...` or `PS /path> ...`
    if let Some(rest) = text.strip_prefix("PS ") {
        if let Some(pos) = rest.find('>') {
            return rest[pos + 1..].trim().to_owned();
        }
    }

    // 2. Windows CMD prompt: `C:\path>...`
    let bytes = text.as_bytes();
    if bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && (bytes[2] == b'\\' || bytes[2] == b'/')
    {
        if let Some(pos) = text.find('>') {
            return text[pos + 1..].trim().to_owned();
        }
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

    // 4. Single-line prompt with user/host/path prefix before a prompt sigil,
    // e.g. `user@host:~/repo$ ...`, `[root@box /tmp]# ...`, `~/repo ❯ ...`.
    // Only search before the first non-ASCII letter/CJK character so prompt
    // sigils appearing inside natural language (e.g. `查找大于 > 10MB 的文件`)
    // are not mistaken for the prompt itself.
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

    // Strip fenced code blocks if present.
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
        // PSReadLine & cmd.exe clear the current input line on Escape.
        b"\x1b"
    } else {
        // GNU Readline / Zsh / Fish: Ctrl+E (end of line) then Ctrl+U (kill to start).
        b"\x05\x15"
    };
    let mut bytes = Vec::with_capacity(clear_seq.len() + command.len());
    bytes.extend_from_slice(clear_seq);
    bytes.extend_from_slice(command.as_bytes());
    bytes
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
            sanitize_command_response("# list processes\nps aux\necho extra").as_deref(),
            Some("ps aux")
        );
        assert_eq!(sanitize_command_response("   \n  "), None);
    }

    #[test]
    fn replacement_bytes_match_shell_line_clearing() {
        assert_eq!(
            replacement_input_bytes("Git Bash", "ps -W"),
            b"\x05\x15ps -W".to_vec()
        );
        assert_eq!(
            replacement_input_bytes("PowerShell", "Get-Process"),
            b"\x1bGet-Process".to_vec()
        );
    }
}
