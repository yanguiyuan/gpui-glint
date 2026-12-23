use super::*;

/// `call:default_api:run_command{...}`, `<|call:...|>` tags, or DeepSeek DSML
/// `<｜DSML｜calls>` / `< | | DSML | | calls>` tags) that leaked into plain
/// assistant text instead of structured `tool_calls`.
pub(crate) fn looks_like_leaked_tool_call_text(text: &str) -> bool {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return false;
    }
    if !find_dsml_tags_outside_fences(text).is_empty() {
        return true;
    }
    let mut in_fence = false;
    for line in trimmed.lines() {
        let line = line.trim();
        if line.starts_with("```") {
            in_fence = !in_fence;
            continue;
        }
        if in_fence || line.is_empty() {
            continue;
        }
        if line.starts_with("<|call:")
            || line.starts_with("<|tool_call|>")
            || line.starts_with("<function_call>")
            || line.starts_with("<tool_call>")
        {
            return true;
        }
        if let Some(rest) = line.strip_prefix("call:default_api:") {
            let valid_name_end = rest
                .find('{')
                .filter(|&brace| {
                    brace > 0
                        && rest[..brace]
                            .bytes()
                            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
                });
            if valid_name_end.is_some() {
                return true;
            }
        }
    }
    false
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DsmlTagKind {
    Calls,
    Invoke,
    Parameter,
    Other,
}

#[derive(Clone, Debug)]
pub(super) struct DsmlTag {
    span: std::ops::Range<usize>,
    closing: bool,
    kind: DsmlTagKind,
    attrs: Vec<(String, String)>,
}

pub(super) fn is_dsml_pipe(ch: char) -> bool {
    ch == '|' || ch == '｜'
}

pub(super) fn parse_dsml_attributes(mut input: &str) -> Vec<(String, String)> {
    let mut attrs = Vec::new();
    loop {
        input = input.trim_start();
        if input.is_empty() {
            break;
        }
        let key_len = input
            .char_indices()
            .take_while(|&(_, ch)| ch.is_ascii_alphanumeric() || ch == '_' || ch == '-')
            .map(|(idx, ch)| idx + ch.len_utf8())
            .last()
            .unwrap_or(0);
        if key_len == 0 {
            break;
        }
        let key = &input[..key_len];
        input = input[key_len..].trim_start();
        let Some(rest) = input.strip_prefix('=') else {
            break;
        };
        input = rest.trim_start();
        let (val, next) = if let Some(quote) = input.chars().next().filter(|&c| c == '"' || c == '\'')
        {
            let after_open = &input[quote.len_utf8()..];
            let mut end = None;
            let mut escaped = false;
            for (idx, ch) in after_open.char_indices() {
                if escaped {
                    escaped = false;
                } else if ch == '\\' {
                    escaped = true;
                } else if ch == quote {
                    end = Some(idx);
                    break;
                }
            }
            let Some(close_idx) = end else {
                break;
            };
            (
                after_open[..close_idx].to_owned(),
                &after_open[close_idx + quote.len_utf8()..],
            )
        } else {
            let val_len = input
                .char_indices()
                .take_while(|&(_, ch)| !ch.is_whitespace())
                .map(|(idx, ch)| idx + ch.len_utf8())
                .last()
                .unwrap_or(0);
            if val_len == 0 {
                break;
            }
            (input[..val_len].to_owned(), &input[val_len..])
        };
        attrs.push((key.to_owned(), val));
        input = next;
    }
    attrs
}

pub(super) fn parse_dsml_tag(raw_tag: &str, span: std::ops::Range<usize>) -> Option<DsmlTag> {
    if raw_tag.contains('\n') || raw_tag.contains('\r') {
        return None;
    }
    let inner = raw_tag.strip_prefix('<')?.strip_suffix('>')?.trim();
    let (closing, mut rest) = if let Some(after_slash) = inner.strip_prefix('/') {
        (true, after_slash.trim_start())
    } else {
        (false, inner)
    };
    let mut leading_pipes = 0usize;
    let mut prefix_bytes = 0usize;
    for (idx, ch) in rest.char_indices() {
        if ch.is_whitespace() {
            prefix_bytes = idx + ch.len_utf8();
        } else if is_dsml_pipe(ch) {
            leading_pipes += 1;
            prefix_bytes = idx + ch.len_utf8();
        } else {
            break;
        }
    }
    if leading_pipes == 0 {
        return None;
    }
    rest = rest[prefix_bytes..].strip_prefix("DSML")?;
    let mut trailing_pipes = 0usize;
    let mut suffix_bytes = 0usize;
    for (idx, ch) in rest.char_indices() {
        if ch.is_whitespace() {
            suffix_bytes = idx + ch.len_utf8();
        } else if is_dsml_pipe(ch) {
            trailing_pipes += 1;
            suffix_bytes = idx + ch.len_utf8();
        } else {
            break;
        }
    }
    if trailing_pipes == 0 {
        return None;
    }
    rest = &rest[suffix_bytes..];
    let name_len = rest
        .char_indices()
        .take_while(|&(_, ch)| ch.is_ascii_alphanumeric() || ch == '_' || ch == '-')
        .map(|(idx, ch)| idx + ch.len_utf8())
        .last()
        .unwrap_or(0);
    if name_len == 0 {
        return None;
    }
    let tag_name = &rest[..name_len];
    let attr_str = rest[name_len..].trim().trim_end_matches('/');
    let kind = match tag_name {
        "calls" | "tool_calls" | "function_calls" => DsmlTagKind::Calls,
        "invoke" => DsmlTagKind::Invoke,
        "parameter" => DsmlTagKind::Parameter,
        _ => DsmlTagKind::Other,
    };
    Some(DsmlTag {
        span,
        closing,
        kind,
        attrs: parse_dsml_attributes(attr_str),
    })
}

pub(super) fn find_dsml_tags_outside_fences(text: &str) -> Vec<DsmlTag> {
    let mut tags = Vec::new();
    let mut in_fence = false;
    let mut offset = 0usize;
    for segment in text.split_inclusive('\n') {
        let line_start = offset;
        offset += segment.len();
        let trimmed = segment.trim();
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            in_fence = !in_fence;
            continue;
        }
        if in_fence {
            continue;
        }
        let mut cursor = 0usize;
        while let Some(rel_lt) = segment[cursor..].find('<') {
            let lt = cursor + rel_lt;
            let Some(rel_gt) = segment[lt + 1..].find('>') else {
                break;
            };
            let gt = lt + 1 + rel_gt;
            let span = (line_start + lt)..(line_start + gt + 1);
            if let Some(tag) = parse_dsml_tag(&segment[lt..=gt], span) {
                tags.push(tag);
                cursor = gt + 1;
            } else {
                cursor = lt + 1;
            }
        }
    }
    tags
}

pub(super) fn parse_dsml_parameter_value(raw: &str, string_attr: Option<&str>) -> Value {
    match string_attr {
        Some("true") => Value::String(raw.to_owned()),
        Some("false") => serde_json::from_str::<Value>(raw.trim())
            .unwrap_or_else(|_| Value::String(raw.to_owned())),
        _ => {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                Value::String(String::new())
            } else {
                match serde_json::from_str::<Value>(trimmed) {
                    Ok(v @ (Value::Number(_) | Value::Bool(_) | Value::Null | Value::Array(_) | Value::Object(_))) => v,
                    _ => Value::String(raw.to_owned()),
                }
            }
        }
    }
}

pub(super) fn parse_single_dsml_invoke(
    open_invoke: &DsmlTag,
    inner_tags: &[DsmlTag],
    text: &str,
) -> Option<crate::tools::ToolCall> {
    let name = open_invoke
        .attrs
        .iter()
        .find(|(k, _)| k == "name")
        .map(|(_, v)| v.trim().to_owned())
        .filter(|n| !n.is_empty())?;
    let mut args = serde_json::Map::new();
    let mut idx = 0usize;
    while idx < inner_tags.len() {
        let tag = &inner_tags[idx];
        if !tag.closing && tag.kind == DsmlTagKind::Parameter {
            if let Some(rel_end) = inner_tags[idx + 1..]
                .iter()
                .position(|t| t.closing && t.kind == DsmlTagKind::Parameter)
            {
                let end_idx = idx + 1 + rel_end;
                let end_tag = &inner_tags[end_idx];
                if let Some((_, param_name)) = tag.attrs.iter().find(|(k, _)| k == "name") {
                    let param_name = param_name.trim();
                    if !param_name.is_empty() {
                        let string_attr = tag
                            .attrs
                            .iter()
                            .find(|(k, _)| k == "string")
                            .map(|(_, v)| v.as_str());
                        let raw_val = &text[tag.span.end..end_tag.span.start];
                        args.insert(
                            param_name.to_owned(),
                            parse_dsml_parameter_value(raw_val, string_attr),
                        );
                    }
                }
                idx = end_idx + 1;
                continue;
            }
        }
        idx += 1;
    }
    Some(crate::tools::ToolCall {
        id: format!("dsml_{}", Uuid::new_v4()),
        name,
        arguments: Value::Object(args),
    })
}

pub(super) fn parse_dsml_invokes_in_slice(
    tags: &[DsmlTag],
    text: &str,
) -> Vec<crate::tools::ToolCall> {
    let mut calls = Vec::new();
    let mut idx = 0usize;
    while idx < tags.len() {
        let tag = &tags[idx];
        if !tag.closing && tag.kind == DsmlTagKind::Invoke {
            if let Some(rel_end) = tags[idx + 1..]
                .iter()
                .position(|t| t.closing && t.kind == DsmlTagKind::Invoke)
            {
                let end_idx = idx + 1 + rel_end;
                if let Some(call) = parse_single_dsml_invoke(tag, &tags[idx + 1..end_idx], text) {
                    calls.push(call);
                }
                idx = end_idx + 1;
                continue;
            }
        }
        idx += 1;
    }
    calls
}

/// Extracts leaked DeepSeek DSML tool call blocks (`<｜DSML｜calls>` or
/// `< | | DSML | | calls>`) from assistant text and returns `(cleaned_text, calls)`.
pub(crate) fn recover_leaked_dsml_tool_calls(
    text: &str,
) -> Option<(String, Vec<crate::tools::ToolCall>)> {
    let tags = find_dsml_tags_outside_fences(text);
    if tags.is_empty() {
        return None;
    }
    let mut calls = Vec::new();
    let mut remove_spans: Vec<std::ops::Range<usize>> = Vec::new();
    let mut idx = 0usize;
    while idx < tags.len() {
        let tag = &tags[idx];
        if !tag.closing && tag.kind == DsmlTagKind::Calls {
            if let Some(rel_end) = tags[idx + 1..]
                .iter()
                .position(|t| t.closing && t.kind == DsmlTagKind::Calls)
            {
                let end_idx = idx + 1 + rel_end;
                let batch = parse_dsml_invokes_in_slice(&tags[idx + 1..end_idx], text);
                if !batch.is_empty() {
                    remove_spans.push(tag.span.start..tags[end_idx].span.end);
                    calls.extend(batch);
                }
                idx = end_idx + 1;
                continue;
            }
        } else if !tag.closing && tag.kind == DsmlTagKind::Invoke {
            if let Some(rel_end) = tags[idx + 1..]
                .iter()
                .position(|t| t.closing && t.kind == DsmlTagKind::Invoke)
            {
                let end_idx = idx + 1 + rel_end;
                if let Some(call) = parse_single_dsml_invoke(tag, &tags[idx + 1..end_idx], text) {
                    remove_spans.push(tag.span.start..tags[end_idx].span.end);
                    calls.push(call);
                }
                idx = end_idx + 1;
                continue;
            }
        }
        idx += 1;
    }
    if calls.is_empty() {
        return None;
    }
    let mut cleaned = String::with_capacity(text.len());
    let mut cursor = 0usize;
    for span in remove_spans {
        if span.start > cursor {
            cleaned.push_str(&text[cursor..span.start]);
        }
        cursor = span.end;
    }
    if cursor < text.len() {
        cleaned.push_str(&text[cursor..]);
    }
    let cleaned = cleaned.trim().to_owned();
    Some((cleaned, calls))
}

#[allow(clippy::too_many_arguments)]
pub(super) async fn single_request_with_retry_backoffs(
    client: &Client,
    config: &Config,
    key: &str,
    messages: &mut [Value],
    thinking: Thinking,
    context: Option<&crate::tools::ToolContext>,
    include_tools: bool,
    prefix: &[crate::generation::ContentBlock],
    backoffs_ms: &[u64],
) -> Result<crate::generation::Completion, String> {
    let max_retries = backoffs_ms.len();
    let mut attempt = 0usize;
    let mut reduced = false;
    loop {
        match single_request(
            client,
            config,
            key,
            messages,
            thinking,
            context,
            include_tools,
            prefix,
        )
        .await
        {
            Ok(reply) => {
                if (attempt > 0 || reduced)
                    && let Some(context) = context
                {
                    let _ = context
                        .events
                        .try_send(crate::tools::ToolEvent::RetryStatus(None));
                }
                return Ok(reply);
            }
            Err(error) => {
                // Retry only the failed HTTP request, never the tool loop.
                // A second overflow, or no reducible content, returns the original error.
                if matches!(error, RequestError::ContextOverflow(_))
                    && !reduced
                    && !context.is_some_and(|ctx| ctx.events.is_closed())
                {
                    let emergency = ToolLoopBudget {
                        fold_payload_chars: 0,
                        keep_recent_results: 0,
                        ..Default::default()
                    };
                    if maybe_fold_old_tool_results(messages, config.protocol, None, None, emergency)
                        > 0
                    {
                        reduced = true;
                        if let Some(ctx) = context {
                            let _ = ctx
                                .events
                                .try_send(crate::tools::ToolEvent::Transcript(prefix.to_vec()));
                            let _ =
                                ctx.events
                                    .try_send(crate::tools::ToolEvent::RetryStatus(Some(
                                        "上下文已满，已缩短工具输出，正在重试…".into(),
                                    )));
                        }
                        continue;
                    }
                }
                let retry = error.retry(Duration::from_millis(
                    backoffs_ms.get(attempt).copied().unwrap_or_default(),
                ));
                let retryable = retry.is_some();
                if !retryable || attempt >= max_retries {
                    if (attempt > 0 || reduced)
                        && let Some(context) = context
                    {
                        let _ = context
                            .events
                            .try_send(crate::tools::ToolEvent::RetryStatus(None));
                    }
                    if retryable && attempt > 0 {
                        return Err(format!("已自动重试 {attempt} 次仍失败：{error}"));
                    }
                    return Err(error.to_string());
                }
                if context.is_some_and(|ctx| ctx.events.is_closed()) {
                    return Err(error.to_string());
                }
                let (delay, reason) = retry.unwrap();
                let backoff_ms = delay.as_millis() as u64;
                attempt += 1;
                tracing::warn!(
                    attempt,
                    max_retries,
                    backoff_ms,
                    error = %error,
                    "retrying transient provider request failure"
                );
                if let Some(context) = context {
                    // Roll back any partial stream output from the failed attempt.
                    let _ = context
                        .events
                        .try_send(crate::tools::ToolEvent::Transcript(prefix.to_vec()));

                    let _ = context
                        .events
                        .try_send(crate::tools::ToolEvent::RetryStatus(Some(format!(
                            "{reason}，正在自动重试 ({attempt}/{max_retries})…"
                        ))));
                }
                tokio::time::sleep(delay).await;
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) async fn single_request(
    client: &Client,
    config: &Config,
    key: &str,
    messages: &[Value],
    thinking: Thinking,
    context: Option<&crate::tools::ToolContext>,
    include_tools: bool,
    prefix: &[crate::generation::ContentBlock],
) -> Result<crate::generation::Completion, RequestError> {
    if config.kind == Kind::ChatGpt {
        return crate::chatgpt::single_request(
            client,
            config,
            messages.to_vec(),
            thinking,
            context,
            include_tools,
            prefix,
        )
        .await;
    }
    let started = std::time::Instant::now();
    let endpoint = config.endpoint()?;
    let mut body = if config.protocol == Protocol::Anthropic {
        let system: Vec<_> = messages
            .iter()
            .filter(|message| message["role"] == "system")
            .filter_map(|message| message["content"].as_str())
            .collect();
        let dialogue = merge_anthropic_dialogue(messages);
        let mut body =
            json!({"model":config.model,"messages":dialogue,"max_tokens":8192,"stream":true});
        // DeepSeek's default reasoning can consume the entire old 8K budget
        // before producing an answer. Match the budget already used for High.
        if config.model.starts_with("deepseek") && thinking != Thinking::Off {
            body["max_tokens"] = json!(32768);
        }
        if !system.is_empty() {
            body["system"] = system.join("\n\n").into();
        }
        body
    } else {
        let normalized = normalize_openai_messages(messages);
        json!({"model":config.model,"messages":normalized,"stream":true,"stream_options":{"include_usage":true}})
    };
    if include_tools && let Some(context) = context {
        body["tools"] = context.definitions(config.protocol == Protocol::Anthropic);
    }
    thinking.apply(&mut body, config.protocol);
    let mut request = client.post(endpoint).json(&body);
    if config.protocol == Protocol::Anthropic {
        request = request.header("anthropic-version", "2023-06-01");
    }
    if !key.is_empty() {
        request = if config.protocol == Protocol::Anthropic {
            let mut value =
                reqwest::header::HeaderValue::from_str(key).map_err(|_| "API Key 格式无效")?;
            value.set_sensitive(true);
            request.header("x-api-key", value)
        } else {
            request.bearer_auth(key)
        };
    }
    let mut response = request.send().await.map_err(|error| {
        if error.is_timeout() {
            RequestError::Timeout("Provider 请求超时，请稍后重试".into())
        } else if error.is_connect() {
            RequestError::Connection("无法连接 Provider，请检查地址与网络".into())
        } else {
            RequestError::Connection("Provider 网络请求失败".into())
        }
    })?;
    if response.status().is_success()
        && response
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .is_some_and(|value| value.starts_with("text/event-stream"))
    {
        let mut stream = crate::generation::StreamCompletion::default();
        let mut bytes = 0;
        let mut last_context = None;
        let mut publisher = crate::generation::StreamPublisher::default();
        let mut last_snapshot = std::time::Instant::now() - Duration::from_millis(50);
        while let Some(chunk) = response.chunk().await.map_err(response_read_error)? {
            bytes += chunk.len();
            if bytes > 4 * 1024 * 1024 {
                return Err("Provider 响应超过 4MB 限制".into());
            }
            stream.push(&chunk, started.elapsed().as_millis() as u64)?;
            if let Some(context) = context {
                let used = stream.context_tokens();
                if used.is_some() && used != last_context {
                    last_context = used;
                    let _ = context
                        .events
                        .try_send(crate::tools::ToolEvent::ContextUsage {
                            provider_id: config.id,
                            model: config.model.clone(),
                            used_tokens: used,
                            capacity_tokens: None,
                        });
                }
                if !stream.ended && last_snapshot.elapsed() >= Duration::from_millis(50) {
                    publisher.publish(&context.events, prefix, stream.text_parts(), || {
                        stream.snapshot()
                    });
                    last_snapshot = std::time::Instant::now();
                }
            }
            if stream.ended {
                break;
            }
        }
        if let Some(context) = context {
            publisher.publish(&context.events, prefix, stream.text_parts(), || {
                stream.snapshot()
            });
        }
        return stream.finish_request(started.elapsed().as_millis() as u64);
    }
    let parsed = response_json(response, key).await?;
    if let Some(context) = context {
        let mut received = prefix.to_vec();
        if config.protocol == Protocol::Anthropic {
            received.extend(crate::generation::anthropic_blocks(&parsed["content"]));
        } else {
            let message = &parsed["choices"][0]["message"];
            if let Some(text) = message["reasoning_content"]
                .as_str()
                .filter(|text| !text.is_empty())
            {
                received.push(crate::generation::ContentBlock::Thinking(text.into()));
            }
            if let Some(text) = message["content"].as_str().filter(|text| !text.is_empty()) {
                received.push(crate::generation::ContentBlock::Text(text.into()));
            }
        }
        let _ = context
            .events
            .try_send(crate::tools::ToolEvent::Transcript(received));
    }
    let stop = if config.protocol == Protocol::Anthropic {
        parsed["stop_reason"].as_str()
    } else {
        parsed["choices"][0]["finish_reason"].as_str()
    };
    if let Some(error) = crate::generation::stop_error(stop) {
        return Err(error.into());
    }
    let mut metrics = crate::generation::Metrics::default();
    metrics.usage(&parsed["usage"]);
    let stats = metrics.finish(started.elapsed().as_millis() as u64);
    if config.protocol == Protocol::Anthropic {
        let text = parsed["content"]
            .as_array()
            .ok_or("Provider 未返回 Anthropic 文本内容")?
            .iter()
            .filter(|part| part["type"] == "text")
            .filter_map(|part| part["text"].as_str())
            .collect::<Vec<_>>()
            .join("\n");
        let decoded = crate::tools::decode_calls(&parsed["content"], true)?;
        let tool_calls = decoded.calls;
        let mut raw_content = parsed["content"].clone();
        if let Some(parts) = raw_content.as_array_mut() {
            for part in parts {
                if part["id"]
                    .as_str()
                    .is_some_and(|id| decoded.errors.contains_key(id))
                {
                    part["input"] = json!({});
                }
            }
        }
        return if text.trim().is_empty() && tool_calls.is_empty() {
            Err(crate::generation::empty_reply_error(
                stop,
                parsed["content"]
                    .as_array()
                    .is_some_and(|blocks| blocks.iter().any(|block| block["type"] == "thinking")),
            )
            .into())
        } else {
            Ok(crate::generation::Completion {
                text,
                stats,
                tool_calls,
                blocks: crate::generation::anthropic_blocks(&raw_content),
                argument_errors: decoded.errors,
                raw_content,
                ..Default::default()
            })
        };
    }
    let message = &parsed["choices"][0]["message"];
    let text = message["content"]
        .as_str()
        .map(str::to_owned)
        .or_else(|| {
            message["content"].as_array().map(|parts| {
                parts
                    .iter()
                    .filter_map(|part| part["text"].as_str())
                    .collect::<Vec<_>>()
                    .join("\n")
            })
        })
        .or_else(|| message["refusal"].as_str().map(str::to_owned));
    let text = text.unwrap_or_default();
    let decoded = crate::tools::decode_calls(message, false)?;
    let tool_calls = decoded.calls;
    if text.trim().is_empty() && tool_calls.is_empty() {
        return Err(crate::generation::empty_reply_error(
            stop,
            message["reasoning_content"]
                .as_str()
                .is_some_and(|value| !value.is_empty()),
        )
        .into());
    }
    let mut blocks = Vec::new();
    if let Some(reasoning) = message["reasoning_content"]
        .as_str()
        .filter(|text| !text.is_empty())
    {
        blocks.push(crate::generation::ContentBlock::Thinking(reasoning.into()));
    }
    if !text.is_empty() {
        blocks.push(crate::generation::ContentBlock::Text(text.clone()));
    }
    blocks.extend(
        tool_calls
            .iter()
            .cloned()
            .map(crate::generation::ContentBlock::ToolCall),
    );
    Ok(crate::generation::Completion {
        blocks,
        text,
        stats,
        tool_calls,
        argument_errors: decoded.errors,
        reasoning: message["reasoning_content"].as_str().unwrap_or("").into(),
        ..Default::default()
    })
}

pub(super) fn response_read_error(error: reqwest::Error) -> RequestError {
    if error.is_timeout() {
        RequestError::Timeout(
            "读取 Provider 响应超时：等待后续数据超时，请检查网络或 Provider 状态".into(),
        )
    } else {
        RequestError::Interrupted(
            "读取 Provider 响应失败：连接中断或响应不完整，请检查网络或 Provider 状态".into(),
        )
    }
}

pub(super) const FOLDED_TOOL_RESULT_PREFIX: &str = "[早期工具结果已折叠";

fn structured_json_skeleton(text: &str) -> Option<String> {
    let trimmed = text.trim();
    if !(trimmed.starts_with('{') || trimmed.starts_with('[')) {
        return None;
    }
    let value = serde_json::from_str::<Value>(trimmed).ok()?;
    if let Some(arr) = value.as_array() {
        return Some(format!("JSON数组(len={})", arr.len()));
    }
    let obj = value.as_object()?;
    // Preserve skill identity + section headings when folding skill_read output
    // so the model remembers which skill/sections were already loaded.
    if let (Some(name), Some(path), Some(content)) = (
        obj.get("name").and_then(Value::as_str),
        obj.get("path").and_then(Value::as_str),
        obj.get("content").and_then(Value::as_str),
    ) && (obj.contains_key("skill_root") || obj.contains_key("total_lines"))
    {
        let mut meta = vec![format!("skill={name}"), format!("path={path}")];
        if let Some(total) = obj.get("total_lines").and_then(Value::as_u64) {
            meta.push(format!("total_lines={total}"));
        }
        if let Some(next_line) = obj.get("next_line").and_then(Value::as_u64) {
            meta.push(format!("next_line={next_line}"));
        }
        let headings: Vec<String> = if let Some(sections) = obj.get("sections").and_then(Value::as_array) {
            sections
                .iter()
                .filter_map(|s| {
                    let title = s.get("title")?.as_str()?;
                    Some(title.to_owned())
                })
                .take(10)
                .collect()
        } else {
            content
                .lines()
                .filter_map(|line| {
                    let body = line.split_once(": ").map(|(_, r)| r).unwrap_or(line).trim_start();
                    let hashes = body.bytes().take_while(|&b| b == b'#').count();
                    if (1..=3).contains(&hashes) {
                        body[hashes..].strip_prefix(' ').map(|t| t.trim().to_owned())
                    } else {
                        None
                    }
                })
                .filter(|t| !t.is_empty())
                .take(10)
                .collect()
        };
        if !headings.is_empty() {
            meta.push(format!("sections=[{}]", headings.join(" | ")));
        }
        return Some(format!("已加载技能摘要({})", meta.join(", ")));
    }

    let mut keys = Vec::new();
    for (k, v) in obj.iter().take(12) {
        if let Some(arr) = v.as_array() {
            keys.push(format!("{k}[{}]", arr.len()));
        } else {
            keys.push(k.clone());
        }
    }
    let mut extras = Vec::new();
    for key in [
        "status",
        "total",
        "all_total",
        "offset",
        "limit",
        "next_offset",
        "next_line",
        "has_more",
        "counts",
        "next",
    ] {
        if let Some(val) = obj.get(key)
            && !val.is_null()
        {
            let compact = compact_chars(&val.to_string(), 120);
            extras.push(format!("{key}={compact}"));
        }
    }
    let mut summary = format!("JSON骨架 keys=[{}]", keys.join(","));
    if !extras.is_empty() {
        summary.push_str(&format!(" {}", extras.join(" ")));
    }
    Some(compact_chars(&summary, 320))
}

fn structured_command_skeleton(text: &str) -> Option<String> {
    let trimmed = text.trim();
    if !trimmed.starts_with("exit: ") {
        return None;
    }
    let mut lines = trimmed.lines();
    let exit_line = lines.next().unwrap_or("").trim();
    let mut total_lines = 1usize;
    let mut error_lines = Vec::new();
    for line in lines {
        total_lines += 1;
        if error_lines.len() < 3 {
            let lower = line.to_lowercase();
            if lower.contains("error")
                || lower.contains("failed")
                || lower.contains("panic")
                || lower.contains("exception")
                || lower.contains("unauthorized")
                || lower.contains("401")
                || lower.contains("403")
            {
                let clean = compact_chars(line.trim(), 100);
                if !clean.is_empty() {
                    error_lines.push(clean);
                }
            }
        }
    }
    if error_lines.is_empty() {
        Some(format!("命令输出({exit_line}, 共 {total_lines} 行)"))
    } else {
        Some(compact_chars(
            &format!(
                "命令输出({exit_line}, 共 {total_lines} 行, 关键错误: {})",
                error_lines.join(" | ")
            ),
            280,
        ))
    }
}

pub(super) fn format_folded_tool_result(text: &str, head_chars: usize) -> String {
    let char_len = text.chars().count();
    let trimmed = text.trim();
    let skeleton = structured_json_skeleton(trimmed).or_else(|| structured_command_skeleton(trimmed));
    // Keep the trailing error/exit status as well as the start of the output.
    let excerpt_budget = if let Some(ref skel) = skeleton {
        head_chars.saturating_sub(skel.chars().count().min(head_chars / 2))
    } else {
        head_chars
    };
    let head: String = trimmed.chars().take(excerpt_budget.div_ceil(2)).collect();
    let tail: String = trimmed
        .chars()
        .rev()
        .take(excerpt_budget / 2)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    if let Some(skel) = skeleton {
        format!("{FOLDED_TOOL_RESULT_PREFIX}，原长 {char_len} 字符，{skel}，首尾节选：{head}…{tail}]")
    } else {
        format!("{FOLDED_TOOL_RESULT_PREFIX}，原长 {char_len} 字符，首尾节选：{head}…{tail}]")
    }
}

pub(super) fn maybe_fold_old_tool_results(
    messages: &mut [Value],
    protocol: Protocol,
    used_tokens: Option<u64>,
    capacity_tokens: Option<u64>,
    budget: ToolLoopBudget,
) -> usize {
    let near_window_limit = used_tokens.zip(capacity_tokens).is_some_and(|(used, cap)| {
        cap > 0 && (used as u128) * 100 >= (cap as u128) * (budget.fold_context_percent as u128)
    });
    // Character budget for tool payloads only. This is a soft guard, never
    // reported as measured token usage. Keep the existing cap for unknown models.
    let limit = capacity_tokens
        .filter(|cap| *cap > 0)
        .map_or(budget.fold_payload_chars, |cap| {
            budget.fold_payload_chars.min(cap as usize)
        });
    let mut slots = Vec::new();
    for message in messages {
        match protocol {
            Protocol::OpenAi if message["role"] == "tool" => {
                if let Some(Value::String(text)) = message.get_mut("content") {
                    slots.push(text);
                }
            }
            Protocol::Anthropic if message["role"] == "user" => {
                if let Some(Value::Array(parts)) = message.get_mut("content") {
                    for part in parts {
                        if part["type"] == "tool_result"
                            && let Some(Value::String(text)) = part.get_mut("content")
                        {
                            slots.push(text);
                        }
                    }
                }
            }
            _ => {}
        }
    }
    let mut total: usize = slots.iter().map(|text| text.chars().count()).sum();
    if !near_window_limit && total < limit {
        return 0;
    }
    let older = slots.len().saturating_sub(budget.keep_recent_results);
    let mut folded = 0;
    for (index, text) in slots.into_iter().enumerate() {
        if index >= older && total <= limit {
            break;
        }
        // Previously shortened recent results can still be large. They may
        // need a second reduction after overflow or when they become old.
        let len = text.chars().count();
        if len <= budget.fold_min_chars {
            continue;
        }
        // Preserve as much of recent results as fits, including trailing status.
        let keep = if index < older {
            budget.fold_head_chars
        } else {
            limit
                .saturating_sub(total - len)
                .saturating_sub(64)
                .max(budget.fold_head_chars)
        };
        let summary = format_folded_tool_result(text, keep);
        let shortened = summary.chars().count();
        if shortened < len {
            total -= len - shortened;
            *text = summary;
            folded += 1;
        }
    }
    folded
}

pub(super) fn insert_leading_system(messages: &mut Vec<Value>, content: String) {
    let index = messages
        .iter()
        .take_while(|message| message["role"] == "system")
        .count();
    messages.insert(index, json!({"role": "system", "content": content}));
}

pub(super) fn normalize_openai_messages(messages: &[Value]) -> Vec<Value> {
    let mut system = Vec::new();
    let mut rest = Vec::new();
    for message in messages {
        if message["role"] == "system" {
            system.push(message.clone());
        } else {
            rest.push(message.clone());
        }
    }
    system.extend(rest);
    system
}

pub(super) fn anthropic_content_blocks(content: &Value) -> Vec<Value> {
    match content {
        Value::Array(items) => items.clone(),
        Value::String(text) if !text.is_empty() => vec![json!({"type": "text", "text": text})],
        _ => Vec::new(),
    }
}

pub(super) fn merge_anthropic_dialogue(messages: &[Value]) -> Vec<Value> {
    let mut dialogue: Vec<Value> = Vec::new();
    for message in messages {
        if message["role"] == "system" {
            continue;
        }
        if message["role"] == "user"
            && dialogue
                .last()
                .is_some_and(|prev| prev["role"] == "user")
        {
            let prev = dialogue.last_mut().unwrap();
            let mut merged = anthropic_content_blocks(&prev["content"]);
            merged.extend(anthropic_content_blocks(&message["content"]));
            prev["content"] = Value::Array(merged);
        } else {
            dialogue.push(message.clone());
        }
    }
    dialogue
}

pub(super) fn sanitize_error_detail(raw: &str, api_key: &str) -> String {
    let mut text = raw.to_owned();
    if !api_key.is_empty() {
        text = text.replace(api_key, "[REDACTED]");
    }
    let mut redacted = String::with_capacity(text.len());
    for (idx, token) in text.split_whitespace().enumerate() {
        if idx > 0 {
            redacted.push(' ');
        }
        let cleaned = token.trim_matches(|c: char| matches!(c, '"' | '\'' | ',' | ';' | ')' | '('));
        let looks_like_secret = cleaned.starts_with("sk-") && cleaned.len() >= 16;
        if looks_like_secret {
            redacted.push_str("[REDACTED]");
        } else {
            redacted.push_str(token);
        }
    }
    compact_chars(redacted.trim(), 320)
}

pub(super) fn extract_http_error_detail(parsed: &Value, bytes: &[u8], api_key: &str) -> Option<String> {
    let code = parsed["error"]["code"]
        .as_str()
        .or_else(|| parsed["error"]["type"].as_str())
        .or_else(|| parsed["code"].as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let message = parsed["error"]["message"]
        .as_str()
        .or_else(|| parsed["error"].as_str())
        .or_else(|| parsed["message"].as_str())
        .or_else(|| parsed["detail"].as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty());

    let raw = match (code, message) {
        (Some(code), Some(message)) if !message.contains(code) => format!("{code}: {message}"),
        (_, Some(message)) => message.to_owned(),
        (Some(code), None) => code.to_owned(),
        (None, None) => {
            let fallback = String::from_utf8_lossy(bytes);
            let trimmed = fallback.trim();
            if trimmed.is_empty() {
                return None;
            }
            trimmed.to_owned()
        }
    };
    let sanitized = sanitize_error_detail(&raw, api_key);
    (!sanitized.is_empty()).then_some(sanitized)
}

pub(super) async fn response_json(
    mut response: reqwest::Response,
    api_key: &str,
) -> Result<Value, RequestError> {
    let status = response.status();
    let retry_after = transport::retry_after(response.headers());
    // Bound the response body, including chunked responses without Content-Length.
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(response_read_error)? {
        if bytes.len() + chunk.len() > 4 * 1024 * 1024 {
            return Err("Provider 响应超过 4MB 限制".into());
        }
        bytes.extend_from_slice(&chunk);
    }
    let parsed: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    if !status.is_success() {
        let code = status.as_u16();
        if code == 429 && transport::quota_exhausted(&parsed) {
            return Err("HTTP 429：额度已用尽，请检查账户额度".into());
        }
        let http = |message| RequestError::Http {
            status,
            retry_after,
            message,
        };
        if matches!(code, 401 | 403) {
            tracing::warn!(status = code, "provider request rejected due to auth error");
            return Err(http(format!(
                "HTTP {code}：认证失败，请检查 API Key 与访问权限"
            )));
        }
        let detail = extract_http_error_detail(&parsed, &bytes, api_key);
        tracing::warn!(
            status = code,
            detail = detail.as_deref().unwrap_or(""),
            "provider request returned HTTP error"
        );
        if matches!(code, 400 | 413 | 422) && transport::context_overflow(&parsed) {
            let reason = detail.unwrap_or_else(|| "上下文已满，请压缩会话后重试".into());
            return Err(RequestError::ContextOverflow(format!("HTTP {code}：{reason}")));
        }
        if code == 400 {
            if let Some(detail) = detail {
                return Err(http(format!("HTTP 400：{detail}")));
            }
            return Err(http("HTTP 400：请求参数错误，请检查模型与上下文".into()));
        }
        let explanation = match code {
            404 => "接口或模型不存在，请检查 Base URL 和模型 ID",
            429 => "请求受限，请检查额度或稍后重试",
            _ => "服务返回错误，请检查 Provider 状态",
        };
        return Err(http(format!("HTTP {code}：{explanation}")));
    }
    Ok(parsed)
}

