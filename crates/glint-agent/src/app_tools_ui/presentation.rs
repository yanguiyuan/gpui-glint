use super::*;

pub(super) fn collect_edited_paths(record: &tools::ToolRecord, out: &mut Vec<PathBuf>) {
    if let Some(change) = &record.change {
        out.push(change.path.clone());
    }
    for nested in record.nested_tools.iter() {
        collect_edited_paths(nested, out);
    }
}

pub(super) struct ToolPresentation {
    pub(super) icon: Icon,
    pub(super) summary: String,
    pub(super) body: String,
}

pub(super) fn tool_signature(record: &tools::ToolRecord) -> String {
    let mut hash = std::hash::DefaultHasher::new();
    record.call.name.hash(&mut hash);
    record.call.arguments.hash(&mut hash);
    record.result.hash(&mut hash);
    record.success.hash(&mut hash);
    record.elapsed_ms.hash(&mut hash);
    record.live_output.hash(&mut hash);
    for child in record.nested_tools.iter() {
        child.call.id.hash(&mut hash);
        child.success.hash(&mut hash);
    }
    record
        .change
        .as_ref()
        .map(|change| change.id)
        .hash(&mut hash);
    hash.finish().to_string()
}

pub(super) fn process_signature(
    blocks: &[generation::ContentBlock],
    thinking_ms: &std::collections::BTreeMap<usize, u64>,
    summary: &str,
    activity: &[tools::ToolRecord],
) -> u64 {
    use generation::ContentBlock;
    let mut hash = std::hash::DefaultHasher::new();
    summary.hash(&mut hash);
    thinking_ms.hash(&mut hash);
    for block in blocks {
        std::mem::discriminant(block).hash(&mut hash);
        match block {
            ContentBlock::Text(text) | ContentBlock::Thinking(text) => text.hash(&mut hash),
            ContentBlock::ToolCall(call) => {
                call.id.hash(&mut hash);
                call.name.hash(&mut hash);
                call.arguments.hash(&mut hash);
            }
            ContentBlock::ToolResult(record) => tool_signature(record).hash(&mut hash),
        }
    }
    for record in activity {
        record.call.id.hash(&mut hash);
        tool_signature(record).hash(&mut hash);
    }
    hash.finish()
}

pub(super) fn command_description(call: &tools::ToolCall) -> Option<String> {
    call.arguments["description"]
        .as_str()
        .or_else(|| call.arguments["summary"].as_str())
        .or_else(|| call.arguments["toolSummary"].as_str())
        .or_else(|| call.arguments["title"].as_str())
        .or_else(|| call.arguments["explanation"].as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

pub(super) fn command_text(call: &tools::ToolCall) -> String {
    if let Some(cmd) = call.arguments["command"]
        .as_str()
        .or_else(|| call.arguments["CommandLine"].as_str())
        .or_else(|| call.arguments["cmd"].as_str())
    {
        let trimmed = cmd.trim();
        if !trimmed.is_empty() {
            return trimmed.to_owned();
        }
    }
    command_summary(call)
}

pub(super) fn format_command_prompt(call: &tools::ToolCall, preview_root: Option<&std::path::Path>) -> String {
    let cwd_val = call.arguments["cwd"]
        .as_str()
        .filter(|s| !s.trim().is_empty());
    let cwd = cwd_val.map(std::path::Path::new).or(preview_root);
    let folder_name = cwd
        .and_then(|p| p.file_name())
        .and_then(|n| n.to_str())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| cwd.and_then(|p| p.to_str()).unwrap_or("project"));
    let folder_name = folder_name
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(folder_name);
    format!("~/.../{folder_name} $ ")
}

pub(super) fn highlight_command_line(prompt: &str, cmd: &str, theme: ThemePreset) -> gpui::StyledText {
    let p = theme.palette();
    let dark = theme.is_dark();
    let cmd_color = if dark { 0xe06c75 } else { 0xd9342b };
    let flag_color = if dark { 0xd19a66 } else { 0xb37716 };
    let string_color = if dark { 0x98c379 } else { 0x24864c };
    let op_color = if dark { 0x56b6c2 } else { 0x007aff };
    let plain_color = p.text;
    let prompt_color = p.text_muted;

    let full_text = format!("{prompt}{cmd}");
    let mut runs = Vec::new();

    if !prompt.is_empty() {
        runs.push(TextRun {
            len: prompt.len(),
            font: gpui::Font::default(),
            color: gpui::rgb_to_hsla(rgb(prompt_color)),
            background_color: None,
            underline: None,
            strikethrough: None,
            letter_spacing: None,
        });
    }

    let mut is_command_start = true;
    let mut expect_subcommand = false;
    let mut i = 0;
    let bytes = cmd.as_bytes();

    while i < bytes.len() {
        if bytes[i].is_ascii_whitespace() {
            let start = i;
            while i < bytes.len() && bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            runs.push(TextRun {
                len: i - start,
                font: gpui::Font::default(),
                color: gpui::rgb_to_hsla(rgb(plain_color)),
                background_color: None,
                underline: None,
                strikethrough: None,
                letter_spacing: None,
            });
            continue;
        }

        if bytes[i..].starts_with(b"&&") || bytes[i..].starts_with(b"||") {
            runs.push(TextRun {
                len: 2,
                font: gpui::Font::default(),
                color: gpui::rgb_to_hsla(rgb(op_color)),
                background_color: None,
                underline: None,
                strikethrough: None,
                letter_spacing: None,
            });
            i += 2;
            is_command_start = true;
            expect_subcommand = false;
            continue;
        }
        if bytes[i] == b'|' || bytes[i] == b';' || bytes[i] == b'&' {
            runs.push(TextRun {
                len: 1,
                font: gpui::Font::default(),
                color: gpui::rgb_to_hsla(rgb(op_color)),
                background_color: None,
                underline: None,
                strikethrough: None,
                letter_spacing: None,
            });
            i += 1;
            is_command_start = true;
            expect_subcommand = false;
            continue;
        }

        if bytes[i] == b'"' || bytes[i] == b'\'' {
            let quote = bytes[i];
            let start = i;
            i += 1;
            while i < bytes.len() && bytes[i] != quote {
                if bytes[i] == b'\\' && i + 1 < bytes.len() {
                    i += 2;
                } else {
                    i += 1;
                }
            }
            if i < bytes.len() {
                i += 1;
            }
            runs.push(TextRun {
                len: i - start,
                font: gpui::Font::default(),
                color: gpui::rgb_to_hsla(rgb(string_color)),
                background_color: None,
                underline: None,
                strikethrough: None,
                letter_spacing: None,
            });
            is_command_start = false;
            expect_subcommand = false;
            continue;
        }

        let start = i;
        while i < bytes.len()
            && !bytes[i].is_ascii_whitespace()
            && bytes[i] != b'|'
            && bytes[i] != b';'
            && bytes[i] != b'&'
        {
            if bytes[i] == b'"' || bytes[i] == b'\'' {
                break;
            }
            i += 1;
        }
        let word = &cmd[start..i];

        if word.starts_with('-') {
            runs.push(TextRun {
                len: word.len(),
                font: gpui::Font::default(),
                color: gpui::rgb_to_hsla(rgb(flag_color)),
                background_color: None,
                underline: None,
                strikethrough: None,
                letter_spacing: None,
            });
            is_command_start = false;
        } else if is_command_start {
            runs.push(TextRun {
                len: word.len(),
                font: gpui::Font::default(),
                color: gpui::rgb_to_hsla(rgb(cmd_color)),
                background_color: None,
                underline: None,
                strikethrough: None,
                letter_spacing: None,
            });
            is_command_start = false;
            if matches!(
                word,
                "cargo"
                    | "git"
                    | "npm"
                    | "pnpm"
                    | "bun"
                    | "yarn"
                    | "docker"
                    | "kubectl"
                    | "go"
                    | "rustup"
            ) {
                expect_subcommand = true;
            }
        } else if expect_subcommand {
            runs.push(TextRun {
                len: word.len(),
                font: gpui::Font::default(),
                color: gpui::rgb_to_hsla(rgb(cmd_color)),
                background_color: None,
                underline: None,
                strikethrough: None,
                letter_spacing: None,
            });
            expect_subcommand = false;
        } else {
            runs.push(TextRun {
                len: word.len(),
                font: gpui::Font::default(),
                color: gpui::rgb_to_hsla(rgb(plain_color)),
                background_color: None,
                underline: None,
                strikethrough: None,
                letter_spacing: None,
            });
        }
    }

    StyledText::new(full_text).with_runs(runs)
}

pub(super) fn command_summary(call: &tools::ToolCall) -> String {
    if let Some(cmd) = call.arguments["command"]
        .as_str()
        .or_else(|| call.arguments["CommandLine"].as_str())
        .or_else(|| call.arguments["cmd"].as_str())
    {
        let trimmed = cmd.trim();
        if !trimmed.is_empty() {
            return trimmed.to_owned();
        }
    }
    fn quote(value: &str) -> String {
        let value = value.replace(['\r', '\n'], " ");
        if !value.is_empty()
            && value
                .chars()
                .all(|ch| ch.is_alphanumeric() || "_./:@%+=,-".contains(ch))
        {
            value
        } else {
            format!("'{}'", value.replace('\'', "'\\''"))
        }
    }
    let mut command = vec![quote(
        call.arguments["program"].as_str().unwrap_or("run_command"),
    )];
    if let Some(args) = call.arguments["args"].as_array() {
        command.extend(args.iter().filter_map(|arg| arg.as_str()).map(quote));
    }
    command.join(" ")
}

pub(super) fn unresolved_tool_record(call: &tools::ToolCall, complete: bool) -> tools::ToolRecord {
    tools::rejected(
        call.clone(),
        if complete {
            "调用已中断：此回复未保存该工具的执行结果，请先核对实际状态。"
        } else {
            "正在生成参数…"
        }
        .into(),
    )
}

pub(super) fn tool_presentation(record: &tools::ToolRecord) -> ToolPresentation {
    tool_presentation_with_body(record, true)
}

pub(crate) fn tool_summary(
    call: &tools::ToolCall,
    record: Option<&tools::ToolRecord>,
) -> (Icon, String) {
    let pending;
    let record = if let Some(record) = record {
        record
    } else {
        pending = unresolved_tool_record(call, false);
        &pending
    };
    let presentation = tool_presentation_with_body(record, false);
    (presentation.icon, presentation.summary)
}

pub(crate) fn tool_succeeded(record: &tools::ToolRecord) -> bool {
    record.success
        && !(record.call.name == "run_command"
            && record
                .result
                .strip_prefix("exit: ")
                .and_then(|result| result.lines().next())
                .is_some_and(|status| {
                    let status = status.trim();
                    status != "0" && !status.starts_with("1 (no_match)")
                }))
}

pub(super) fn tool_presentation_with_body(record: &tools::ToolRecord, include_body: bool) -> ToolPresentation {
    if record.result == "正在生成参数…"
        || record.result.starts_with("未执行：")
        || record.result.starts_with("调用已中断：")
    {
        let generating = record.result == "正在生成参数…";
        return ToolPresentation {
            icon: if record.call.name == "run_command" {
                Icon::Shell
            } else {
                Icon::Workflow
            },
            summary: format!(
                "{} {}",
                if generating {
                    "正在生成参数"
                } else if record.result.starts_with("未执行：") {
                    "未执行"
                } else {
                    "调用已中断"
                },
                record.call.name
            ),
            body: if !include_body {
                String::new()
            } else if generating {
                "正在接收工具参数，尚未执行。".into()
            } else {
                record.result.clone()
            },
        };
    }
    let running = record.result == "执行中…";
    let success = tool_succeeded(record);
    let args = &record.call.arguments;
    let path = args["path"].as_str().unwrap_or(".");
    let (icon, action, target) = match record.call.name.as_str() {
        name if name.starts_with("glint_db_") => {
            let (run_label, ok_label, err_label, target) = match name {
                "glint_db_list_connections" => (
                    "正在获取数据库连接",
                    "已获取数据库连接",
                    "获取数据库连接失败",
                    String::new(),
                ),
                "glint_db_list_databases" => (
                    "正在列出数据库",
                    "已列出数据库",
                    "列出数据库失败",
                    String::new(),
                ),
                "glint_db_list_tables" => (
                    "正在列出数据表",
                    "已列出数据表",
                    "列出数据表失败",
                    args["database"].as_str().unwrap_or("").to_owned(),
                ),
                "glint_db_describe_table" => (
                    "正在查看表结构",
                    "已查看表结构",
                    "查看表结构失败",
                    args["table"].as_str().unwrap_or("").to_owned(),
                ),
                "glint_db_query" => (
                    "正在执行 SQL 查询",
                    "已执行 SQL 查询",
                    "SQL 查询失败",
                    args["sql"]
                        .as_str()
                        .map(|sql| truncate_single_line(sql, 48))
                        .unwrap_or_default(),
                ),
                "glint_db_execute" => (
                    "正在执行 SQL 语句",
                    "已执行 SQL 语句",
                    "SQL 执行失败",
                    args["sql"]
                        .as_str()
                        .map(|sql| truncate_single_line(sql, 48))
                        .unwrap_or_default(),
                ),
                _ => (
                    "正在操作数据库",
                    "数据库操作已完成",
                    "数据库操作失败",
                    name.trim_start_matches("glint_db_").to_owned(),
                ),
            };
            (
                Icon::Database,
                if running {
                    run_label
                } else if success {
                    ok_label
                } else {
                    err_label
                },
                target,
            )
        }
        name if name.starts_with("glint_review_") => {
            let (run_label, ok_label, err_label, target) = match name {
                "glint_review_list_rules" => (
                    "正在查看审查规则",
                    "已获取审查规则",
                    "获取审查规则失败",
                    args["engine"].as_str().unwrap_or("").to_owned(),
                ),
                "glint_review_add_rule" => (
                    "正在沉淀审查规则",
                    "已保存审查规则",
                    "保存审查规则失败",
                    args["title"]
                        .as_str()
                        .or_else(|| args["id"].as_str())
                        .map(|s| truncate_single_line(s, 48))
                        .unwrap_or_default(),
                ),
                "glint_review_delete_rule" => (
                    "正在删除审查规则",
                    "已删除审查规则",
                    "删除审查规则失败",
                    args["rule_id"].as_str().unwrap_or("").to_owned(),
                ),
                "glint_review_toggle_rule" => (
                    "正在更新规则开关",
                    "已更新规则开关",
                    "更新规则开关失败",
                    args["rule_id"].as_str().unwrap_or("").to_owned(),
                ),
                "glint_review_add_false_positive_guard" => (
                    "正在添加误报排除",
                    "已添加误报排除",
                    "添加误报排除失败",
                    args["rule_id"].as_str().unwrap_or("").to_owned(),
                ),
                "glint_review_subscribe_pack" => (
                    "正在订阅规则包",
                    "已订阅规则包",
                    "订阅规则包失败",
                    args["git_url"]
                        .as_str()
                        .map(|s| truncate_single_line(s, 48))
                        .unwrap_or_default(),
                ),
                "glint_review_run" => (
                    "正在执行代码审查",
                    "已完成代码审查",
                    "代码审查失败",
                    args["target"].as_str().unwrap_or("working_tree").to_owned(),
                ),
                _ => (
                    "正在操作代码审查",
                    "代码审查操作已完成",
                    "代码审查操作失败",
                    name.trim_start_matches("glint_review_").to_owned(),
                ),
            };
            (
                Icon::Shield,
                if running {
                    run_label
                } else if success {
                    ok_label
                } else {
                    err_label
                },
                target,
            )
        }
        name if name.starts_with("glint_") => {
            let parsed = success
                .then(|| serde_json::from_str::<serde_json::Value>(&record.result).ok())
                .flatten();
            let (run_label, ok_label, err_label) = match name {
                "glint_workspace_get" => ("正在查询 API 工作区", "已查询 API 工作区", "查询工作区失败"),
                "glint_request_get" => ("正在读取请求", "已读取请求", "读取请求失败"),
                "glint_request_create" => ("正在创建请求", "已创建请求", "创建请求失败"),
                "glint_request_update" => ("正在更新请求", "已更新请求", "更新请求失败"),
                "glint_request_delete" => ("正在删除请求", "已删除请求", "删除请求失败"),
                "glint_request_select" => ("正在切换请求", "已切换请求", "切换请求失败"),
                "glint_request_send" => ("正在发送请求", "已发送请求", "发送请求失败"),
                "glint_request_status" => ("正在查询请求状态", "已查询请求状态", "查询请求状态失败"),
                "glint_request_cancel" => ("正在取消请求", "已取消请求", "取消请求失败"),
                "glint_request_preview" => ("正在预览请求", "已生成请求预览", "预览请求失败"),
                "glint_response_read" => ("正在读取响应", "已读取响应", "读取响应失败"),
                "glint_environment_get" => ("正在读取环境", "已读取环境", "读取环境失败"),
                "glint_environment_select" => ("正在切换环境", "已切换环境", "切换环境失败"),
                "glint_environment_variable_set" => ("正在更新环境变量", "已更新环境变量", "更新环境变量失败"),
                _ => ("正在操作 API 工作区", "API 工具已完成", "API 工具执行失败"),
            };
            let target = match name {
                "glint_request_get"
                | "glint_request_create"
                | "glint_request_update"
                | "glint_request_select" => parsed
                    .as_ref()
                    .and_then(|v| {
                        let req_name = v["name"].as_str().filter(|s| !s.is_empty())?;
                        let method = v["draft"]["method"].as_str().unwrap_or("");
                        Some(if method.is_empty() {
                            req_name.to_owned()
                        } else {
                            format!("{method} {req_name}")
                        })
                    })
                    .or_else(|| args["name"].as_str().map(str::to_owned))
                    .unwrap_or_else(|| name.trim_start_matches("glint_").to_owned()),
                "glint_response_read" => parsed
                    .as_ref()
                    .and_then(|v| v["status"].as_u64().map(|code| format!("HTTP {code}")))
                    .unwrap_or_else(|| "响应正文".to_owned()),
                "glint_environment_get" | "glint_environment_select" => parsed
                    .as_ref()
                    .and_then(|v| {
                        v["environment"]
                            .as_str()
                            .or_else(|| v["name"].as_str())
                            .map(str::to_owned)
                    })
                    .or_else(|| args["environment"].as_str().map(str::to_owned))
                    .unwrap_or_else(|| "环境".to_owned()),
                "glint_workspace_get" => parsed
                    .as_ref()
                    .and_then(|v| v["selected_environment"].as_str().map(str::to_owned))
                    .unwrap_or_else(|| "工作区".to_owned()),
                _ => name.trim_start_matches("glint_").to_owned(),
            };
            (
                Icon::ApiDoc,
                if running {
                    run_label
                } else if success {
                    ok_label
                } else {
                    err_label
                },
                target,
            )
        }
        "todo_read" | "todo_write" => (
            Icon::Workflow,
            if running {
                "正在更新任务清单"
            } else if success {
                "任务清单"
            } else {
                "任务清单更新失败"
            },
            if record.call.name == "todo_read" {
                "读取进度".into()
            } else {
                format!("{} 项", args["todos"].as_array().map_or(0, Vec::len))
            },
        ),
        "subagent" => (
            Icon::Workflow,
            if running {
                "子代理执行中"
            } else if success {
                "子代理已完成"
            } else {
                "子代理失败"
            },
            args["task"]
                .as_str()
                .unwrap_or("")
                .chars()
                .take(80)
                .collect(),
        ),
        "code_mode" => (
            Icon::Shell,
            if running {
                "正在编排工具"
            } else if success {
                "已完成工具编排"
            } else {
                "工具编排未完成"
            },
            format!("{} 个调用", record.nested_tools.len()),
        ),
        "run_command" => {
            let target =
                command_description(&record.call).unwrap_or_else(|| command_summary(&record.call));
            let parsed_status = serde_json::from_str::<serde_json::Value>(&record.result)
                .ok()
                .and_then(|value| value["status"].as_str().map(str::to_owned));
            (
                Icon::Shell,
                if running {
                    "正在运行"
                } else if parsed_status.as_deref() == Some("running") {
                    "已启动后台命令"
                } else if parsed_status.as_deref() == Some("no_match") {
                    "已搜索（无匹配）"
                } else if success {
                    "已运行"
                } else if parsed_status.as_deref() == Some("cancelled") {
                    "命令已终止"
                } else {
                    "命令失败"
                },
                target,
            )
        }
        "read_file" => (
            Icon::Text,
            if running {
                "正在读取"
            } else if success {
                "已读取"
            } else {
                "读取失败"
            },
            path.into(),
        ),
        "list_files" => (
            Icon::Folder,
            if running {
                "正在列出目录"
            } else if success {
                "已列出目录"
            } else {
                "列出目录失败"
            },
            path.into(),
        ),
        "search_files" => (
            Icon::Search,
            if running {
                "正在搜索"
            } else if success {
                "已搜索"
            } else {
                "搜索失败"
            },
            args["pattern"].as_str().unwrap_or("").into(),
        ),
        "web_search" => {
            let image_mode = matches!(
                args["type"].as_str(),
                Some("text_to_image" | "image_to_image")
            );
            let mut target = args["query"]
                .as_str()
                .map(|q| truncate_single_line(q, 60))
                .filter(|q| !q.is_empty())
                .unwrap_or_else(|| "以图搜图".into());
            if !running && success {
                if let Some(total) = serde_json::from_str::<serde_json::Value>(&record.result)
                    .ok()
                    .and_then(|v| v["total"].as_u64())
                {
                    target.push_str(&format!(" · {total} 条结果"));
                }
            }
            (
                Icon::Globe,
                if image_mode {
                    if running {
                        "正在联网搜图"
                    } else if success {
                        "已联网搜图"
                    } else {
                        "联网搜图失败"
                    }
                } else if running {
                    "正在联网搜索"
                } else if success {
                    "已联网搜索"
                } else {
                    "联网搜索失败"
                },
                target,
            )
        }
        "web_fetch" => {
            let parsed_title = (!running && success)
                .then(|| {
                    serde_json::from_str::<serde_json::Value>(&record.result)
                        .ok()
                        .and_then(|v| {
                            v["title"]
                                .as_str()
                                .map(str::trim)
                                .filter(|s| !s.is_empty())
                                .map(|s| truncate_single_line(s, 48))
                        })
                })
                .flatten();
            let target = parsed_title.unwrap_or_else(|| {
                args["url"]
                    .as_str()
                    .map(|u| truncate_single_line(u, 60))
                    .unwrap_or_default()
            });
            (
                Icon::Globe,
                if running {
                    "正在抓取网页"
                } else if success {
                    "已抓取网页"
                } else {
                    "抓取网页失败"
                },
                target,
            )
        }
        "write_file" => (
            Icon::Pencil,
            if running {
                "正在写入"
            } else if success {
                "已写入"
            } else {
                "写入失败"
            },
            path.into(),
        ),
        "replace_in_file" => (
            Icon::Pencil,
            if running {
                "正在更新"
            } else if success {
                "已更新"
            } else {
                "更新失败"
            },
            path.into(),
        ),
        "skill_list" => (
            Icon::Workflow,
            if running {
                "正在查询技能"
            } else if success {
                "已查询技能"
            } else {
                "技能查询失败"
            },
            args["query"]
                .as_str()
                .filter(|q| !q.trim().is_empty())
                .unwrap_or("技能目录")
                .into(),
        ),
        "skill_read" => {
            let name = args["name"].as_str().unwrap_or("技能");
            let target = match args["path"]
                .as_str()
                .filter(|p| !p.is_empty() && *p != "SKILL.md")
            {
                Some(path) => format!("{name} · {path}"),
                None => name.to_owned(),
            };
            (
                Icon::Workflow,
                if running {
                    "正在读取技能"
                } else if success {
                    "已读取技能"
                } else {
                    "技能读取失败"
                },
                target,
            )
        }
        "command_poll" | "command_stop" => (
            Icon::Shell,
            if running {
                "正在查询命令"
            } else if success {
                "已查询命令状态"
            } else {
                "查询命令失败"
            },
            args["run_id"].as_str().unwrap_or("").into(),
        ),
        "session_changes" => (
            Icon::Pencil,
            if running {
                "正在查询会话变更"
            } else if success {
                "已查询会话变更"
            } else {
                "查询变更失败"
            },
            args["path"].as_str().unwrap_or("当前会话").into(),
        ),
        "session_trajectory" => (
            Icon::Workflow,
            if running {
                "正在查看会话轨迹"
            } else if success {
                "已查看会话轨迹"
            } else {
                "查看会话轨迹失败"
            },
            args["status"].as_str().unwrap_or("all").into(),
        ),
        "session_search" => (
            Icon::Search,
            if running {
                "正在搜索历史会话"
            } else if success {
                "已搜索历史会话"
            } else {
                "搜索会话失败"
            },
            args["query"]
                .as_str()
                .filter(|q| !q.trim().is_empty())
                .unwrap_or("最近会话")
                .into(),
        ),
        "session_read" => {
            let target = (success)
                .then(|| {
                    serde_json::from_str::<serde_json::Value>(&record.result)
                        .ok()
                        .and_then(|v| {
                            v["title"]
                                .as_str()
                                .map(str::trim)
                                .filter(|s| !s.is_empty())
                                .map(str::to_owned)
                        })
                })
                .flatten()
                .unwrap_or_else(|| {
                    args["session_id"]
                        .as_str()
                        .map(|id| id.chars().take(8).collect())
                        .unwrap_or_default()
                });
            (
                Icon::Text,
                if running {
                    "正在读取会话"
                } else if success {
                    "已读取会话"
                } else {
                    "读取会话失败"
                },
                target,
            )
        }
        name if name.starts_with("memory_") => (
            Icon::Text,
            if running {
                "正在处理记忆"
            } else if !success {
                "记忆处理失败"
            } else {
                match name {
                    "memory_search" => "已搜索记忆",
                    "memory_read" => "已读取记忆",
                    "memory_save" => "已保存记忆",
                    _ => "已删除记忆",
                }
            },
            args["title"]
                .as_str()
                .or(args["query"].as_str())
                .map(str::to_owned)
                .or_else(|| {
                    (name == "memory_read" && success)
                        .then(|| {
                            serde_json::from_str::<serde_json::Value>(&record.result)
                                .ok()
                                .and_then(|v| v["card"]["title"].as_str().map(str::to_owned))
                        })
                        .flatten()
                })
                .or_else(|| args["id"].as_str().map(str::to_owned))
                .unwrap_or_default(),
        ),
        name if name.starts_with("schedule_") => (
            Icon::Calendar,
            if running {
                match name {
                    "schedule_list" => "正在查询日程",
                    "schedule_create" => "正在创建日程",
                    "schedule_update" => "正在更新日程",
                    "schedule_delete" => "正在删除日程",
                    _ => "正在处理日程",
                }
            } else if !success {
                match name {
                    "schedule_list" => "查询日程失败",
                    "schedule_create" => "创建日程失败",
                    "schedule_update" => "更新日程失败",
                    "schedule_delete" => "删除日程失败",
                    _ => "日程处理失败",
                }
            } else {
                match name {
                    "schedule_list" => "已查询日程",
                    "schedule_create" => "已创建日程",
                    "schedule_update" => "已更新日程",
                    "schedule_delete" => "已删除日程",
                    _ => "日程已处理",
                }
            },
            if name == "schedule_list" && success {
                serde_json::from_str::<Vec<serde_json::Value>>(&record.result)
                    .ok()
                    .map(|items| format!("{} 条", items.len()))
                    .unwrap_or_default()
            } else {
                args["title"]
                    .as_str()
                    .map(str::to_owned)
                    .or_else(|| {
                        (name == "schedule_update" && success)
                            .then(|| {
                                serde_json::from_str::<serde_json::Value>(&record.result)
                                    .ok()
                                    .and_then(|v| v["title"].as_str().map(str::to_owned))
                            })
                            .flatten()
                    })
                    .or_else(|| args["id"].as_str().map(str::to_owned))
                    .unwrap_or_default()
            },
        ),
        "external_agent_list" => (
            Icon::Workflow,
            if running {
                "正在列出外部代理"
            } else if success {
                "已查询外部代理"
            } else {
                "查询外部代理失败"
            },
            String::new(),
        ),
        name if name.starts_with("external:") => {
            let mut parts = name.splitn(3, ':');
            let _ = parts.next();
            let agent = parts.next().unwrap_or("外部代理");
            let tool = parts.next().unwrap_or(name);
            (
                Icon::Workflow,
                if running {
                    "外部代理执行中"
                } else if success {
                    "外部代理已调用"
                } else {
                    "外部代理调用失败"
                },
                format!("{agent} · {tool}"),
            )
        }
        _ => (
            Icon::Workflow,
            if running {
                "正在调用"
            } else if success {
                "已完成"
            } else {
                "调用失败"
            },
            record.call.name.clone(),
        ),
    };
    let mut summary = if action == "已运行" {
        if let Some(stripped) = target.strip_prefix("已运行 ") {
            format!("{action} {stripped}")
        } else if let Some(stripped) = target.strip_prefix("Ran ") {
            format!("{action} {stripped}")
        } else {
            format!("{action} {target}")
        }
    } else if action == "正在运行" {
        if let Some(stripped) = target.strip_prefix("正在运行 ") {
            format!("{action} {stripped}")
        } else if let Some(stripped) = target.strip_prefix("Running ") {
            format!("{action} {stripped}")
        } else {
            format!("{action} {target}")
        }
    } else {
        format!("{action} {target}")
    };
    if record.call.name == "run_command" && !running {
        summary.push_str(&format!(" · {:.1}s", record.elapsed_ms as f64 / 1000.));
    }
    let body = if !include_body {
        String::new()
    } else if running {
        record
            .live_output
            .clone()
            .filter(|output| !output.is_empty())
            .unwrap_or_else(|| "等待工具返回结果…".into())
    } else if record.call.name == "run_command" && record.result.trim().is_empty() {
        "命令已结束，无输出。".into()
    } else {
        if record.call.name == "web_search" && success {
            serde_json::from_str::<serde_json::Value>(&record.result)
                .ok()
                .and_then(|v| {
                    let results = v["results"].as_array()?;
                    if results.is_empty() {
                        return Some("未找到匹配的搜索结果。".into());
                    }
                    let lines: Vec<String> = results
                        .iter()
                        .enumerate()
                        .map(|(idx, item)| {
                            let title = item["title"].as_str().unwrap_or("无标题");
                            let site = item["site_name"].as_str().unwrap_or("");
                            let date = item["date"]
                                .as_str()
                                .map(|d| d.split('T').next().unwrap_or(d))
                                .unwrap_or("");
                            let meta = match (!site.is_empty(), !date.is_empty()) {
                                (true, true) => format!("（{site} · {date}）"),
                                (true, false) => format!("（{site}）"),
                                (false, true) => format!("（{date}）"),
                                (false, false) => String::new(),
                            };
                            let url = item["url"].as_str().unwrap_or("");
                            let snippet = item["snippet"]
                                .as_str()
                                .filter(|s| !s.is_empty())
                                .map(|s| truncate_single_line(s, 180))
                                .unwrap_or_default();
                            let mut entry = format!("{}. {title}{meta}", idx + 1);
                            if !url.is_empty() {
                                entry.push_str(&format!("\n   {url}"));
                            }
                            if !snippet.is_empty() {
                                entry.push_str(&format!("\n   {snippet}"));
                            }
                            entry
                        })
                        .collect();
                    Some(lines.join("\n\n"))
                })
                .unwrap_or_else(|| record.result.clone())
        } else if record.call.name == "web_fetch" && success {
            serde_json::from_str::<serde_json::Value>(&record.result)
                .ok()
                .and_then(|v| {
                    let title = v["title"].as_str().unwrap_or("").trim();
                    let url = v["url"].as_str().unwrap_or("").trim();
                    let content = v["content"].as_str()?;
                    let mut out = String::new();
                    if !title.is_empty() {
                        out.push_str(title);
                        out.push('\n');
                    }
                    if !url.is_empty() {
                        out.push_str(url);
                        out.push('\n');
                    }
                    if !out.is_empty() && !content.is_empty() {
                        out.push('\n');
                    }
                    out.push_str(content);
                    if v["truncated"] == true {
                        let offset = v["offset"].as_u64().unwrap_or(0);
                        let next_offset = v["next_offset"].as_u64().unwrap_or(offset);
                        let total = v["total_chars"].as_u64().unwrap_or(next_offset);
                        out.push_str(&format!(
                            "\n\n[正文已截断：已显示 {offset}..{next_offset} / {total} 字符，可传 offset={next_offset} 继续读取]"
                        ));
                    }
                    Some(out)
                })
                .unwrap_or_else(|| record.result.clone())
        } else if record.call.name == "read_file" {
            serde_json::from_str::<serde_json::Value>(&record.result)
                .ok()
                .and_then(|v| v["content"].as_str().map(str::to_owned))
                .unwrap_or_else(|| record.result.clone())
        } else if record.call.name == "code_mode" {
            serde_json::from_str::<serde_json::Value>(&record.result)
                .ok()
                .map(|v| {
                    if v["status"] == "completed" {
                        serde_json::to_string_pretty(&v["value"]).unwrap_or_default()
                    } else {
                        v["error"].as_str().unwrap_or("工具编排未完成").into()
                    }
                })
                .unwrap_or_else(|| record.result.clone())
        } else if matches!(
            record.call.name.as_str(),
            "run_command" | "command_poll" | "command_stop"
        ) {
            serde_json::from_str::<serde_json::Value>(&record.result)
                .ok()
                .map(|v| {
                    let mut parts = Vec::new();
                    if let Some(page) = v["page"]["content"].as_str() {
                        parts.push(page.to_owned());
                    } else {
                        for key in ["stdout", "stderr"] {
                            if let Some(text) = v[key].as_str().filter(|s| !s.is_empty()) {
                                parts.push(text.into());
                            }
                        }
                    }
                    if let Some(code) = v["exit_code"].as_i64().filter(|n| *n != 0) {
                        parts.push(format!("退出码：{code}"));
                    }
                    if v["status"] == "running" {
                        parts.push("后台命令已启动，可查询进度或停止。".into());
                    }
                    if v["status"] == "timed_out" {
                        parts.push("命令超时，已停止本地进程组。".into());
                    }
                    if v["status"] == "cancelled" {
                        parts.push("命令已取消。".into());
                    }
                    for key in ["error", "remote_state"] {
                        if let Some(text) = v[key].as_str() {
                            parts.push(text.into());
                        }
                    }
                    if parts.is_empty() {
                        "命令已结束，无输出。".into()
                    } else {
                        parts.join("\n")
                    }
                })
                .unwrap_or_else(|| record.result.clone())
        } else {
            record.result.clone()
        }
    };
    ToolPresentation {
        icon,
        summary,
        body,
    }
}

/// Keep lifecycle/approval events; superseded full snapshots need no UI work.
pub(super) fn coalesce_tool_snapshots(events: Vec<tools::ToolEvent>) -> Vec<tools::ToolEvent> {
    let mut seen_transcript = false;
    let mut seen_retry_status = false;
    let mut seen_outputs = std::collections::HashSet::new();
    let mut seen_batches = std::collections::HashSet::new();
    let mut latest: Vec<_> = events
        .into_iter()
        .rev()
        .filter(|event| match event {
            tools::ToolEvent::TranscriptAppend { .. } => !seen_transcript,
            tools::ToolEvent::Transcript(_) => !std::mem::replace(&mut seen_transcript, true),
            tools::ToolEvent::RetryStatus(_) => !std::mem::replace(&mut seen_retry_status, true),
            tools::ToolEvent::BatchProgress { call_id, .. } => seen_batches.insert(call_id.clone()),
            tools::ToolEvent::Output { call_id, .. } => seen_outputs.insert(call_id.clone()),
            _ => true,
        })
        .collect();
    latest.reverse();
    latest
}

pub(super) fn file_icon_color(path: &str) -> Option<u32> {
    gpui_glint::components::Icon::color_for_file_name(path)
}

pub(super) fn read_file_line_range(record: &tools::ToolRecord) -> Option<(usize, usize)> {
    let (res_start, res_count) = serde_json::from_str::<serde_json::Value>(&record.result)
        .ok()
        .map(|v| {
            let start = v["start_line"].as_u64().map(|n| n as usize);
            let count = v["content"].as_str().map(|c| c.lines().count());
            (start, count)
        })
        .unwrap_or((None, None));

    let args = &record.call.arguments;
    let arg_start = args["start_line"]
        .as_u64()
        .or_else(|| args["StartLine"].as_u64())
        .or_else(|| args["offset"].as_u64())
        .map(|n| n as usize);
    let arg_end = args["EndLine"].as_u64().map(|n| n as usize);
    let arg_lines = args["lines"]
        .as_u64()
        .or_else(|| args["limit"].as_u64())
        .map(|n| n as usize);

    let start = res_start.or(arg_start);
    if let Some(start) = start {
        if let Some(end) = arg_end {
            Some((start, end.max(start)))
        } else if let Some(count) = res_count {
            if count > 0 {
                Some((start, start + count - 1))
            } else {
                Some((start, start))
            }
        } else if let Some(lines) = arg_lines {
            Some((start, start + lines.saturating_sub(1)))
        } else {
            Some((start, start))
        }
    } else {
        None
    }
}

pub(super) type OutputCard = (
    Option<String>,
    Option<Entity<gpui_glint::components::CodeCard>>,
    f32,
);

/// Right-edge vertical scrollbar overlay for scrollable tool output panes.
pub(super) fn tool_output_scrollbar(
    scroll: &ScrollHandle,
    state: &gpui_glint::components::ScrollbarState,
    theme: ThemePreset,
) -> gpui::Div {
    div()
        .debug_selector(|| "tool-output-scrollbar".into())
        .absolute()
        .top(px(4.))
        .right(px(2.))
        .bottom(px(4.))
        .child(
            gpui_glint::components::Scrollbar::vertical(scroll, state)
                .theme(theme)
                .render(),
        )
}

pub(super) fn code_mode_result_view(
    cards: &[OutputCard],
    theme: ThemePreset,
    scroll: &ScrollHandle,
) -> gpui::Stateful<gpui::Div> {
    let p = theme.palette();
    let scroll = scroll.clone();
    div()
        .id("code-mode-result")
        .debug_selector(|| "code-mode-result".into())
        .w_full()
        .min_w_0()
        .flex_shrink_0()
        .max_h(px(320.))
        .relative()
        .overflow_y_scroll()
        .track_scroll(&scroll)
        .child(div().flex().flex_col().gap_3().children(cards.iter().map(
            |(label, card, height)| {
                div()
                    .w_full()
                    .min_w_0()
                    .flex_shrink_0()
                    .flex()
                    .flex_col()
                    .rounded(px(8.))
                    .border_1()
                    .border_color(rgb(p.border))
                    .overflow_hidden()
                    .when_some(label.clone(), |section, label| {
                        section.child(
                            div()
                                .px_3()
                                .py_2()
                                .text_size(px(11.))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(rgb(p.text_muted))
                                .child(label),
                        )
                    })
                    .when_some(card.clone(), |section, card| {
                        section.child(
                            div()
                                .h(px(*height))
                                .flex_shrink_0()
                                .overflow_hidden()
                                .child(card),
                        )
                    })
                    .when(card.is_none(), |section| {
                        section.child(
                            div()
                                .px_3()
                                .pb_2()
                                .text_size(px(12.))
                                .text_color(rgb(p.text_muted))
                                .child("无输出"),
                        )
                    })
            },
        )))
        .child(crate::command_output::scroll_guard(&scroll, 21.))
}

pub(super) fn code_mode_output_sections(raw: &str) -> Vec<(Option<String>, String, &'static str)> {
    use serde_json::Value;
    let value = match serde_json::from_str::<Value>(raw) {
        Ok(value) if value["status"] == "completed" => value["value"].clone(),
        Ok(value) if value.get("error").is_some() => value["error"].clone(),
        Ok(value) => value,
        Err(_) => Value::String(raw.into()),
    };
    let format_value = |label, value: &Value| match value {
        Value::String(text) => (label, text.clone(), "text"),
        value => (
            label,
            serde_json::to_string_pretty(value).unwrap_or_default(),
            "json",
        ),
    };
    if let Value::Object(fields) = &value
        && !fields.is_empty()
        && fields.len() <= 32
    {
        fields
            .iter()
            .map(|(key, value)| format_value(Some(key.clone()), value))
            .collect()
    } else {
        vec![format_value(Some("输出结果".into()), &value)]
    }
}

/// A running tool call has no result yet; a pulsing placeholder reads as
/// "content is coming" where a sentence of placeholder copy reads as output.
pub(super) fn pending_skeleton(id: String, theme: ThemePreset) -> gpui::AnyElement {
    div()
        .debug_selector(|| "tool-pending".into())
        .w_full()
        .min_w_0()
        .child(
            gpui_glint::components::Skeleton::new(id)
                .lines(2)
                .height(11.)
                .gap(10.)
                .theme(theme),
        )
        .into_any_element()
}

pub(super) fn thinking_summary(text: &str, active: bool, elapsed_ms: Option<u64>) -> String {
    if active {
        text.lines()
            .rev()
            .map(str::trim)
            .find(|line| !line.is_empty())
            .unwrap_or("正在思考…")
            .to_owned()
    } else if let Some(elapsed_ms) = elapsed_ms {
        format!("已思考 {:.1} s", elapsed_ms as f64 / 1000.)
    } else {
        // Old history has no per-block timing. Do not substitute total work time.
        "已思考".into()
    }
}

pub(super) fn truncate_single_line(text: &str, max_chars: usize) -> String {
    let normalized = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut chars = normalized.chars();
    let head: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{head}…")
    } else {
        head
    }
}

pub(super) fn action_label_for_tool(call: &tools::ToolCall, record: Option<&tools::ToolRecord>) -> String {
    let pending;
    let record = if let Some(record) = record {
        record
    } else {
        pending = unresolved_tool_record(call, false);
        &pending
    };
    if record.call.name == "read_file"
        && record.result != "正在生成参数…"
        && !record.result.starts_with("未执行：")
        && !record.result.starts_with("调用已中断：")
    {
        let path_str = record.call.arguments["path"]
            .as_str()
            .or_else(|| record.call.arguments["file"].as_str())
            .unwrap_or(".");
        let file_name = std::path::Path::new(path_str)
            .file_name()
            .and_then(|name| name.to_str())
            .filter(|name| !name.is_empty())
            .unwrap_or(path_str);
        let verb = if record.result == "执行中…" {
            "正在分析"
        } else if !tool_succeeded(record) {
            "分析失败"
        } else {
            "已分析"
        };
        return truncate_single_line(&format!("{verb} {file_name}"), 64);
    }
    let (_, summary) = tool_summary(call, Some(record));
    truncate_single_line(&summary, 64)
}

pub(crate) fn latest_working_action_label(
    blocks: &[generation::ContentBlock],
    activity: &[tools::ToolRecord],
) -> String {
    for block in blocks.iter().rev() {
        match block {
            generation::ContentBlock::Thinking(_) => {
                return "正在思考…".into();
            }
            generation::ContentBlock::ToolCall(call) => {
                let record = activity.iter().find(|record| record.call.id == call.id);
                return action_label_for_tool(call, record);
            }
            generation::ContentBlock::ToolResult(record) => {
                return action_label_for_tool(&record.call, Some(record));
            }
            generation::ContentBlock::Text(text) => {
                if !text.trim().is_empty() {
                    return "正在回复…".into();
                }
            }
        }
    }
    "正在工作…".into()
}

/// The process is a contiguous prefix; only trailing answer text stays outside.
pub(super) fn process_prefix_len(blocks: &[generation::ContentBlock], complete: bool) -> usize {
    let Some(last_process) = blocks
        .iter()
        .rposition(|block| !matches!(block, generation::ContentBlock::Text(_)))
    else {
        return 0;
    };
    if complete {
        last_process + 1
    } else {
        blocks.len()
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum TodoProcessSegment {
    Ungrouped(Vec<usize>),
    Group(TodoProcessGroup),
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct TodoProcessGroup {
    pub(super) title: String,
    pub(super) status: crate::todo::Status,
    pub(super) indices: Vec<usize>,
    pub(super) tool_count: usize,
    pub(super) elapsed_ms: u64,
    pub(super) active: bool,
}

pub(super) fn is_todo_write_block(block: &generation::ContentBlock) -> bool {
    match block {
        generation::ContentBlock::ToolCall(call) => call.name == "todo_write",
        generation::ContentBlock::ToolResult(record) => record.call.name == "todo_write",
        _ => false,
    }
}

pub(super) fn extract_todo_items(block: &generation::ContentBlock) -> Option<Vec<crate::todo::Item>> {
    let args = match block {
        generation::ContentBlock::ToolCall(call) if call.name == "todo_write" => &call.arguments,
        generation::ContentBlock::ToolResult(record) if record.call.name == "todo_write" => {
            &record.call.arguments
        }
        _ => return None,
    };
    let todos = args.get("todos")?;
    serde_json::from_value::<Vec<crate::todo::Item>>(todos.clone()).ok()
}

pub(super) fn format_todo_group_meta(group: &TodoProcessGroup, complete: bool) -> String {
    let mut parts = Vec::new();
    if !complete && group.active {
        parts.push("进行中".to_owned());
    }
    if group.tool_count > 0 {
        parts.push(format!("{} 步", group.tool_count));
    } else if !group.indices.is_empty() {
        parts.push(format!("{} 项", group.indices.len()));
    }
    if group.elapsed_ms >= 100 {
        parts.push(format!("{:.1}s", group.elapsed_ms as f64 / 1000.));
    }
    parts.join(" · ")
}

/// Groups a process transcript by active `todo_write` stages to reduce visual
/// noise in long multi-step runs. Returns `None` when the turn does not have
/// any work attributed to a todo stage, preserving flat rendering.
pub(super) fn group_process_by_todo(
    blocks: &[generation::ContentBlock],
    complete: bool,
    initial_active_todo: Option<&str>,
) -> Option<Vec<TodoProcessSegment>> {
    use generation::ContentBlock;
    let completed: std::collections::HashSet<&str> = blocks
        .iter()
        .filter_map(|block| match block {
            ContentBlock::ToolResult(record) => Some(record.call.id.as_str()),
            _ => None,
        })
        .collect();

    let mut final_statuses = std::collections::HashMap::<String, crate::todo::Status>::new();
    let mut has_todo_write = false;
    for block in blocks {
        if let Some(items) = extract_todo_items(block) {
            has_todo_write = true;
            for item in items {
                let content = item.content.trim().to_owned();
                if !content.is_empty() {
                    final_statuses.insert(content, item.status);
                }
            }
        }
    }
    let mut active_title: Option<String> = initial_active_todo
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    if !has_todo_write && active_title.is_none() {
        return None;
    }

    let mut segments = Vec::<TodoProcessSegment>::new();

    for (index, block) in blocks.iter().enumerate() {
        if is_todo_write_block(block) {
            if let Some(items) = extract_todo_items(block) {
                active_title = items
                    .into_iter()
                    .find(|item| item.status == crate::todo::Status::InProgress)
                    .map(|item| item.content.trim().to_owned())
                    .filter(|s| !s.is_empty());
            }
            continue;
        }
        if let ContentBlock::ToolCall(call) = block
            && completed.contains(call.id.as_str())
        {
            continue;
        }
        if let ContentBlock::Thinking(text) = block
            && text.trim().is_empty()
        {
            continue;
        }

        let is_tool = matches!(
            block,
            ContentBlock::ToolCall(_) | ContentBlock::ToolResult(_)
        );
        let elapsed_ms = match block {
            ContentBlock::ToolResult(record) => record.elapsed_ms,
            _ => 0,
        };

        if let Some(title) = active_title.as_ref() {
            if let Some(TodoProcessSegment::Group(last)) = segments.last_mut()
                && last.title == *title
            {
                last.indices.push(index);
                if is_tool {
                    last.tool_count += 1;
                }
                last.elapsed_ms += elapsed_ms;
            } else {
                segments.push(TodoProcessSegment::Group(TodoProcessGroup {
                    title: title.clone(),
                    status: crate::todo::Status::InProgress,
                    indices: vec![index],
                    tool_count: usize::from(is_tool),
                    elapsed_ms,
                    active: false,
                }));
            }
        } else if let Some(TodoProcessSegment::Ungrouped(indices)) = segments.last_mut() {
            indices.push(index);
        } else {
            segments.push(TodoProcessSegment::Ungrouped(vec![index]));
        }
    }

    let group_positions: Vec<usize> = segments
        .iter()
        .enumerate()
        .filter_map(|(idx, seg)| matches!(seg, TodoProcessSegment::Group(_)).then_some(idx))
        .collect();
    if group_positions.is_empty() {
        return None;
    }

    let last_group_pos = *group_positions.last().unwrap();
    for &pos in &group_positions {
        let TodoProcessSegment::Group(group) = &mut segments[pos] else {
            continue;
        };
        let is_last_and_current =
            !complete && pos == last_group_pos && active_title.as_deref() == Some(&group.title);
        group.status = final_statuses.get(&group.title).copied().unwrap_or({
            if is_last_and_current {
                crate::todo::Status::InProgress
            } else {
                crate::todo::Status::Completed
            }
        });
        group.active = is_last_and_current && group.status == crate::todo::Status::InProgress;
    }

    Some(segments)
}
