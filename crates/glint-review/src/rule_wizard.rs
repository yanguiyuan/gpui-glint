//! Natural-language AI Rule Wizard (L3 — zero `gpui` dependency).
//!
//! Converts a plain-language engineering rule requirement into a structured
//! Pattern (Regex), AST (`ast-grep` YAML), or AI (Markdown) rule draft.

use crate::model::{RuleEngine, Severity};
use serde::Deserialize;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GeneratedRuleDraft {
    pub id: String,
    pub title: String,
    pub engine: RuleEngine,
    pub severity: Severity,
    pub paths: String,
    pub content: String,
}

/// Builds `(system_prompt, user_prompt)` for synthesizing a rule from natural language.
pub fn build_rule_generation_prompt(
    description: &str,
    preferred_engine: RuleEngine,
) -> (String, String) {
    let engine_hint = match preferred_engine {
        RuleEngine::Pattern => "pattern（正则表达式，适用于简单字面量或单行模式）",
        RuleEngine::Ast => "ast（ast-grep 完整 YAML 规则，包含 id/language/severity/message/rule 字段）",
        RuleEngine::Ai | RuleEngine::External => "ai（Markdown 检查要点与误报排除说明，适用于跨行语义或业务逻辑）",
    };

    let system_prompt = "你是一名资深静态分析与代码审查规则工程师。\
请把用户的自然语言规范转化为一条可直接落盘使用的 glint-review 规则，输出必须是纯 JSON 对象（不要包含额外解释文字），格式如下：\n\
{\n\
  \"id\": \"custom/short-kebab-id\",\n\
  \"title\": \"简明中文规则标题\",\n\
  \"engine\": \"pattern|ast|ai\",\n\
  \"severity\": \"error|warning|info\",\n\
  \"paths\": \"**/*.go, **/*.rs\",\n\
  \"content\": \"规则核心内容（pattern 填合法 Rust 正则；ast 填完整 ast-grep YAML；ai 填 Markdown 检查要点）\"\n\
}".to_owned();

    let user_prompt = format!(
        "请根据以下规范生成一条高质量代码审查规则（优先倾向引擎：{engine_hint}，若该引擎不适合可自动选择更合适的引擎）：\n\n{}",
        description.trim()
    );

    (system_prompt, user_prompt)
}

#[derive(Deserialize)]
struct RawGeneratedRule {
    #[serde(default)]
    id: String,
    #[serde(default)]
    title: String,
    #[serde(default)]
    engine: String,
    #[serde(default)]
    severity: String,
    #[serde(default)]
    paths: String,
    #[serde(default)]
    content: String,
}

/// Parses LLM JSON output into a [`GeneratedRuleDraft`], stripping optional Markdown code fences.
pub fn parse_generated_rule_response(
    raw: &str,
    fallback_engine: RuleEngine,
) -> Result<GeneratedRuleDraft, String> {
    let json_slice = extract_json_object(raw)
        .ok_or_else(|| "模型未返回有效的 JSON 规则对象，请重试".to_owned())?;
    let parsed: RawGeneratedRule =
        serde_json::from_str(json_slice).map_err(|e| format!("解析生成的规则 JSON 失败: {e}"))?;

    let engine = match parsed.engine.trim().to_ascii_lowercase().as_str() {
        "pattern" => RuleEngine::Pattern,
        "ast" => RuleEngine::Ast,
        "ai" => RuleEngine::Ai,
        _ => fallback_engine,
    };
    let severity = if parsed.severity.trim().is_empty() {
        Severity::Warning
    } else {
        Severity::from_str_loose(&parsed.severity)
    };
    let id = if parsed.id.trim().is_empty() {
        "custom/ai-generated-rule".to_owned()
    } else {
        parsed.id.trim().to_owned()
    };
    let title = if parsed.title.trim().is_empty() {
        id.clone()
    } else {
        parsed.title.trim().to_owned()
    };
    let paths = if parsed.paths.trim().is_empty() {
        "**/*".to_owned()
    } else {
        parsed.paths.trim().to_owned()
    };
    let content = parsed.content.trim().to_owned();
    if content.is_empty() {
        return Err("生成的规则内容为空，请补充更具体的描述后重试".to_owned());
    }

    Ok(GeneratedRuleDraft {
        id,
        title,
        engine,
        severity,
        paths,
        content,
    })
}

fn extract_json_object(raw: &str) -> Option<&str> {
    let start = raw.find('{')?;
    let end = raw.rfind('}')?;
    if end >= start {
        Some(&raw[start..=end])
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_ai_generated_rule_json_with_code_fences() {
        let raw = r#"```json
{
  "id": "go/no-ctx-background-in-handler",
  "title": "HTTP Handler 禁止使用 context.Background()",
  "engine": "ast",
  "severity": "error",
  "paths": "internal/handler/**/*.go",
  "content": "id: go/no-ctx-background-in-handler\nlanguage: Go\nseverity: error\nmessage: \"请使用 r.Context() 替代 context.Background()\"\nrule:\n  pattern: context.Background()"
}
```"#;
        let draft = parse_generated_rule_response(raw, RuleEngine::Pattern).unwrap();
        assert_eq!(draft.id, "go/no-ctx-background-in-handler");
        assert_eq!(draft.engine, RuleEngine::Ast);
        assert_eq!(draft.severity, Severity::Error);
        assert_eq!(draft.paths, "internal/handler/**/*.go");
        assert!(draft.content.contains("context.Background()"));
    }
}
