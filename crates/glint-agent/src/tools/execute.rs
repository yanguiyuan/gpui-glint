use super::*;

pub fn execute(
    call: ToolCall,
    context: &ToolContext,
) -> futures_util::future::BoxFuture<'_, ToolRecord> {
    Box::pin(async move {
        let mut change = None;
        let mut nested_tools = Vec::new();
        let mut code_success = true;
        let started = Instant::now();
        let _ = context.events.send(ToolEvent::Started(call.clone())).await;
        context
            .trajectory
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .push(crate::session_trajectory::LiveToolRecord {
                depth: context.trajectory_depth,
                record: ToolRecord {
                    nested_tools: Default::default(),
                    change: None,
                    subagent: None,
                    call: call.clone(),
                    result: "执行中…".into(),
                    success: false,
                    elapsed_ms: 0,
                    live_output: None,
                },
            });
        let result = async {
            if context.memory.channel_group_member {
                return Err("群聊问答不能调用工具".into());
            }
            if context.memory.reflection_only
                && !matches!(
                    call.name.as_str(),
                    "list_files"
                        | "read_file"
                        | "search"
                        | "search_files"
                        | "lsp"
                        | "memory_search"
                        | "memory_read"
                        | "memory_save"
                        | "memory_delete"
                        | "session_search"
                        | "session_read"
                        | "session_changes"
                        | "session_trajectory"
                        | "code_mode"
                        | "command_poll"
                        | "todo_read"
                        | "todo_write"
                        | "partner_list"
                        | "external_agent_list"
                        | "skill_list"
                        | "skill_read"
                        | "wps_chats_list"
                        | "wps_chat_tags_list"
                        | "wps_chat_tags_get"
                        | "wps_chat_tags_chats"
                        | "channel_user_authorization_status"
                        | "channel_list"
                        | "channel_send"
                        | "channel_delivery_status"
                        | "schedule_list"
                        | "schedule_create"
                        | "schedule_update"
                        | "schedule_delete"
            | "workflow_create"
            | "workflow_run"
            | "workflow_resume"
                )
            {
                return Err(
                    "回顾整理模式只能阅读、整理记忆和安排自身唤醒；执行任务请另建 work 模式日程"
                        .into(),
                );
            }
            let access = *context.access.lock().map_err(|_| "无法读取权限设置")?;
            let own_wake = context.memory.partner.is_some_and(|partner| {
                crate::partners::Repository::new(context.memory.anchor.clone())
                    .proactive(partner)
                    .unwrap_or(false)
            }) && matches!(
                call.name.as_str(),
                "schedule_create" | "schedule_update" | "schedule_delete"
            );
            if access == AccessMode::Ask
                && !own_wake
                && (needs_approval(&call)
                    || context
                        .registry
                        .host_requires_approval(&call.name, &call.arguments))
            {
                let (respond, response) = tokio::sync::oneshot::channel();
                context
                    .events
                    .send(ToolEvent::Approval {
                        agent_id: None,
                        call: call.clone(),
                        respond,
                    })
                    .await
                    .map_err(|_| "界面已关闭")?;
                let approved = response.await.unwrap_or(false);
                let _ = context.events.try_send(ToolEvent::ApprovalResolved);
                if !approved {
                    return Err("用户拒绝了此工具调用".into());
                }
            }
            if call.name == "code_mode" {
                let outcome = crate::code_mode::execute(context, &call).await;
                nested_tools = outcome.tools;
                code_success = outcome.success;
                Ok(outcome.result)
            } else if matches!(call.name.as_str(), "write_file" | "replace_in_file") {
                let (mut result, observed) = if let Some(root) = context
                    .root
                    .as_deref()
                    .filter(|p| crate::ssh_project::is_remote(p))
                {
                    let remote = crate::ssh_project::Remote::from_path(root)?;
                    let full = *context.access.lock().map_err(|_| "无法读取权限设置")?
                        == AccessMode::FullAccess;
                    crate::edits::apply_remote(&call, context, remote, full).await?
                } else {
                    let call = call.clone();
                    let context = context.clone();
                    tokio::task::spawn_blocking(move || crate::edits::apply(&call, &context))
                        .await
                        .map_err(|e| e.to_string())??
                };
                if let Some(ref c) = observed
                    && let Some(diag_block) = crate::agent_lsp::post_edit_diagnostics(
                        &context.memory.anchor,
                        context.root.as_deref(),
                        &c.path,
                        &c.after,
                    )
                    .await
                {
                    result.push_str(&diag_block);
                }
                change = observed;
                Ok(result)
            } else {
                execute_inner(&call, context).await
            }
        }
        .await;
        let success = code_success
            && result.as_ref().is_ok_and(|result| {
                if call.name == "run_command" {
                    serde_json::from_str::<Value>(result).ok().is_some_and(|v| {
                        matches!(
                            v["status"].as_str(),
                            Some("completed" | "running" | "no_match")
                        )
                    })
                } else {
                    true
                }
            });
        let result = match result {
            Ok(result) | Err(result) => result,
        };
        if let Some(change) = &change {
            context
                .changes
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .push(crate::session_changes::LiveChange {
                    change: change.clone(),
                    tool: call.name.clone(),
                    subagent: matches!(context.delegation, crate::subagent::Delegation::Child),
                });
        }
        let record = ToolRecord {
            change,
            subagent: if call.name == "subagent"
                && matches!(context.delegation, crate::subagent::Delegation::Root(_))
            {
                context.subagents.lock().ok().and_then(|traces| {
                    traces
                        .iter()
                        .rev()
                        .find(|trace| trace.call_id == call.id)
                        .cloned()
                })
            } else {
                None
            },
            call,
            result,
            success,
            elapsed_ms: started.elapsed().as_millis() as u64,
            live_output: None,
            nested_tools: nested_tools.into(),
        };
        {
            let mut trajectory_record = record.clone();
            if crate::session_trajectory::is_trajectory_tool(&trajectory_record.call.name) {
                trajectory_record.result = crate::session_trajectory::summarize_trajectory_result(
                    &trajectory_record.call.name,
                    &trajectory_record.result,
                );
            }
            let mut trajectory = context
                .trajectory
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            if let Some(item) = trajectory
                .iter_mut()
                .find(|item| item.record.call.id == trajectory_record.call.id)
            {
                item.record = trajectory_record;
            } else {
                trajectory.push(crate::session_trajectory::LiveToolRecord {
                    depth: context.trajectory_depth,
                    record: trajectory_record,
                });
            }
        }
        let _ = context
            .events
            .send(ToolEvent::Completed(record.clone()))
            .await;
        record
    })
}

pub(crate) fn resolve_file(
    context: &ToolContext,
    relative: &str,
    writing: bool,
) -> Result<PathBuf, String> {
    let access = *context.access.lock().map_err(|_| "无法读取权限设置")?;
    let root = context
        .root
        .clone()
        .or_else(|| {
            (access == AccessMode::FullAccess)
                .then(|| std::env::current_dir().ok())
                .flatten()
        })
        .ok_or("请先打开项目，再使用文件工具")?;
    if crate::ssh_project::is_remote(&root) {
        return Err("远程项目文件必须通过 SSH 文件工具访问".into());
    }
    if access == AccessMode::FullAccess {
        Ok(root.join(relative))
    } else if let Some(space) = &context.agentspace {
        // Resolve relative paths against home only; absolute paths can target any declared repo.
        let requested = root.join(relative);
        for allowed in space.roots() {
            if let Ok(path) = safe_path(allowed, &requested.to_string_lossy(), writing) {
                return Ok(path);
            }
        }
        Err("路径必须位于 AgentSpace 或配置的关联仓库内".into())
    } else {
        safe_path(&root, relative, writing)
    }
}

async fn execute_inner(call: &ToolCall, context: &ToolContext) -> Result<String, String> {
    if call.name == "vault_list_entries" {
        return crate::vault_environment::list_entries(&call.arguments);
    }
    if call.name.starts_with("wps_chat_tags_") || call.name == "wps_chats_list" {
        return crate::channels::tags::execute(call, context).await;
    }
    if matches!(
        call.name.as_str(),
        "channel_user_authorize" | "channel_user_authorization_status"
    ) {
        return crate::channels::tools::execute(call, context).await;
    }

    if matches!(
        call.name.as_str(),
        "channel_list" | "channel_send" | "channel_delivery_status"
    ) {
        return crate::channels::tools::execute(call, context).await;
    }

    if context.registry.is_tool_disabled(&call.name) {
        return Err(format!("工具 {} 已在设置中禁用", call.name));
    }
    if call.name == "web_search" {
        return crate::web_search::execute(context, &call.arguments).await;
    }
    if call.name == "web_fetch" {
        return crate::web_search::execute_fetch(context, &call.arguments).await;
    }
    if context.registry.has_host_tool(&call.name) {
        return context
            .registry
            .call_host(&call.id, &call.name, &call.arguments)
            .await;
    }
    if call.name == "ask_question" {
        return crate::ask_question::execute(&call.arguments, &context.events).await;
    }
    if call.name == "todo_read" {
        let todos = context.todos.lock().map_err(|_| "无法读取任务清单")?;
        return serde_json::to_string(&*todos).map_err(|_| "无法编码任务清单".into());
    }
    if call.name == "todo_write" {
        let todos = crate::todo::write(&call.arguments, &context.todos)?;
        let _ = context
            .events
            .try_send(ToolEvent::TodoUpdated(todos.clone()));
        return Ok(serde_json::json!({"todos":todos}).to_string());
    }
    if call.name == "subagent" {
        return match &context.delegation {
            crate::subagent::Delegation::Root(runner) => runner.run(call, context).await,
            crate::subagent::Delegation::Child => Err("子代理不允许继续派生子代理".into()),
            crate::subagent::Delegation::Unavailable => Err("当前请求不支持子代理".into()),
        };
    }
    if call.name == "external_agent_list" {
        if !matches!(context.delegation, crate::subagent::Delegation::Root(_)) {
            return Err("子代理不允许查询或派生外部代理".into());
        }
        let catalog = crate::external_agent::ExternalAgentCatalog::load(
            &crate::external_agent::config_path(&context.memory.anchor),
        )?;
        return Ok(catalog.summary_json().to_string());
    }
    if call.name == "mcp_config_read" {
        return context.registry.remote.read_config();
    }
    if call.name == "mcp_config_write" {
        return context
            .registry
            .remote
            .write_config(&call.arguments["config"]);
    }
    if call.name.starts_with("mcp_") {
        return context
            .registry
            .remote
            .call(&call.name, &call.arguments)
            .await;
    }
    let args = &call.arguments;
    if call.name == "skill_list" {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Args {
            query: Option<String>,
            offset: Option<u32>,
        }
        let args: Args = serde_json::from_value(args.clone()).map_err(|_| "技能查询参数无效")?;
        return Ok(context
            .skills
            .list(
                args.query.as_deref().unwrap_or(""),
                args.offset.unwrap_or(0) as usize,
            )
            .to_string());
    }
    if call.name == "lsp" {
        return crate::agent_lsp::execute_tool(context, args).await;
    }
    if call.name == "skill_read" {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Args {
            name: String,
            path: Option<String>,
            section: Option<String>,
            start_line: Option<u32>,
            lines: Option<u32>,
        }
        let args: Args = serde_json::from_value(args.clone()).map_err(|_| "技能读取参数无效")?;
        return Ok(context
            .skills
            .read_section(
                &args.name,
                args.path.as_deref().unwrap_or("SKILL.md"),
                args.section.as_deref(),
                args.start_line.unwrap_or(1) as usize,
                args.lines.unwrap_or(500) as usize,
            )?
            .to_string());
    }
    if call.name == "partner_list" {
        let partners = crate::partners::Repository::new(context.memory.anchor.clone()).list()?;
        return serde_json::to_string(
            &partners
                .into_iter()
                .map(|p| json!({"id":p.id,"name":p.name,"description":p.description}))
                .collect::<Vec<_>>(),
        )
        .map_err(|e| e.to_string());
    }
    if call.name == "session_changes" {
        let anchor = context.memory.anchor.clone();
        let root = context.root.clone();
        let partner = context.memory.partner;
        let session = context.session_id;
        let args = args.clone();
        let live = context
            .changes
            .lock()
            .map_err(|_| "无法读取本轮变更记录")?
            .clone();
        return tokio::task::spawn_blocking(move || {
            crate::session_changes::read_live(
                &anchor,
                root.as_deref(),
                partner,
                session,
                &args,
                &live,
            )
        })
        .await
        .map_err(|e| e.to_string())?;
    }
    if call.name == "session_trajectory" {
        let anchor = context.memory.anchor.clone();
        let partner = context.memory.partner;
        let session = context.session_id;
        let args = args.clone();
        let call_id = call.id.clone();
        let live = context
            .trajectory
            .lock()
            .map_err(|_| "无法读取本轮轨迹记录")?
            .clone();
        return tokio::task::spawn_blocking(move || {
            crate::session_trajectory::read_live(
                &anchor,
                partner,
                session,
                &args,
                &live,
                Some(&call_id),
            )
        })
        .await
        .map_err(|e| e.to_string())?;
    }
    if matches!(call.name.as_str(), "command_poll" | "command_stop") {
        return crate::command_runner::poll(context, args, call.name == "command_stop").await;
    }
    if matches!(call.name.as_str(), "session_search" | "session_read") {
        let anchor = context.memory.anchor.clone();
        let root = context.root.clone();
        let partner = context.memory.partner;
        let current = context.session_id;
        let search = call.name == "session_search";
        let args = args.clone();
        return tokio::task::spawn_blocking(move || {
            if search {
                crate::session_history::search(&anchor, root.as_deref(), partner, current, &args)
            } else {
                crate::session_history::read_scoped(&anchor, root.as_deref(), partner, &args)
            }
        })
        .await
        .map_err(|e| e.to_string())?;
    }
    if call.name.starts_with("memory_") {
        return memory_tool(call, context);
    }
    if call.name.starts_with("schedule_") {
        return schedule_tool(call, context);
    }
    if call.name.starts_with("workflow_") {
        return crate::workflow::handle_tool(call, context).await;
    }
    let access = *context.access.lock().map_err(|_| "无法读取权限设置")?;
    let fallback_root = if context.root.is_none() && access == AccessMode::FullAccess {
        Some(std::env::current_dir().map_err(|_| "无法读取当前目录")?)
    } else {
        None
    };
    let root = context
        .root
        .as_deref()
        .or(fallback_root.as_deref())
        .ok_or("请先打开项目，再使用文件和命令工具")?;
    if crate::ssh_project::is_remote(root)
        && matches!(
            call.name.as_str(),
            "read_file" | "list_files" | "search_files"
        )
    {
        let remote = crate::ssh_project::Remote::from_path(root)?;
        let mut remote_args = args.clone();
        if call.name == "read_file" {
            remote_args["include_metadata"] = true.into();
        }
        let value = remote
            .action(&call.name, remote_args, access == AccessMode::FullAccess)
            .await?;
        if call.name == "list_files" {
            let paths = value["entries"].as_array().ok_or("远程文件列表无效")?;
            let mut names: Vec<_> = paths.iter().filter_map(|v| v["path"].as_str()).collect();
            names.sort();
            return Ok(names.join("\n"));
        }
        if call.name == "read_file" {
            return Ok(value.to_string());
        }
        return value
            .as_str()
            .map(str::to_owned)
            .ok_or("远程文件响应无效".into());
    }
    let resolve = |path: &str, writing| resolve_file(context, path, writing);
    match call.name.as_str() {
        "read_file" => {
            let path = resolve(text(args, "path")?, false)?;
            if std::fs::metadata(&path).map_err(|_| "无法读取文件")?.len() > 2 * 1024 * 1024 {
                return Err("文件超过 2MB，请使用搜索工具定位内容".into());
            }
            let content = std::fs::read_to_string(&path).map_err(|_| "无法读取 UTF-8 文件")?;
            let hash = crate::atomic_file::digest(&content);
            let total_lines = content.lines().count();
            let start = args["start_line"].as_u64().unwrap_or(1).max(1) as usize - 1;
            let lines = args["lines"].as_u64().unwrap_or(200).clamp(1, 500) as usize;
            let numbered = args["line_numbers"].as_bool().unwrap_or(true);
            let page = if numbered {
                content
                    .lines()
                    .enumerate()
                    .skip(start)
                    .take(lines)
                    .map(|(index, line)| format!("{}: {line}", index + 1))
                    .collect::<Vec<_>>()
                    .join("\n")
            } else {
                content
                    .split_inclusive('\n')
                    .skip(start)
                    .take(lines)
                    .collect::<String>()
            };
            let end = start.saturating_add(lines).min(total_lines);
            Ok(serde_json::json!({"path":path,"content":page,"sha256":hash,"expected_sha256":hash,"total_lines":total_lines,"start_line":start+1,"line_numbers":numbered,"next_line":(end<total_lines).then_some(end+1),"is_complete":start==0&&end>=total_lines}).to_string())
        }
        "list_files" => {
            let path = resolve(args["path"].as_str().unwrap_or("."), false)?;
            let mut pending = vec![(path, 0)];
            let mut paths = Vec::new();
            while let Some((directory, depth)) = pending.pop() {
                for entry in std::fs::read_dir(directory)
                    .map_err(|_| "无法列出目录")?
                    .flatten()
                {
                    if paths.len() >= 2000 {
                        break;
                    }
                    if matches!(
                        entry.file_name().to_str(),
                        Some(".git" | "node_modules" | "target")
                    ) {
                        continue;
                    }
                    let path = entry.path();
                    if entry.file_type().is_ok_and(|kind| kind.is_symlink()) {
                        continue;
                    }
                    paths.push(
                        path.strip_prefix(root)
                            .unwrap_or(&path)
                            .display()
                            .to_string(),
                    );
                    if path.is_dir() && depth < 3 {
                        pending.push((path, depth + 1));
                    }
                }
            }
            paths.sort();
            Ok(paths.join("\n"))
        }
        "search_files" => {
            let mut args_list = vec![
                "--line-number".to_owned(),
                "--max-count".into(),
                "30".into(),
                "--glob".into(),
                "!.env*".into(),
                "--glob".into(),
                "!*.pem".into(),
            ];
            if let Some(glob) = args["glob"].as_str() {
                args_list.extend(["--glob".into(), glob.into()]);
            }
            let target = resolve(args["path"].as_str().unwrap_or("."), false)?;
            let single_file = target.is_file();
            if single_file {
                // Explicit file searches should bypass ignore rules but keep secret exclusions.
                args_list.extend(["--no-ignore".into(), "--hidden".into(), "--text".into()]);
            } else if !target.is_dir() {
                return Err("搜索路径不存在或不是普通文件、目录".into());
            }
            args_list.extend(["--".into(), text(args, "pattern")?.into(), ".".into()]);
            let directory = if single_file {
                target.parent().ok_or("无法确定搜索文件所在目录")?
            } else {
                target.as_path()
            };
            let result = command(directory, "rg", &args_list, None).await?;
            Ok(result
                .lines()
                .skip(1)
                .filter(|line| !single_file || line.starts_with("./"))
                .take(200)
                .collect::<Vec<_>>()
                .join("\n"))
        }
        "run_command" => crate::command_runner::run(context, args, &call.id).await,
        _ => Err(unknown_tool_error(&call.name, context)),
    }
}

fn levenshtein_distance(a: &str, b: &str) -> usize {
    let a_chars: Vec<char> = a.chars().collect();
    let b_chars: Vec<char> = b.chars().collect();
    let mut prev: Vec<usize> = (0..=b_chars.len()).collect();
    let mut curr = vec![0usize; b_chars.len() + 1];
    for (i, &ac) in a_chars.iter().enumerate() {
        curr[0] = i + 1;
        for (j, &bc) in b_chars.iter().enumerate() {
            let cost = usize::from(ac != bc);
            curr[j + 1] = (prev[j + 1] + 1)
                .min(curr[j] + 1)
                .min(prev[j] + cost);
        }
        std::mem::swap(&mut prev, &mut curr);
    }
    prev[b_chars.len()]
}

fn known_tool_alias(name: &str) -> Option<&'static str> {
    match name.trim().to_ascii_lowercase().as_str() {
        "code_run" | "run_code" | "js" | "eval" | "execute_js" | "script" => Some("code_mode"),
        "bash" | "shell" | "exec" | "execute_command" | "terminal" => Some("run_command"),
        "grep" | "rg" | "ripgrep" | "find_in_files" | "search" | "search_text" => {
            Some("search_files")
        }
        "edit_file" | "str_replace" | "patch_file" | "modify_file" => Some("replace_in_file"),
        "read" | "view_file" | "cat" | "open_file" => Some("read_file"),
        "write" | "create_file" | "save_file" => Some("write_file"),
        "ls" | "list_dir" | "find_files" | "glob" => Some("list_files"),
        "trajectory" | "tool_history" => Some("session_trajectory"),
        _ => None,
    }
}

fn unknown_tool_error(name: &str, context: &ToolContext) -> String {
    let available: Vec<String> = context
        .definitions(false)
        .as_array()
        .map(|arr| {
            arr.iter()
                .filter_map(|item| item["function"]["name"].as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default();
    let lower = name.trim().to_ascii_lowercase();
    let mut suggestions: Vec<String> = Vec::new();
    if let Some(alias) = known_tool_alias(&lower)
        && (available.is_empty() || available.iter().any(|t| t == alias))
    {
        suggestions.push(alias.to_owned());
    }
    let mut scored: Vec<(usize, &str)> = available
        .iter()
        .filter(|candidate| !suggestions.iter().any(|s| s == candidate.as_str()))
        .map(|candidate| {
            let cand_lower = candidate.to_ascii_lowercase();
            let dist = levenshtein_distance(&lower, &cand_lower);
            let bonus = if cand_lower.contains(&lower) || lower.contains(&cand_lower) {
                0
            } else {
                2
            };
            (dist + bonus, candidate.as_str())
        })
        .filter(|(score, candidate)| *score <= candidate.len().max(lower.len()) / 2 + 3)
        .collect();
    scored.sort_by_key(|(score, candidate)| (*score, *candidate));
    for (_, candidate) in scored.into_iter().take(3) {
        if suggestions.len() >= 3 {
            break;
        }
        suggestions.push(candidate.to_owned());
    }

    let suggestion_part = if suggestions.is_empty() {
        String::new()
    } else {
        let formatted: Vec<String> = suggestions.iter().map(|s| format!("`{s}`")).collect();
        format!("，是否想使用 {}", formatted.join(" 或 "))
    };
    let catalog_part = if available.is_empty() {
        String::new()
    } else {
        let preview: Vec<String> = available.iter().take(18).map(|s| format!("`{s}`")).collect();
        let suffix = if available.len() > 18 {
            format!(" 等共 {} 个工具", available.len())
        } else {
            String::new()
        };
        format!("。可用工具包括：{}{suffix}", preview.join("、"))
    };
    format!("未知工具 `{name}`{suggestion_part}{catalog_part}")
}

fn memory_tool(call: &ToolCall, context: &ToolContext) -> Result<String, String> {
    let args = &call.arguments;
    let project = context.root.as_deref();
    match call.name.as_str() {
        "memory_search" => serde_json::to_string(&context.memory.candidates_with_scope(
            text(args, "query")?,
            &[],
            project,
            10,
            true,
        )?)
        .map_err(|error| error.to_string()),
        "memory_read" => serde_json::to_string(&context.memory.read_with_scope(
            Uuid::parse_str(text(args, "id")?).map_err(|_| "记忆 ID 无效")?,
            project,
            true,
        )?)
        .map_err(|error| error.to_string()),
        "memory_save" => {
            let mut draft: crate::memory::Draft =
                serde_json::from_value(args.clone()).map_err(|error| error.to_string())?;
            draft.kind = "fact".into();
            let scope = if draft.global {
                None
            } else {
                Some(project.ok_or("请先选择项目")?)
            };
            let id = context.memory.save(
                draft,
                scope,
                json!({"type":"explicit_tool","requested_at":chrono::Local::now().to_rfc3339()}),
            )?;
            Ok(format!("记忆已保存：{id}"))
        }
        "memory_delete" => {
            if context.memory.reflection_only {
                let partner = context
                    .memory
                    .partner
                    .ok_or("整理模式需要伙伴身份才能删除个人记忆")?;
                crate::partners::Repository::new(context.memory.anchor.clone()).delete(
                    partner,
                    project,
                    Uuid::parse_str(text(args, "id")?).map_err(|_| "记忆 ID 无效")?,
                )?;
                return Ok("记忆已删除".into());
            }
            context.memory.delete(
                Uuid::parse_str(text(args, "id")?).map_err(|_| "记忆 ID 无效")?,
                project,
            )?;
            Ok("记忆已删除".into())
        }
        _ => Err("未知记忆工具".into()),
    }
}

pub(super) async fn command(
    root: &Path,
    program: &str,
    args: &[String],
    events: Option<(&str, &async_channel::Sender<ToolEvent>)>,
) -> Result<String, String> {
    // Internal search commands share cancellation and log bounds with run_command.
    crate::command_runner::internal(root, program, args, events).await
}

fn schedule_tool(call: &ToolCall, context: &ToolContext) -> Result<String, String> {
    let mut store = context.schedules.lock().map_err(|_| "日程存储不可用")?;
    let args = &call.arguments;
    store.refresh()?;
    if call.name == "schedule_list" {
        let tasks: Vec<_> = store
            .tasks
            .iter()
            .filter(|t| {
                (context.memory.partner.is_none() || t.partner_id == context.memory.partner)
                    && t.project == context.root
            })
            .collect();
        return serde_json::to_string(&tasks).map_err(|_| "无法编码日程".into());
    }
    let id = if call.name == "schedule_create" {
        Uuid::new_v4()
    } else {
        Uuid::parse_str(text(args, "id")?).map_err(|_| "日程 ID 无效")?
    };
    if call.name != "schedule_create"
        && !store.tasks.iter().any(|t| {
            t.id == id
                && t.project == context.root
                && (context.memory.partner.is_none() || t.partner_id == context.memory.partner)
        })
    {
        return Err("日程不存在或不属于当前伙伴与项目".into());
    }
    if context.memory.automatic_goal
        && call.name != "schedule_create"
        && store.tasks.iter().any(|t| t.id == id && !t.self_wake)
    {
        return Err("自主唤醒不能修改用户安排的日程".into());
    }
    if call.name == "schedule_delete" {
        store.remove(id)?;
        return Ok("日程已删除".into());
    }
    let mut task = if call.name == "schedule_create" {
        Schedule {
            wake_mode: crate::schedules::WakeMode::Work,
            self_wake: context.memory.automatic_goal,
            partner_id: context.memory.partner,
            partner_goal: None,
            id,
            title: String::new(),
            prompt: String::new(),
            run_at: chrono::Local::now(),
            repeat: Repeat::Once,
            enabled: true,
            project: context.root.clone(),
            provider_id: Some(context.provider_id),
            model: context.model.clone(),
            running: false,
            last_run: None,
            last_error: None,
        }
    } else {
        store
            .tasks
            .iter()
            .find(|task| task.id == id)
            .cloned()
            .ok_or("日程不存在")?
    };
    if task.running {
        return Err("任务正在执行，暂时不能修改".into());
    }
    if let Some(value) = args["title"].as_str() {
        task.title = value.into();
    }
    if let Some(value) = args["prompt"].as_str() {
        task.prompt = value.into();
    }
    if let Some(value) = args["run_at"].as_str() {
        task.run_at = chrono::DateTime::parse_from_rfc3339(value)
            .map_err(|_| "run_at 必须为带时区的 ISO 8601 时间")?
            .with_timezone(&chrono::Local);
    }
    if let Some(value) = args["repeat"].as_str() {
        task.repeat = match value {
            "once" => Repeat::Once,
            "daily" => Repeat::Daily,
            "weekly" => Repeat::Weekly,
            _ => return Err("repeat 无效".into()),
        };
    }
    if let Some(value) = args["enabled"].as_bool() {
        task.enabled = value;
    }
    if let Some(mode) = args["wake_mode"].as_str() {
        task.wake_mode = match mode {
            "work" => crate::schedules::WakeMode::Work,
            "reflect" => crate::schedules::WakeMode::Reflect,
            _ => return Err("wake_mode 只能是 work 或 reflect".into()),
        };
    }
    let proactive = context.memory.partner.is_some_and(|id| {
        crate::partners::Repository::new(context.memory.anchor.clone())
            .proactive(id)
            .unwrap_or(false)
    });
    if context.memory.automatic_goal || proactive {
        let partner = context.memory.partner.ok_or("自我唤醒需要伙伴身份")?;
        if !crate::partners::Repository::new(context.memory.anchor.clone()).proactive(partner)? {
            return Err("当前伙伴未开启自主唤醒".into());
        }
        let pending = store
            .tasks
            .iter()
            .filter(|t| t.partner_id == Some(partner) && t.self_wake && t.enabled && t.id != id)
            .count();
        if pending >= 8 {
            return Err("每个伙伴最多保留 8 个待执行的自主唤醒".into());
        }
        task.self_wake = true;
        if task.run_at < chrono::Local::now() + chrono::Duration::minutes(15) {
            task.run_at = chrono::Local::now() + chrono::Duration::minutes(15);
        }
    }
    store.upsert(task.clone())?;
    serde_json::to_string(&task).map_err(|_| "无法编码日程".into())
}

