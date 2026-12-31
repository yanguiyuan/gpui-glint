use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Observed streaming time per thinking block; tool and answer time are excluded.
#[derive(Default)]
pub struct ThinkingTimings {
    finished: std::collections::BTreeMap<usize, u64>,
    active: Option<(usize, std::time::Instant)>,
}

impl ThinkingTimings {
    pub fn observe(&mut self, blocks: &[ContentBlock]) {
        self.observe_at(blocks, std::time::Instant::now());
    }

    fn observe_at(&mut self, blocks: &[ContentBlock], now: std::time::Instant) {
        let next = blocks
            .len()
            .checked_sub(1)
            .filter(|index| matches!(blocks[*index], ContentBlock::Thinking(_)));
        if self.active.as_ref().map(|(index, _)| *index) == next {
            return;
        }
        self.finish_at(now);
        if let Some(index) = next.filter(|index| !self.finished.contains_key(index)) {
            self.active = Some((index, now));
        }
    }

    fn finish_at(&mut self, now: std::time::Instant) {
        if let Some((index, started)) = self.active.take() {
            self.finished
                .insert(index, now.duration_since(started).as_millis() as u64);
        }
    }

    pub fn finish(&mut self) {
        self.finish_at(std::time::Instant::now());
    }

    pub fn snapshot(&self) -> std::collections::BTreeMap<usize, u64> {
        let mut result = self.finished.clone();
        if let Some((index, started)) = self.active {
            result.insert(index, started.elapsed().as_millis() as u64);
        }
        result
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct GenerationStats {
    pub input_tokens: Option<u64>,
    pub output_tokens: Option<u64>,
    /// Occupancy of the final request, separate from cumulative turn billing.
    #[serde(default)]
    pub context_tokens: Option<u64>,
    #[serde(default)]
    pub context_window: Option<u64>,
    pub elapsed_ms: u64,
    pub first_token_ms: Option<u64>,
    pub generation_ms: Option<u64>,
}

impl GenerationStats {
    pub fn output_tps(&self) -> Option<f64> {
        let duration = self.generation_ms.unwrap_or(self.elapsed_ms);
        match (self.output_tokens, duration) {
            (Some(tokens), duration) if duration > 0 => {
                Some(tokens as f64 * 1000. / duration as f64)
            }
            _ => None,
        }
    }

    pub fn caption(&self) -> String {
        let mut parts = Vec::new();
        if let Some(tokens) = self.output_tokens {
            parts.push(format!("输出 {tokens} tokens"));
        }
        if let Some(rate) = self.output_tps() {
            parts.push(format!(
                "{} {rate:.1} tokens/s",
                if self.generation_ms.is_some() {
                    "生成"
                } else {
                    "均速"
                }
            ));
        }
        if let Some(first) = self.first_token_ms {
            parts.push(format!("首个输出 {:.2}s", first as f64 / 1000.));
        }
        parts.push(format!("总耗时 {:.2}s", self.elapsed_ms as f64 / 1000.));
        parts.join(" · ")
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum ContentBlock {
    Text(String),
    Thinking(String),
    ToolCall(crate::tools::ToolCall),
    ToolResult(crate::tools::ToolRecord),
}

/// Text-only snapshots can be appended in place. Providers may also replace or
/// reorder content, so verify the old text before sending a dependent event.
#[derive(Default)]
pub(crate) struct StreamPublisher {
    previous: Option<Vec<(bool, String)>>,
}

impl StreamPublisher {
    pub fn publish(
        &mut self,
        events: &async_channel::Sender<crate::tools::ToolEvent>,
        prefix: &[ContentBlock],
        parts: Option<Vec<(bool, &str)>>,
        snapshot: impl FnOnce() -> Vec<ContentBlock>,
    ) {
        use crate::tools::ToolEvent;
        if let (Some(old), Some(new)) = (&mut self.previous, &parts)
            && old.len() == new.len()
            && old.iter().zip(new).all(|((kind, prior), (next, text))| {
                kind == next && text.starts_with(prior.as_str())
            })
        {
            for (offset, ((_, prior), (_, text))) in old.iter_mut().zip(new).enumerate() {
                let suffix = &text[prior.len()..];
                if !suffix.is_empty() {
                    prior.push_str(suffix);
                    let _ = events.try_send(ToolEvent::TranscriptAppend {
                        index: prefix.len() + offset,
                        suffix: suffix.to_owned(),
                    });
                }
            }
            return;
        }
        self.previous = parts.map(|v| {
            v.into_iter()
                .map(|(kind, text)| (kind, text.to_owned()))
                .collect()
        });
        let mut blocks = prefix.to_vec();
        blocks.extend(snapshot());
        let _ = events.try_send(ToolEvent::Transcript(blocks));
    }
}

pub(crate) fn append_transcript(blocks: &mut [ContentBlock], index: usize, suffix: &str) {
    if let Some(ContentBlock::Text(text) | ContentBlock::Thinking(text)) = blocks.get_mut(index) {
        text.push_str(suffix);
    }
}

/// Close every outstanding invocation on cancellation or response failure.
/// Never turn an uncertain, already-started command into a claim of non-execution.
pub fn close_unfinished_tools(
    blocks: &mut Vec<ContentBlock>,
    records: &mut Vec<crate::tools::ToolRecord>,
    reason: &str,
) {
    let completed: std::collections::HashSet<_> = blocks
        .iter()
        .filter_map(|b| match b {
            ContentBlock::ToolResult(r) if r.result != "执行中…" => Some(r.call.id.clone()),
            _ => None,
        })
        .collect();
    let mut calls: Vec<_> = blocks
        .iter()
        .filter_map(|b| match b {
            ContentBlock::ToolCall(c) if !completed.contains(&c.id) => Some(c.clone()),
            _ => None,
        })
        .collect();
    for r in records.iter() {
        if !completed.contains(&r.call.id) && !calls.iter().any(|c| c.id == r.call.id) {
            calls.push(r.call.clone());
        }
    }
    for call in calls {
        let index = if let Some(i) = records.iter().position(|r| r.call.id == call.id) {
            i
        } else {
            records.push(crate::tools::rejected(
                call.clone(),
                format!("未执行：回复在工具参数生成阶段中断。{reason}"),
            ));
            records.len() - 1
        };
        let record = &mut records[index];
        if record.result == "执行中…" {
            let output = record.live_output.take().unwrap_or_default();
            record.result = format!(
                "调用已中断：{reason}。执行结果尚未确认，请先核对实际状态。{}",
                if output.is_empty() {
                    String::new()
                } else {
                    format!("\n最后输出：\n{output}")
                }
            );
            record.success = false;
        }
        if let Some(block) = blocks
            .iter_mut()
            .find(|b| matches!(b,ContentBlock::ToolResult(r) if r.call.id==call.id))
        {
            *block = ContentBlock::ToolResult(record.clone());
        } else {
            blocks.push(ContentBlock::ToolResult(record.clone()));
        }
    }
}

fn push_json_str(slot: &mut Value, part: &str) {
    if let Value::String(existing) = slot {
        existing.push_str(part);
    } else {
        *slot = Value::String(part.to_owned());
    }
}

#[derive(Clone)]
enum StreamPart {
    Text(String),
    Thinking(String),
    Tool(usize),
}

pub fn anthropic_blocks(content: &Value) -> Vec<ContentBlock> {
    content
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|block| match block["type"].as_str()? {
            "text" => Some(ContentBlock::Text(block["text"].as_str()?.into())),
            "thinking" => block["thinking"]
                .as_str()
                .filter(|text| !text.trim().is_empty())
                .map(|text| ContentBlock::Thinking(text.into())),
            "tool_use" => Some(ContentBlock::ToolCall(crate::tools::ToolCall {
                id: block["id"].as_str()?.into(),
                name: block["name"].as_str()?.into(),
                arguments: block["input"].clone(),
            })),
            _ => None,
        })
        .collect()
}

#[derive(Debug, Default)]
pub struct Completion {
    /// Last applied steering boundary, even if UI events have not been drained yet.
    pub steering_boundary: Option<usize>,
    pub blocks: Vec<ContentBlock>,
    pub text: String,
    pub stats: GenerationStats,
    pub tool_calls: Vec<crate::tools::ToolCall>,
    pub argument_errors: std::collections::HashMap<String, String>,
    pub tool_records: Vec<crate::tools::ToolRecord>,
    pub raw_content: Value,
    pub reasoning: String,
    pub external_session_id: Option<String>,
    pub discovered_models: Option<(
        Vec<crate::external_agent::ExternalModelOption>,
        Option<String>,
    )>,
}

#[derive(Default)]
pub struct Metrics {
    pub input_tokens: Option<u64>,
    pub output_tokens: Option<u64>,
    pub reasoning_tokens: Option<u64>,
    context_input_tokens: Option<u64>,
    context_window: Option<u64>,
    first_output: Option<u64>,
    last_output: Option<u64>,
    output_updates: usize,
}

impl Metrics {
    pub fn output(&mut self, elapsed_ms: u64) {
        self.first_output.get_or_insert(elapsed_ms);
        self.last_output = Some(elapsed_ms);
        self.output_updates += 1;
    }

    pub fn usage(&mut self, value: &Value) {
        if let Some(input) = value["prompt_tokens"]
            .as_u64()
            .or(value["input_tokens"].as_u64())
            .or(value["inputTokens"].as_u64())
        {
            self.input_tokens = Some(input);
            self.context_input_tokens = Some(
                input
                    .saturating_add(value["cache_read_input_tokens"].as_u64().unwrap_or(0))
                    .saturating_add(value["cache_creation_input_tokens"].as_u64().unwrap_or(0)),
            );
        }
        if let Some(output) = value["completion_tokens"]
            .as_u64()
            .or(value["output_tokens"].as_u64())
            .or(value["outputTokens"].as_u64())
        {
            self.output_tokens = Some(output);
        }
        if let Some(reasoning) = value["completion_tokens_details"]["reasoning_tokens"]
            .as_u64()
            .or(value["output_tokens_details"]["reasoning_tokens"].as_u64())
            .or(value["reasoning_tokens"].as_u64())
        {
            self.reasoning_tokens = Some(reasoning);
        }
    }

    pub(crate) fn usage_summary(&self) -> Option<String> {
        let mut parts = Vec::new();
        if let Some(input) = self.input_tokens {
            parts.push(format!("输入 {input}"));
        }
        if let Some(output) = self.output_tokens {
            if let Some(reasoning) = self.reasoning_tokens.filter(|r| *r > 0) {
                parts.push(format!("输出 {output}（含思考 {reasoning}）"));
            } else {
                parts.push(format!("输出 {output}"));
            }
        }
        (!parts.is_empty()).then(|| parts.join("，"))
    }

    pub fn context_tokens(&self) -> Option<u64> {
        self.context_input_tokens
            .zip(self.output_tokens)
            .map(|(input, output)| input.saturating_add(output))
    }

    pub fn set_context_window(&mut self, capacity: Option<u64>) {
        if let Some(capacity) = capacity.filter(|capacity| *capacity > 0) {
            self.context_window = Some(capacity);
        }
    }

    pub fn finish(self, elapsed_ms: u64) -> GenerationStats {
        let generation_ms = match (self.first_output, self.last_output) {
            (Some(first), Some(last)) if self.output_updates > 1 && last > first => {
                Some(last - first)
            }
            _ => None,
        };
        GenerationStats {
            input_tokens: self.input_tokens,
            output_tokens: self.output_tokens,
            context_tokens: self.context_tokens(),
            context_window: self.context_window,
            elapsed_ms,
            first_token_ms: self.first_output,
            generation_ms,
        }
    }
}

pub(crate) fn openai_reasoning_text(container: &Value) -> Option<std::borrow::Cow<'_, str>> {
    if let Some(text) = container["reasoning_content"]
        .as_str()
        .filter(|text| !text.is_empty())
    {
        return Some(std::borrow::Cow::Borrowed(text));
    }
    if let Some(text) = container["reasoning"]
        .as_str()
        .filter(|text| !text.is_empty())
    {
        return Some(std::borrow::Cow::Borrowed(text));
    }
    let details = container["reasoning_details"].as_array()?;
    let mut joined = String::new();
    for item in details {
        if item["type"].as_str() == Some("reasoning.encrypted") {
            continue;
        }
        if let Some(text) = item["text"]
            .as_str()
            .or_else(|| item["summary"].as_str())
            .filter(|text| !text.is_empty())
        {
            joined.push_str(text);
        }
    }
    (!joined.is_empty()).then_some(std::borrow::Cow::Owned(joined))
}

/// Newline/event framing is decoded after assembling complete byte lines, so
/// arbitrary network chunks cannot split UTF-8 characters in JSON payloads.
#[derive(Default)]
pub struct StreamCompletion {
    stop_reason: Option<String>,
    order: Vec<StreamPart>,
    blocks: std::collections::BTreeMap<usize, Value>,
    inputs: std::collections::HashMap<usize, String>,
    calls: std::collections::BTreeMap<usize, Value>,
    reasoning: String,
    pending: Vec<u8>,
    data: Vec<String>,
    text: String,
    metrics: Metrics,
    finished: bool,
    pub ended: bool,
}

impl StreamCompletion {
    pub fn context_tokens(&self) -> Option<u64> {
        self.metrics.context_tokens()
    }

    pub fn push(&mut self, bytes: &[u8], elapsed_ms: u64) -> Result<(), String> {
        // Scan each chunk once. Only an incomplete line crosses chunk boundaries.
        for part in bytes.split_inclusive(|byte| *byte == b'\n') {
            if !part.ends_with(b"\n") {
                self.pending.extend_from_slice(part);
                break;
            }
            let bytes = if self.pending.is_empty() {
                part
            } else {
                self.pending.extend_from_slice(part);
                &self.pending[..]
            };
            let line = std::str::from_utf8(bytes)
                .map_err(|_| "Provider 返回了无效 UTF-8 流")?
                .trim_end_matches(['\r', '\n']);
            if line.is_empty() {
                self.flush(elapsed_ms)?;
                if self.ended {
                    self.pending.clear();
                    break;
                }
            } else if let Some(data) = line.strip_prefix("data:") {
                self.data
                    .push(data.strip_prefix(' ').unwrap_or(data).to_owned());
            }
            self.pending.clear();
        }
        Ok(())
    }

    fn append_part(&mut self, text: &str, thinking: bool) {
        if text.is_empty() {
            return;
        }
        match (self.order.last_mut(), thinking) {
            (Some(StreamPart::Text(previous)), false)
            | (Some(StreamPart::Thinking(previous)), true) => previous.push_str(text),
            _ => self.order.push(if thinking {
                StreamPart::Thinking(text.into())
            } else {
                StreamPart::Text(text.into())
            }),
        }
    }

    pub(crate) fn text_parts(&self) -> Option<Vec<(bool, &str)>> {
        if !self.blocks.is_empty() {
            return self
                .blocks
                .values()
                .map(|block| match block["type"].as_str()? {
                    "text" => Some((false, block["text"].as_str()?)),
                    "thinking" => Some((
                        true,
                        block["thinking"]
                            .as_str()
                            .filter(|s| !s.trim().is_empty())?,
                    )),
                    _ => None,
                })
                .collect();
        }
        self.order
            .iter()
            .map(|part| match part {
                StreamPart::Text(text) => Some((false, text.as_str())),
                StreamPart::Thinking(text) if !text.trim().is_empty() => {
                    Some((true, text.as_str()))
                }
                _ => None,
            })
            .collect()
    }

    pub fn snapshot(&self) -> Vec<ContentBlock> {
        if !self.blocks.is_empty() {
            return anthropic_blocks(&Value::Array(self.blocks.values().cloned().collect()));
        }
        self.order
            .iter()
            .filter_map(|part| match part {
                StreamPart::Text(text) => Some(ContentBlock::Text(text.clone())),
                StreamPart::Thinking(text) => {
                    (!text.trim().is_empty()).then(|| ContentBlock::Thinking(text.clone()))
                }
                StreamPart::Tool(index) => self.calls.get(index).map(|call| {
                    ContentBlock::ToolCall(crate::tools::ToolCall {
                        id: call["id"].as_str().unwrap_or("").into(),
                        name: call["function"]["name"].as_str().unwrap_or("").into(),
                        arguments: serde_json::from_str(
                            call["function"]["arguments"].as_str().unwrap_or("{}"),
                        )
                        .unwrap_or(Value::Null),
                    })
                }),
            })
            .collect()
    }

    fn flush(&mut self, elapsed_ms: u64) -> Result<(), String> {
        if self.data.is_empty() {
            return Ok(());
        }
        let data = std::mem::take(&mut self.data).join("\n");
        if data == "[DONE]" {
            self.finished = true;
            self.ended = true;
            return Ok(());
        }
        let event: Value =
            serde_json::from_str(&data).map_err(|_| "Provider 返回了无效的流事件")?;
        if event.get("error").is_some() || event["type"] == "error" {
            return Err("Provider 返回流错误，回复尚未完成".into());
        }
        self.metrics.usage(&event["usage"]);
        let index = event["index"].as_u64().unwrap_or(0) as usize;
        match event["type"].as_str() {
            Some("content_block_start") => {
                self.blocks.insert(index, event["content_block"].clone());
            }
            Some("message_start") => self.metrics.usage(&event["message"]["usage"]),
            Some("message_delta") => {
                self.metrics.usage(&event["usage"]);
                if let Some(reason) = event["delta"]["stop_reason"].as_str() {
                    self.stop_reason = Some(reason.into());
                }
            }
            Some("message_stop") => {
                self.finished = true;
                self.ended = true;
            }
            Some("content_block_delta") => {
                if let Some(partial) = event["delta"]["partial_json"].as_str() {
                    self.inputs.entry(index).or_default().push_str(partial);
                }
                if let Some(text) = event["delta"]["text"]
                    .as_str()
                    .filter(|text| !text.is_empty())
                {
                    self.metrics.output(elapsed_ms);
                    self.text.push_str(text);
                    let block = self
                        .blocks
                        .entry(index)
                        .or_insert_with(|| serde_json::json!({"type":"text","text":""}));
                    push_json_str(&mut block["text"], text);
                } else if event["delta"]["thinking"]
                    .as_str()
                    .is_some_and(|text| !text.is_empty())
                {
                    self.metrics.output(elapsed_ms);
                    let text = event["delta"]["thinking"].as_str().unwrap();
                    let block = self
                        .blocks
                        .entry(index)
                        .or_insert_with(|| serde_json::json!({"type":"thinking","thinking":""}));
                    push_json_str(&mut block["thinking"], text);
                }
                if let Some(signature) = event["delta"]["signature"].as_str() {
                    let block = self
                        .blocks
                        .entry(index)
                        .or_insert_with(|| serde_json::json!({"type":"thinking","thinking":""}));
                    push_json_str(&mut block["signature"], signature);
                }
            }
            _ => {}
        }
        if let Some(choice) = event["choices"]
            .as_array()
            .and_then(|choices| choices.first())
        {
            if let Some(calls) = choice["delta"]["tool_calls"].as_array() {
                for call in calls {
                    let index = call["index"].as_u64().unwrap_or(0) as usize;
                    if !self.calls.contains_key(&index) {
                        self.order.push(StreamPart::Tool(index));
                    }
                    let target = self.calls.entry(index).or_insert_with(|| serde_json::json!({"id":"","type":"function","function":{"name":"","arguments":""}}));
                    // Some providers send empty IDs on subsequent argument deltas.
                    // Preserve the ID already received for this call index.
                    if let Some(id) = call["id"].as_str().filter(|id| !id.is_empty()) {
                        target["id"] = id.into();
                    }
                    for field in ["name", "arguments"] {
                        if let Some(part) = call["function"][field].as_str() {
                            push_json_str(&mut target["function"][field], part);
                        }
                    }
                }
            }
            let reasoning = openai_reasoning_text(&choice["delta"]);
            if let Some(reasoning) = reasoning.as_deref() {
                self.reasoning.push_str(reasoning);
                self.append_part(reasoning, true);
            }
            if let Some(text) = choice["delta"]["content"]
                .as_str()
                .filter(|text| !text.is_empty())
            {
                self.metrics.output(elapsed_ms);
                self.text.push_str(text);
                self.append_part(text, false);
            } else if reasoning.is_some() {
                self.metrics.output(elapsed_ms);
            }
            if choice["finish_reason"].is_string() {
                self.stop_reason = choice["finish_reason"].as_str().map(str::to_owned);
                self.finished = true;
            }
        }
        Ok(())
    }

    #[cfg(test)]
    pub fn finish(self, elapsed_ms: u64) -> Result<Completion, String> {
        self.finish_request(elapsed_ms).map_err(|e| e.to_string())
    }
    pub fn finish_request(
        mut self,
        elapsed_ms: u64,
    ) -> Result<Completion, crate::provider::RequestError> {
        if !self.pending.is_empty() {
            self.push(b"\n", elapsed_ms)?;
        }
        self.flush(elapsed_ms)?;
        if !self.finished {
            return Err(crate::provider::RequestError::Interrupted(
                "Provider 响应流中断，回复尚未完成".into(),
            ));
        }
        if let Some(error) = stop_error_with_metrics(self.stop_reason.as_deref(), Some(&self.metrics))
        {
            return Err(error.into());
        }
        let mut argument_errors = std::collections::HashMap::new();
        for (index, input) in std::mem::take(&mut self.inputs) {
            if input.trim().is_empty() {
                continue;
            }
            let block = self
                .blocks
                .get_mut(&index)
                .ok_or("Provider 工具参数缺少对应内容块")?;
            let id = block["id"]
                .as_str()
                .ok_or("Provider 工具参数缺少调用 ID")?
                .to_owned();
            match serde_json::from_str::<Value>(&input) {
                Ok(arguments) => block["input"] = arguments,
                Err(error) => {
                    argument_errors.insert(id, crate::tools::argument_json_error(&error));
                    block["input"] = serde_json::json!({});
                }
            }
        }
        let mut raw_content = Value::Array(self.blocks.values().cloned().collect());
        let decoded = if self.calls.is_empty() {
            crate::tools::decode_calls(&raw_content, true)?
        } else {
            crate::tools::decode_calls(
                &serde_json::json!({"tool_calls":self.calls.values().cloned().collect::<Vec<_>>()}),
                false,
            )?
        };
        argument_errors.extend(decoded.errors);
        // Anthropic requires object inputs in the assistant envelope, even for
        // rejected arguments. The following tool_result explains the rejection.
        if let Some(parts) = raw_content.as_array_mut() {
            for part in parts {
                if part["id"]
                    .as_str()
                    .is_some_and(|id| argument_errors.contains_key(id))
                {
                    part["input"] = serde_json::json!({});
                }
            }
        }
        let mut blocks = self.snapshot();
        for block in &mut blocks {
            if let ContentBlock::ToolCall(call) = block {
                if let Some(final_call) = decoded.calls.iter().find(|c| c.id == call.id) {
                    *call = final_call.clone();
                }
            }
        }
        let calls = decoded.calls;
        if self.text.trim().is_empty() && calls.is_empty() {
            return Err(empty_reply_error(
                self.stop_reason.as_deref(),
                blocks
                    .iter()
                    .any(|block| matches!(block, ContentBlock::Thinking(_))),
            )
            .into());
        }
        Ok(Completion {
            blocks,
            text: self.text,
            stats: self.metrics.finish(elapsed_ms),
            tool_calls: calls,
            argument_errors,
            raw_content,
            reasoning: self.reasoning,
            tool_records: vec![],
            steering_boundary: None,
            external_session_id: None,
            discovered_models: None,
        })
    }
}

pub fn stop_error_with_metrics(reason: Option<&str>, metrics: Option<&Metrics>) -> Option<String> {
    let raw = reason?;
    let detail = match metrics.and_then(Metrics::usage_summary) {
        Some(usage) => format!("结束原因：{raw}；本次统计：{usage}"),
        None => format!("结束原因：{raw}"),
    };
    match raw {
        "max_tokens" | "length" => Some(format!(
            "模型达到本次输出 token 上限，回复被截断（思考也占用输出额度；{detail}）。请提高输出预算或降低思考强度后重试；已收到的过程已保留。"
        )),
        "content_filter" | "refusal" => Some(format!(
            "模型因内容过滤或拒绝策略结束回复（{detail}），已收到的过程已保留。"
        )),
        _ => None,
    }
}

pub fn empty_reply_error(reason: Option<&str>, thinking: bool) -> String {
    format!(
        "{}（结束原因：{}）。已收到的过程已保留，可重试或降低思考强度。",
        if thinking {
            "Provider 仅返回思考，未返回最终回答或工具调用"
        } else {
            "Provider 未返回文本回复或工具调用"
        },
        reason.unwrap_or("服务端未提供")
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tool_call_ids_survive_empty_argument_delta_ids() {
        for id in [None, Some(Value::Null), Some(serde_json::json!(""))] {
            let mut stream = StreamCompletion::default();
            let mut delta =
                serde_json::json!({"index":0,"function":{"arguments":"{\"name\":\"kdev\"}"}});
            if let Some(id) = id {
                delta["id"] = id;
            }
            for event in [
                serde_json::json!({"choices":[{"delta":{"tool_calls":[{"index":0,"id":"call-123","function":{"name":"skill_read","arguments":""}}]}}]}),
                serde_json::json!({"choices":[{"delta":{"tool_calls":[delta]}}]}),
                serde_json::json!({"choices":[{"delta":{},"finish_reason":"tool_calls"}]}),
            ] {
                stream
                    .push(format!("data: {event}\n\n").as_bytes(), 10)
                    .unwrap();
            }
            let reply = stream.finish(20).unwrap();
            assert_eq!(reply.tool_calls.len(), 1);
            assert_eq!(reply.tool_calls[0].id, "call-123");
            assert_eq!(reply.tool_calls[0].name, "skill_read");
            assert_eq!(
                reply.tool_calls[0].arguments,
                serde_json::json!({"name":"kdev"})
            );
            assert!(
                matches!(&reply.blocks[..], [ContentBlock::ToolCall(call)] if call.id == "call-123")
            );
        }
    }

    #[test]
    fn tool_calls_without_any_id_are_still_rejected() {
        let mut stream = StreamCompletion::default();
        for event in [
            serde_json::json!({"choices":[{"delta":{"tool_calls":[{"index":0,"id":"","function":{"name":"skill_read","arguments":"{\"name\":\"kdev\"}"}}]}}]}),
            serde_json::json!({"choices":[{"delta":{},"finish_reason":"tool_calls"}]}),
        ] {
            stream
                .push(format!("data: {event}\n\n").as_bytes(), 10)
                .unwrap();
        }
        assert_eq!(
            stream.finish(20).unwrap_err(),
            "Provider 工具调用缺少 ID 或名称"
        );
    }

    #[test]
    fn empty_reasoning_deltas_do_not_create_blocks_around_tools() {
        let mut stream = StreamCompletion::default();
        for event in [
            serde_json::json!({"choices":[{"delta":{"reasoning_content":""}}]}),
            serde_json::json!({"choices":[{"delta":{"tool_calls":[{"index":0,"id":"call","type":"function","function":{"name":"read_file","arguments":"{}"}}]}}]}),
            serde_json::json!({"choices":[{"delta":{"reasoning_content":""}}]}),
            serde_json::json!({"choices":[{"delta":{"content":"done"},"finish_reason":"stop"}]}),
        ] {
            stream
                .push(format!("data: {event}\n\n").as_bytes(), 10)
                .unwrap();
        }
        stream.push(b"data: [DONE]\n\n", 20).unwrap();
        let reply = stream.finish(20).unwrap();
        assert!(
            matches!(&reply.blocks[..],[ContentBlock::ToolCall(_),ContentBlock::Text(text)] if text=="done")
        );
    }

    #[test]
    fn anthropic_thinking_placeholders_wait_for_content_and_keep_protocol_data() {
        let mut stream = StreamCompletion::default();
        for event in [
            serde_json::json!({"type":"content_block_start","index":0,"content_block":{"type":"thinking","thinking":""}}),
            serde_json::json!({"type":"content_block_delta","index":0,"delta":{"signature":"opaque"}}),
        ] {
            stream
                .push(format!("data: {event}\n\n").as_bytes(), 10)
                .unwrap();
        }
        assert!(stream.snapshot().is_empty());
        let event = serde_json::json!({"type":"content_block_delta","index":0,"delta":{"thinking":"actual reasoning"}});
        stream
            .push(format!("data: {event}\n\n").as_bytes(), 20)
            .unwrap();
        assert!(
            matches!(&stream.snapshot()[..],[ContentBlock::Thinking(text)] if text=="actual reasoning")
        );
        for event in [
            serde_json::json!({"type":"content_block_start","index":1,"content_block":{"type":"thinking","thinking":" \n"}}),
            serde_json::json!({"type":"content_block_start","index":2,"content_block":{"type":"text","text":""}}),
            serde_json::json!({"type":"content_block_delta","index":2,"delta":{"text":"answer"}}),
            serde_json::json!({"type":"message_stop"}),
        ] {
            stream
                .push(format!("data: {event}\n\n").as_bytes(), 30)
                .unwrap();
        }
        let reply = stream.finish(40).unwrap();
        assert!(matches!(
            &reply.blocks[..],
            [ContentBlock::Thinking(_), ContentBlock::Text(_)]
        ));
        assert_eq!(reply.raw_content[0]["signature"], "opaque");
        assert_eq!(reply.raw_content[1]["thinking"], " \n");
    }

    fn argument_stream(anthropic: bool, input: &str) -> StreamCompletion {
        let mut stream = StreamCompletion::default();
        let start = if anthropic {
            serde_json::json!({"type":"content_block_start","index":0,"content_block":{"type":"tool_use","id":"call-1","name":"run_command","input":{}}})
        } else {
            serde_json::json!({"choices":[{"delta":{"tool_calls":[{"index":0,"id":"call-1","type":"function","function":{"name":"run_command","arguments":""}}]}}]})
        };
        let mut events = vec![start];
        for character in input.chars() {
            let fragment = character.to_string();
            events.push(if anthropic{serde_json::json!({"type":"content_block_delta","index":0,"delta":{"partial_json":fragment}})}else{serde_json::json!({"choices":[{"delta":{"tool_calls":[{"index":0,"function":{"arguments":fragment}}]}}]})});
        }
        events.push(if anthropic {
            serde_json::json!({"type":"message_stop"})
        } else {
            serde_json::json!({"choices":[{"delta":{},"finish_reason":"tool_calls"}]})
        });
        for event in events {
            for byte in format!("data: {event}\n\n").bytes() {
                stream.push(&[byte], 10).unwrap();
            }
        }
        stream
    }

    #[test]
    fn fragmented_arguments_preserve_unicode_quotes_newlines_and_backslashes() {
        let args = serde_json::json!({"program":"python3","args":["-c","print('你好')\nprint(\"quotes\\\\path\")"]});
        for anthropic in [false, true] {
            let reply = argument_stream(anthropic, &args.to_string())
                .finish(20)
                .unwrap();
            assert!(reply.argument_errors.is_empty());
            assert_eq!(reply.tool_calls[0].arguments, args);
            assert!(
                matches!(&reply.blocks[0],ContentBlock::ToolCall(call) if call.arguments==args)
            );
        }
    }

    #[test]
    fn invalid_arguments_become_repairable_errors_without_guessing_or_execution() {
        for anthropic in [false, true] {
            for raw in [
                "{\"program\":\"sh\"",
                "{\"args\":[\"unescaped\nnewline\"]}",
                "[]",
                "null",
                "\"string\"",
            ] {
                let reply = argument_stream(anthropic, raw).finish(20).unwrap();
                assert!(reply.argument_errors["call-1"].starts_with("未执行："));
                assert_eq!(reply.tool_calls[0].arguments, serde_json::json!({}));
                if anthropic {
                    assert_eq!(reply.raw_content[0]["input"], serde_json::json!({}));
                }
            }
        }
        for anthropic in [false, true] {
            assert!(
                argument_stream(anthropic, "")
                    .finish(20)
                    .unwrap()
                    .argument_errors
                    .is_empty()
            );
        }
    }

    #[test]
    fn interruption_closes_unstarted_and_running_calls_and_preserves_completed_results() {
        let call = |id: &str| crate::tools::ToolCall {
            id: id.into(),
            name: "run_command".into(),
            arguments: serde_json::json!({}),
        };
        let mut done = crate::tools::rejected(call("done"), "exit: 0\nsaved".into());
        done.success = true;
        let mut running = crate::tools::rejected(call("running"), "执行中…".into());
        running.live_output = Some("last output".into());
        let mut records = vec![done.clone(), running];
        let mut blocks = vec![
            ContentBlock::ToolCall(done.call.clone()),
            ContentBlock::ToolResult(done),
            ContentBlock::ToolCall(call("running")),
            ContentBlock::ToolCall(call("unstarted")),
        ];
        close_unfinished_tools(&mut blocks, &mut records, "连接中断");
        assert!(records[0].success);
        assert_eq!(records[0].result, "exit: 0\nsaved");
        assert!(records[1].result.starts_with("调用已中断："));
        assert!(records[1].result.contains("last output"));
        assert!(records[1].live_output.is_none());
        assert!(records[2].result.starts_with("未执行："));
        let saved = serde_json::to_string(&blocks).unwrap();
        close_unfinished_tools(&mut blocks, &mut records, "再次收尾");
        assert_eq!(serde_json::to_string(&blocks).unwrap(), saved);
        assert_eq!(
            blocks
                .iter()
                .filter(|b| matches!(b, ContentBlock::ToolResult(_)))
                .count(),
            3
        );
    }

    #[test]
    fn reasoning_only_and_budget_exhaustion_report_the_actual_stop_reason() {
        for anthropic in [false, true] {
            let event = if anthropic {
                "data: {\"type\":\"content_block_start\",\"index\":0,\"content_block\":{\"type\":\"thinking\",\"thinking\":\"long reasoning\"}}\n\ndata: {\"type\":\"message_delta\",\"delta\":{\"stop_reason\":\"max_tokens\"}}\n\ndata: {\"type\":\"message_stop\"}\n\n"
            } else {
                "data: {\"choices\":[{\"delta\":{\"reasoning_content\":\"long reasoning\"},\"finish_reason\":\"length\"}]}\n\ndata: [DONE]\n\n"
            };
            let mut stream = StreamCompletion::default();
            stream.push(event.as_bytes(), 50).unwrap();
            assert!(matches!(
                stream.snapshot().first(),
                Some(ContentBlock::Thinking(_))
            ));
            assert!(stream.finish(100).unwrap_err().contains("token 上限"));
        }
        let mut stream = StreamCompletion::default();
        stream.push(b"data: {\"choices\":[{\"delta\":{\"reasoning_content\":\"only reasoning\"},\"finish_reason\":\"stop\"}]}\n\ndata: [DONE]\n\n", 50).unwrap();
        let error = stream.finish(100).unwrap_err();
        assert!(error.contains("仅返回思考"));
        assert!(error.contains("stop"));
    }
    #[test]
    fn thinking_time_stops_before_tools_and_separates_later_thinking() {
        use std::time::{Duration, Instant};
        let mut timings = ThinkingTimings::default();
        let start = Instant::now();
        let mut blocks = vec![ContentBlock::Thinking("first".into())];
        timings.observe_at(&blocks, start);
        timings.observe_at(&blocks, start + Duration::from_secs(2));
        blocks.push(ContentBlock::ToolCall(crate::tools::ToolCall {
            id: "call".into(),
            name: "read_file".into(),
            arguments: Value::Null,
        }));
        timings.observe_at(&blocks, start + Duration::from_secs(4));
        blocks.push(ContentBlock::Thinking("second".into()));
        timings.observe_at(&blocks, start + Duration::from_secs(14));
        blocks.push(ContentBlock::Text("answer".into()));
        timings.observe_at(&blocks, start + Duration::from_secs(17));
        timings.finish_at(start + Duration::from_secs(30));
        assert_eq!(timings.snapshot(), [(0, 4000), (2, 3000)].into());
        timings.finish_at(start + Duration::from_secs(60));
        assert_eq!(timings.snapshot(), [(0, 4000), (2, 3000)].into());
    }

    #[test]
    fn context_occupancy_includes_anthropic_cache_and_waits_for_measured_counts() {
        let mut metrics = Metrics::default();
        metrics.usage(&serde_json::json!({"input_tokens":100,"cache_read_input_tokens":500,"cache_creation_input_tokens":50,"output_tokens":0}));
        assert_eq!(metrics.context_tokens(), Some(650));
        metrics.usage(&serde_json::json!({"output_tokens":40}));
        metrics.set_context_window(Some(1000));
        let stats = metrics.finish(10);
        assert_eq!(stats.context_tokens, Some(690));
        assert_eq!(stats.context_window, Some(1000));
        let mut unknown = Metrics::default();
        unknown.usage(&serde_json::json!({"output_tokens":10}));
        assert_eq!(unknown.context_tokens(), None);
        let mut openai = Metrics::default();
        openai.usage(&serde_json::json!({"prompt_tokens":900,"completion_tokens":50,"prompt_tokens_details":{"cached_tokens":800}}));
        assert_eq!(openai.context_tokens(), Some(950));
    }

    #[test]
    fn anthropic_split_utf8_and_usage_produce_real_token_speed() {
        let mut stream = StreamCompletion::default();
        let first = "event: message_start\r\ndata: {\"type\":\"message_start\",\"message\":{\"usage\":{\"input_tokens\":12,\"output_tokens\":0}}}\r\n\r\ndata: {\"type\":\"content_block_delta\",\"delta\":{\"text\":\"你好\"}}\n\n";
        for byte in first.bytes() {
            stream.push(&[byte], 100).unwrap();
        }
        stream.push(b"data: {\"type\":\"content_block_delta\",\"delta\":{\"text\":\"!\"}}\n\ndata: {\"type\":\"message_delta\",\"usage\":{\"output_tokens\":20}}\n\ndata: {\"type\":\"message_stop\"}\n\n", 600).unwrap();
        let completion = stream.finish(650).unwrap();
        assert_eq!(completion.text, "你好!");
        assert_eq!(completion.stats.output_tokens, Some(20));
        assert_eq!(completion.stats.input_tokens, Some(12));
        assert_eq!(completion.stats.first_token_ms, Some(100));
        assert_eq!(completion.stats.generation_ms, Some(500));
        assert_eq!(completion.stats.output_tps(), Some(40.));
    }

    #[test]
    fn sse_frames_are_independent_of_chunk_boundaries() {
        let event = "data: {\"choices\":[{\"delta\":{\"content\":\"你好\"}}]}\r\n\r\n";
        let input = format!(": heartbeat\n\n{}data: [DONE]\r\n\r\n", event.repeat(256));
        for size in [1, 2, 7, 64, input.len()] {
            let mut stream = StreamCompletion::default();
            for chunk in input.as_bytes().chunks(size) {
                stream.push(chunk, 10).unwrap();
            }
            assert!(stream.ended);
            assert_eq!(stream.finish(20).unwrap().text, "你好".repeat(256));
        }
    }

    #[test]
    fn streamed_openai_content_keeps_reasoning_text_and_call_order() {
        let mut stream = StreamCompletion::default();
        for delta in [
            serde_json::json!({"reasoning_content":"plan"}),
            serde_json::json!({"content":"before"}),
            serde_json::json!({"tool_calls":[{"index":0,"id":"call-1","function":{"name":"read_file","arguments":"{\"path\":\"README.md\"}"}}]}),
            serde_json::json!({"content":"after"}),
        ] {
            stream
                .push(
                    format!(
                        "data: {}\n\n",
                        serde_json::json!({"choices":[{"delta":delta}]})
                    )
                    .as_bytes(),
                    100,
                )
                .unwrap();
        }
        stream.push(b"data: [DONE]\n\n", 200).unwrap();
        let reply = stream.finish(200).unwrap();
        assert!(
            matches!(&reply.blocks[..], [ContentBlock::Thinking(plan), ContentBlock::Text(before), ContentBlock::ToolCall(call), ContentBlock::Text(after)] if plan == "plan" && before == "before" && call.arguments["path"] == "README.md" && after == "after")
        );
    }

    #[test]
    fn openai_reasoning_accepts_reasoning_and_details_without_duplicating_reasoning_content() {
        let mut stream = StreamCompletion::default();
        for delta in [
            serde_json::json!({"reasoning_content":"primary ","reasoning":"ignored"}),
            serde_json::json!({"reasoning":"fallback "}),
            serde_json::json!({"reasoning_details":[
                {"type":"reasoning.text","text":"detail "},
                {"type":"reasoning.encrypted","data":"opaque"},
                {"type":"reasoning.summary","summary":"sum"}
            ]}),
            serde_json::json!({"content":"ok"}),
        ] {
            stream
                .push(
                    format!(
                        "data: {}\n\n",
                        serde_json::json!({"choices":[{"delta":delta}]})
                    )
                    .as_bytes(),
                    100,
                )
                .unwrap();
        }
        stream.push(b"data: [DONE]\n\n", 200).unwrap();
        let reply = stream.finish(200).unwrap();
        assert_eq!(reply.reasoning, "primary fallback detail sum");
        assert!(
            matches!(&reply.blocks[..], [ContentBlock::Thinking(plan), ContentBlock::Text(text)] if plan == "primary fallback detail sum" && text == "ok")
        );
    }

    #[test]
    fn stop_error_surfaces_raw_reason_and_usage_counts() {
        let mut stream = StreamCompletion::default();
        stream.push(
            b"data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"length\"}],\"usage\":{\"prompt_tokens\":23292,\"completion_tokens\":21,\"completion_tokens_details\":{\"reasoning_tokens\":12}}}\n\ndata: [DONE]\n\n",
            100,
        ).unwrap();
        let error = stream.finish(120).unwrap_err();
        assert!(error.contains("token 上限"), "{error}");
        assert!(error.contains("结束原因：length"), "{error}");
        assert!(error.contains("输入 23292"), "{error}");
        assert!(error.contains("输出 21（含思考 12）"), "{error}");

        let mut anthropic = StreamCompletion::default();
        anthropic.push(
            b"data: {\"type\":\"message_start\",\"message\":{\"usage\":{\"input_tokens\":500,\"output_tokens\":0}}}\n\ndata: {\"type\":\"message_delta\",\"delta\":{\"stop_reason\":\"max_tokens\"},\"usage\":{\"output_tokens\":8192}}\n\ndata: {\"type\":\"message_stop\"}\n\n",
            100,
        ).unwrap();
        let error = anthropic.finish(120).unwrap_err();
        assert!(error.contains("结束原因：max_tokens"), "{error}");
        assert!(error.contains("输入 500"), "{error}");
        assert!(error.contains("输出 8192"), "{error}");
    }

    #[test]
    fn openai_usage_and_missing_usage_are_never_estimated_from_text() {
        let mut stream = StreamCompletion::default();
        stream.push(b"data: {\"choices\":[{\"delta\":{\"content\":\"OK\"},\"finish_reason\":\"stop\"}]}\n\ndata: {\"choices\":[],\"usage\":{\"completion_tokens\":2}}\n\ndata: [DONE]\n\n", 500).unwrap();
        let completion = stream.finish(500).unwrap();
        assert_eq!(completion.stats.output_tps(), Some(4.));
        assert_eq!(completion.stats.generation_ms, None);
        assert!(
            GenerationStats {
                elapsed_ms: 500,
                ..Default::default()
            }
            .output_tps()
            .is_none()
        );
        assert!(StreamCompletion::default().finish(500).is_err());
    }

    #[test]
    fn streamed_anthropic_tool_arguments_and_thinking_are_preserved() {
        let mut stream = StreamCompletion::default();
        for event in [
            serde_json::json!({"type":"content_block_start","index":0,"content_block":{"type":"thinking","thinking":"","signature":"sig"}}),
            serde_json::json!({"type":"content_block_delta","index":0,"delta":{"thinking":"plan"}}),
            serde_json::json!({"type":"content_block_start","index":1,"content_block":{"type":"tool_use","id":"call-1","name":"read_file","input":{}}}),
            serde_json::json!({"type":"content_block_delta","index":1,"delta":{"partial_json":"{\"path\":"}}),
            serde_json::json!({"type":"content_block_delta","index":1,"delta":{"partial_json":"\"README.md\"}"}}),
            serde_json::json!({"type":"message_stop"}),
        ] {
            stream
                .push(format!("data: {event}\n\n").as_bytes(), 100)
                .unwrap();
        }
        let reply = stream.finish(200).unwrap();
        assert_eq!(reply.tool_calls[0].name, "read_file");
        assert_eq!(reply.tool_calls[0].arguments["path"], "README.md");
        assert_eq!(reply.raw_content[0]["thinking"], "plan");
        assert_eq!(reply.raw_content[0]["signature"], "sig");
        assert!(
            matches!(&reply.blocks[..], [ContentBlock::Thinking(text), ContentBlock::ToolCall(call)] if text == "plan" && call.arguments["path"] == "README.md")
        );
    }
}

#[cfg(test)]
mod publication_tests {
    use super::*;
    use crate::tools::ToolEvent;

    #[test]
    fn unicode_append_and_replacement_match_full_transcript() {
        let (tx, rx) = async_channel::unbounded();
        let prefix = [ContentBlock::Text("prior".into())];
        let mut publisher = StreamPublisher::default();
        let mut blocks = Vec::new();
        for (text, append) in [("你", false), ("你好🦀", true), ("改写", false)] {
            publisher.publish(
                &tx,
                &prefix,
                Some(vec![(true, "plan"), (false, text)]),
                || {
                    vec![
                        ContentBlock::Thinking("plan".into()),
                        ContentBlock::Text(text.into()),
                    ]
                },
            );
            match rx.try_recv().unwrap() {
                ToolEvent::Transcript(snapshot) => {
                    assert!(!append);
                    blocks = snapshot;
                }
                ToolEvent::TranscriptAppend { index, suffix } => {
                    assert!(append);
                    assert_eq!(suffix, "好🦀");
                    append_transcript(&mut blocks, index, &suffix);
                }
                _ => unreachable!(),
            }
            assert!(
                matches!(&blocks[..], [ContentBlock::Text(prior),ContentBlock::Thinking(_),ContentBlock::Text(answer)] if prior=="prior" && answer==text)
            );
        }
    }

    #[test]
    #[ignore = "manual stream publication microbenchmark"]
    fn benchmark_stream_publication() {
        let prefix = vec![ContentBlock::Text("p".repeat(8192)); 128];
        let output = "x".repeat(256 * 1024);
        for incremental in [false, true] {
            let (tx, rx) = async_channel::unbounded();
            let mut publisher = StreamPublisher::default();
            let started = std::time::Instant::now();
            let mut bytes = 0usize;
            for end in (1024..=output.len()).step_by(1024) {
                let text = &output[..end];
                if incremental {
                    publisher.publish(&tx, &prefix, Some(vec![(false, text)]), || {
                        vec![ContentBlock::Text(text.into())]
                    });
                } else {
                    let mut blocks = prefix.clone();
                    blocks.push(ContentBlock::Text(text.into()));
                    tx.try_send(ToolEvent::Transcript(blocks)).unwrap();
                }
                bytes += match std::hint::black_box(rx.try_recv().unwrap()) {
                    ToolEvent::Transcript(blocks) => blocks
                        .iter()
                        .map(|b| match b {
                            ContentBlock::Text(s) => s.len(),
                            _ => 0,
                        })
                        .sum::<usize>(),
                    ToolEvent::TranscriptAppend { suffix, .. } => suffix.len(),
                    _ => unreachable!(),
                };
            }
            eprintln!(
                "incremental={incremental} payload_bytes={bytes} elapsed={:?}",
                started.elapsed()
            );
            if incremental {
                assert_eq!(bytes, 1024 * 1024 + output.len());
            }
        }
    }
}
