use super::*;

pub(super) fn truncate_utf8_bytes(text: &str, max_bytes: usize) -> String {
    if text.len() <= max_bytes {
        return text.to_owned();
    }
    let mut end = max_bytes;
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    text[..end].to_owned()
}

pub(super) fn pick_option_id(options: &[Value], preferred_kinds: &[&str], prefix: &str) -> Option<String> {
    for kind in preferred_kinds {
        if let Some(id) = options.iter().find_map(|o| {
            (o.get("kind").and_then(Value::as_str) == Some(*kind))
                .then(|| o.get("optionId").and_then(Value::as_str))
                .flatten()
        }) {
            return Some(id.to_owned());
        }
    }
    options.iter().find_map(|o| {
        o.get("kind")
            .and_then(Value::as_str)
            .is_some_and(|k| k.starts_with(prefix))
            .then(|| o.get("optionId").and_then(Value::as_str))
            .flatten()
            .map(str::to_owned)
    })
}

pub(super) fn handle_session_update(
    agent_id: &str,
    params: &Value,
    blocks: &mut Vec<ContentBlock>,
    tracked_tools: &mut HashMap<String, TrackedToolCall>,
    tool_order: &mut Vec<String>,
    tool_records: &mut Vec<ToolRecord>,
    events: &async_channel::Sender<ToolEvent>,
) {
    let update = params.get("update").unwrap_or(params);
    let Some(kind) = update.get("sessionUpdate").and_then(Value::as_str) else {
        return;
    };
    match kind {
        "agent_message_chunk" | "agent_message" => {
            if let Some(text) = extract_content_text(update.get("content"))
                && !text.is_empty()
            {
                if let Some(ContentBlock::Text(existing)) = blocks.last_mut() {
                    existing.push_str(&text);
                } else {
                    blocks.push(ContentBlock::Text(text));
                }
                let _ = events.try_send(ToolEvent::Transcript(blocks.clone()));
            }
        }
        "agent_thought_chunk" | "agent_thought" => {
            if let Some(text) = extract_content_text(update.get("content"))
                && !text.is_empty()
            {
                if let Some(ContentBlock::Thinking(existing)) = blocks.last_mut() {
                    existing.push_str(&text);
                } else {
                    blocks.push(ContentBlock::Thinking(text));
                }
                let _ = events.try_send(ToolEvent::Transcript(blocks.clone()));
            }
        }
        "tool_call" | "tool_call_update" => {
            let Some(call_id) = update
                .get("toolCallId")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
            else {
                return;
            };
            let title = update
                .get("title")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty());
            let tool_kind = update
                .get("kind")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty());
            let status = update.get("status").and_then(Value::as_str);

            let first_seen = !tracked_tools.contains_key(&call_id);
            if first_seen {
                let suffix = tool_kind.or(title).unwrap_or("tool");
                let args = build_tool_arguments(update, title, tool_kind);
                let call = ToolCall {
                    id: call_id.clone(),
                    name: format!("external:{agent_id}:{suffix}"),
                    arguments: args,
                };
                tracked_tools.insert(
                    call_id.clone(),
                    TrackedToolCall {
                        call: call.clone(),
                        started_at: Instant::now(),
                        last_output: None,
                        completed: false,
                    },
                );
                tool_order.push(call_id.clone());
                blocks.push(ContentBlock::ToolCall(call.clone()));
                let _ = events.try_send(ToolEvent::Started(call));
                let _ = events.try_send(ToolEvent::Transcript(blocks.clone()));
            } else if let Some(entry) = tracked_tools.get_mut(&call_id) {
                if let Some(raw_input) = update.get("rawInput").filter(|v| !v.is_null()) {
                    entry.call.arguments = raw_input.clone();
                }
            }

            let preview = extract_tool_output_text(update);
            if let Some(entry) = tracked_tools.get_mut(&call_id) {
                if let Some(text) = &preview
                    && !text.is_empty()
                    && entry.last_output.as_deref() != Some(text.as_str())
                {
                    entry.last_output = Some(text.clone());
                    let _ = events.try_send(ToolEvent::Output {
                        call_id: call_id.clone(),
                        output: text.clone(),
                    });
                }

                if matches!(status, Some("completed" | "failed")) && !entry.completed {
                    let success = status == Some("completed");
                    entry.completed = true;
                    let result = entry
                        .last_output
                        .clone()
                        .filter(|s| !s.trim().is_empty())
                        .unwrap_or_else(|| {
                            if success {
                                "已完成".into()
                            } else {
                                "执行失败".into()
                            }
                        });
                    let record = ToolRecord {
                        nested_tools: Default::default(),
                        change: None,
                        subagent: None,
                        call: entry.call.clone(),
                        result,
                        success,
                        elapsed_ms: entry.started_at.elapsed().as_millis() as u64,
                        live_output: None,
                    };
                    if let Some(existing) = tool_records
                        .iter_mut()
                        .find(|r| r.call.id == record.call.id)
                    {
                        *existing = record.clone();
                    } else {
                        tool_records.push(record.clone());
                    }
                    upsert_tool_result_block(blocks, record.clone());
                    let _ = events.try_send(ToolEvent::Completed(record));
                    let _ = events.try_send(ToolEvent::Transcript(blocks.clone()));
                }
            }
        }
        "plan" | "plan_update" => {
            if let Some(todos) = parse_plan_entries(update.get("entries")) {
                let _ = events.try_send(ToolEvent::TodoUpdated(todos));
            }
        }
        _ => {}
    }
}

pub(super) fn build_tool_arguments(update: &Value, title: Option<&str>, kind: Option<&str>) -> Value {
    if let Some(raw_input) = update.get("rawInput").filter(|v| !v.is_null()) {
        return raw_input.clone();
    }
    let mut map = serde_json::Map::new();
    if let Some(title) = title {
        map.insert("title".into(), json!(title));
    }
    if let Some(kind) = kind {
        map.insert("kind".into(), json!(kind));
    }
    if let Some(locations) = update.get("locations").filter(|v| !v.is_null()) {
        map.insert("locations".into(), locations.clone());
    }
    Value::Object(map)
}

pub(super) fn upsert_tool_result_block(blocks: &mut Vec<ContentBlock>, record: ToolRecord) {
    if let Some(existing) = blocks
        .iter_mut()
        .find(|b| matches!(b, ContentBlock::ToolResult(r) if r.call.id == record.call.id))
    {
        *existing = ContentBlock::ToolResult(record);
    } else {
        blocks.push(ContentBlock::ToolResult(record));
    }
}

pub(super) fn extract_content_text(value: Option<&Value>) -> Option<String> {
    let value = value?;
    if let Some(s) = value.as_str() {
        return Some(s.to_owned());
    }
    if let Some(arr) = value.as_array() {
        let joined: Vec<String> = arr
            .iter()
            .filter_map(|item| extract_content_text(Some(item)))
            .filter(|s| !s.is_empty())
            .collect();
        return (!joined.is_empty()).then(|| joined.join("\n"));
    }
    let obj = value.as_object()?;
    match obj.get("type").and_then(Value::as_str) {
        Some("text") => obj.get("text").and_then(Value::as_str).map(str::to_owned),
        Some("resource") => obj
            .get("resource")
            .and_then(|r| r.get("text"))
            .and_then(Value::as_str)
            .map(str::to_owned),
        Some("resource_link") => obj.get("uri").and_then(Value::as_str).map(str::to_owned),
        _ => obj.get("text").and_then(Value::as_str).map(str::to_owned),
    }
}

pub(super) fn extract_tool_output_text(update: &Value) -> Option<String> {
    if let Some(raw_output) = update.get("rawOutput").filter(|v| !v.is_null()) {
        if let Some(text) = raw_output.as_str() {
            return Some(text.to_owned());
        }
        return Some(raw_output.to_string());
    }
    let content = update.get("content")?.as_array()?;
    let mut parts = Vec::new();
    for entry in content {
        match entry.get("type").and_then(Value::as_str) {
            Some("content") => {
                if let Some(text) = extract_content_text(entry.get("content"))
                    && !text.is_empty()
                {
                    parts.push(text);
                }
            }
            Some("diff") => {
                if let Some(path) = entry.get("path").and_then(Value::as_str) {
                    parts.push(format!("diff: {path}"));
                }
            }
            Some("terminal") => {
                if let Some(id) = entry.get("terminalId").and_then(Value::as_str) {
                    parts.push(format!("terminal: {id}"));
                }
            }
            _ => {
                if let Some(text) = extract_content_text(Some(entry))
                    && !text.is_empty()
                {
                    parts.push(text);
                }
            }
        }
    }
    (!parts.is_empty()).then(|| parts.join("\n"))
}

pub(super) fn parse_plan_entries(entries: Option<&Value>) -> Option<Vec<crate::todo::Item>> {
    let entries = entries?.as_array()?;
    let mut items = Vec::new();
    let mut has_in_progress = false;
    for entry in entries.iter().take(30) {
        let Some(content) = entry
            .get("content")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
        else {
            continue;
        };
        let status = match entry.get("status").and_then(Value::as_str) {
            Some("completed") => crate::todo::Status::Completed,
            Some("in_progress" | "inProgress") if !has_in_progress => {
                has_in_progress = true;
                crate::todo::Status::InProgress
            }
            Some("in_progress" | "inProgress") => crate::todo::Status::Pending,
            _ => crate::todo::Status::Pending,
        };
        items.push(crate::todo::Item {
            content: content.chars().take(500).collect(),
            status,
        });
    }
    Some(items)
}

pub(super) fn collect_reply_text(blocks: &[ContentBlock], tool_records: &[ToolRecord]) -> String {
    let text = blocks
        .iter()
        .filter_map(|block| match block {
            ContentBlock::Text(text) => Some(text.as_str()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("\n\n");
    if !text.trim().is_empty() {
        return text;
    }
    let done: HashSet<&str> = tool_records
        .iter()
        .filter(|r| r.success)
        .map(|r| r.call.name.as_str())
        .collect();
    if done.is_empty() {
        String::new()
    } else {
        format!("外部代理已完成 {} 个工具调用。", tool_records.len())
    }
}
