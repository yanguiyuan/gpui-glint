//! Parsers, serializers, and built-in ruleset for `glint-review` (L3).
//!
//! Supports:
//! - `.toml` deterministic Pattern rules
//! - `.yaml` / `.yml` `ast-grep` AST rules
//! - `.md` AI semantic rules with `---` frontmatter (TOML or simple YAML-style key/value)

use crate::model::{ReviewRule, RuleEngine, RuleScope, Severity};
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct TomlRuleFile {
    id: String,
    title: String,
    engine: Option<RuleEngine>,
    severity: Option<Severity>,
    category: Option<String>,
    languages: Vec<String>,
    paths: Vec<String>,
    exclude_paths: Vec<String>,
    diff_triggers: Vec<String>,
    tags: Vec<String>,
    message: Option<String>,
    note: Option<String>,
    pattern: Option<String>,
    exclude_pattern: Option<String>,
    fix_replace: Option<String>,
    max_lines: Option<usize>,
    body: Option<String>,
}

/// Parses a single `.toml`, `.yaml`/`.yml`, or `.md` rule file from disk.
pub fn parse_rule_file(path: &Path, scope: RuleScope) -> Result<ReviewRule, String> {
    let raw = std::fs::read_to_string(path)
        .map_err(|e| format!("读取规则文件 {} 失败: {e}", path.display()))?;
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let mut rule = match ext.as_str() {
        "toml" => parse_toml_rule(&raw, scope)?,
        "yaml" | "yml" => parse_ast_yaml_rule(&raw, scope)?,
        "md" | "markdown" => parse_markdown_rule(&raw, scope)?,
        _ => return Err(format!("不支持的规则文件扩展名: {}", path.display())),
    };
    if rule.id.trim().is_empty() {
        rule.id = path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| "unnamed-rule".to_owned());
    }
    if rule.title.trim().is_empty() {
        rule.title = rule.id.clone();
    }
    rule.source_path = Some(path.to_path_buf());
    Ok(rule)
}

pub fn parse_toml_rule(raw: &str, scope: RuleScope) -> Result<ReviewRule, String> {
    let doc: TomlRuleFile =
        toml::from_str(raw).map_err(|e| format!("解析 TOML 规则失败: {e}"))?;
    let engine = doc.engine.unwrap_or_else(|| {
        if doc.pattern.is_some() || doc.max_lines.is_some() {
            RuleEngine::Pattern
        } else {
            RuleEngine::Ai
        }
    });
    Ok(ReviewRule {
        id: doc.id,
        title: doc.title,
        engine,
        severity: doc.severity.unwrap_or(Severity::Warning),
        category: doc.category.unwrap_or_else(|| "reliability".to_owned()),
        languages: doc.languages,
        paths: doc.paths,
        exclude_paths: doc.exclude_paths,
        diff_triggers: doc.diff_triggers,
        tags: doc.tags,
        message: doc.message.unwrap_or_default(),
        note: doc.note,
        pattern: doc.pattern,
        exclude_pattern: doc.exclude_pattern,
        fix_replace: doc.fix_replace,
        max_lines: doc.max_lines,
        ast_yaml: None,
        body: doc.body.unwrap_or_default(),
        enabled: true,
        scope,
        source_path: None,
    })
}

/// Parses an `ast-grep` `.yaml` / `.yml` rule file and preserves its raw YAML for `sg scan`.
pub fn parse_ast_yaml_rule(raw: &str, scope: RuleScope) -> Result<ReviewRule, String> {
    let normalized = raw.replace("\r\n", "\n");
    let mut id = String::new();
    let mut title = String::new();
    let mut severity = Severity::Warning;
    let mut category = "reliability".to_owned();
    let mut languages = Vec::new();
    let mut paths = Vec::new();
    let mut exclude_paths = Vec::new();
    let mut tags = Vec::new();
    let mut message = String::new();
    let mut note = None;

    let mut in_metadata = false;
    let mut current_meta_list: Option<&str> = None;

    for line in normalized.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') || trimmed == "---" {
            continue;
        }
        let indent = line.len() - line.trim_start().len();
        if indent == 0 {
            in_metadata = false;
            current_meta_list = None;
            let Some((key, raw_val)) = trimmed.split_once(':') else {
                continue;
            };
            let key = key.trim();
            let val = raw_val.trim();
            match key {
                "id" => id = unquote(val),
                "language" => {
                    let lang = unquote(val).to_ascii_lowercase();
                    if !lang.is_empty() {
                        languages.push(lang);
                    }
                }
                "severity" => severity = Severity::from_str_loose(&unquote(val)),
                "message" => message = unquote(val),
                "note" if !val.is_empty() && val != "|" && val != ">" => note = Some(unquote(val)),
                "metadata" => in_metadata = true,
                _ => {}
            }
        } else if in_metadata {
            if let Some(item) = trimmed.strip_prefix("- ") {
                let val = unquote(item.trim());
                match current_meta_list {
                    Some("paths") => paths.push(val),
                    Some("exclude_paths") => exclude_paths.push(val),
                    Some("tags") => tags.push(val),
                    _ => {}
                }
                continue;
            }
            current_meta_list = None;
            let Some((key, raw_val)) = trimmed.split_once(':') else {
                continue;
            };
            let key = key.trim();
            let val = raw_val.trim();
            if val.is_empty() {
                current_meta_list = Some(key);
                continue;
            }
            match key {
                "title" => title = unquote(val),
                "category" => category = unquote(val),
                "paths" => paths = parse_inline_list(val),
                "exclude_paths" => exclude_paths = parse_inline_list(val),
                "tags" => tags = parse_inline_list(val),
                _ => {}
            }
        }
    }

    if title.is_empty() {
        title = if !message.is_empty() {
            message.clone()
        } else {
            id.clone()
        };
    }
    if message.is_empty() {
        message = title.clone();
    }

    Ok(ReviewRule {
        id,
        title,
        engine: RuleEngine::Ast,
        severity,
        category,
        languages,
        paths,
        exclude_paths,
        diff_triggers: Vec::new(),
        tags,
        message,
        note,
        pattern: None,
        exclude_pattern: None,
        fix_replace: None,
        max_lines: None,
        ast_yaml: Some(normalized),
        body: String::new(),
        enabled: true,
        scope,
        source_path: None,
    })
}

/// Parses Markdown AI rules with `---` frontmatter (supports simple YAML syntax).
pub fn parse_markdown_rule(raw: &str, scope: RuleScope) -> Result<ReviewRule, String> {
    let normalized = raw.replace("\r\n", "\n");
    let (frontmatter, body) = if let Some(rest) = normalized.strip_prefix("---\n") {
        if let Some(end) = rest.find("\n---\n") {
            (&rest[..end], rest[end + 5..].trim().to_owned())
        } else if let Some(end) = rest.find("\n---") {
            (&rest[..end], rest[end + 4..].trim().to_owned())
        } else {
            ("", normalized.trim().to_owned())
        }
    } else {
        ("", normalized.trim().to_owned())
    };

    let mut id = String::new();
    let mut title = String::new();
    let mut engine = RuleEngine::Ai;
    let mut severity = Severity::Warning;
    let mut category = "reliability".to_owned();
    let mut languages = Vec::new();
    let mut paths = Vec::new();
    let mut exclude_paths = Vec::new();
    let mut diff_triggers = Vec::new();
    let mut tags = Vec::new();
    let mut message = String::new();
    let mut note = None;
    let mut pattern = None;
    let mut exclude_pattern = None;
    let mut fix_replace = None;
    let mut max_lines = None;
    let mut current_list: Option<&str> = None;

    for line in frontmatter.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if let Some(item) = trimmed.strip_prefix("- ") {
            let val = unquote(item.trim());
            match current_list {
                Some("languages") => languages.push(val),
                Some("paths") => paths.push(val),
                Some("exclude_paths") => exclude_paths.push(val),
                Some("diff_triggers") => diff_triggers.push(val),
                Some("tags") => tags.push(val),
                _ => {}
            }
            continue;
        }
        current_list = None;
        let Some((key, raw_val)) = trimmed.split_once(':') else {
            continue;
        };
        let key = key.trim();
        let val = raw_val.trim();
        if val.is_empty() {
            current_list = Some(key);
            continue;
        }
        match key {
            "id" => id = unquote(val),
            "title" => title = unquote(val),
            "engine" => {
                engine = match unquote(val).to_ascii_lowercase().as_str() {
                    "pattern" => RuleEngine::Pattern,
                    "ast" => RuleEngine::Ast,
                    _ => RuleEngine::Ai,
                };
            }
            "severity" => severity = Severity::from_str_loose(&unquote(val)),
            "category" => category = unquote(val),
            "message" => message = unquote(val),
            "note" => note = Some(unquote(val)),
            "pattern" => pattern = Some(unquote(val)),
            "exclude_pattern" => exclude_pattern = Some(unquote(val)),
            "fix_replace" => fix_replace = Some(unquote(val)),
            "max_lines" => max_lines = unquote(val).parse::<usize>().ok(),
            "languages" => languages = parse_inline_list(val),
            "paths" => paths = parse_inline_list(val),
            "exclude_paths" => exclude_paths = parse_inline_list(val),
            "diff_triggers" => diff_triggers = parse_inline_list(val),
            "tags" => tags = parse_inline_list(val),
            _ => {}
        }
    }

    if message.is_empty() {
        message = title.clone();
    }

    Ok(ReviewRule {
        id,
        title,
        engine,
        severity,
        category,
        languages,
        paths,
        exclude_paths,
        diff_triggers,
        tags,
        message,
        note,
        pattern,
        exclude_pattern,
        fix_replace,
        max_lines,
        ast_yaml: None,
        body,
        enabled: true,
        scope,
        source_path: None,
    })
}

fn unquote(s: &str) -> String {
    let trimmed = s.trim();
    if (trimmed.starts_with('"') && trimmed.ends_with('"') && trimmed.len() >= 2)
        || (trimmed.starts_with('\'') && trimmed.ends_with('\'') && trimmed.len() >= 2)
    {
        trimmed[1..trimmed.len() - 1].to_owned()
    } else {
        trimmed.to_owned()
    }
}

fn parse_inline_list(val: &str) -> Vec<String> {
    let inner = val
        .trim()
        .strip_prefix('[')
        .and_then(|s| s.strip_suffix(']'))
        .unwrap_or(val);
    inner
        .split(',')
        .map(unquote)
        .filter(|s| !s.is_empty())
        .collect()
}

/// Serializes a rule into `.toml` (Pattern), `.yaml` (AST), or `.md` (AI).
pub fn serialize_rule(rule: &ReviewRule) -> Result<(String, &'static str), String> {
    match rule.engine {
        RuleEngine::Pattern => {
            let doc = TomlRuleFile {
                id: rule.id.clone(),
                title: rule.title.clone(),
                engine: Some(rule.engine),
                severity: Some(rule.severity),
                category: Some(rule.category.clone()),
                languages: rule.languages.clone(),
                paths: rule.paths.clone(),
                exclude_paths: rule.exclude_paths.clone(),
                diff_triggers: rule.diff_triggers.clone(),
                tags: rule.tags.clone(),
                message: Some(rule.message.clone()),
                note: rule.note.clone(),
                pattern: rule.pattern.clone(),
                exclude_pattern: rule.exclude_pattern.clone(),
                fix_replace: rule.fix_replace.clone(),
                max_lines: rule.max_lines,
                body: if rule.body.is_empty() {
                    None
                } else {
                    Some(rule.body.clone())
                },
            };
            let content =
                toml::to_string_pretty(&doc).map_err(|e| format!("序列化规则失败: {e}"))?;
            Ok((content, "toml"))
        }
        RuleEngine::Ast => {
            if let Some(yaml) = rule.ast_yaml.as_deref()
                && !yaml.trim().is_empty()
            {
                return Ok((yaml.to_owned(), "yaml"));
            }
            let lang = rule
                .languages
                .first()
                .map(String::as_str)
                .unwrap_or("rust");
            let pat = rule
                .pattern
                .as_deref()
                .filter(|s| !s.trim().is_empty())
                .unwrap_or(rule.body.trim());
            let yaml = format!(
                "id: {}\nlanguage: {}\nseverity: {}\nmessage: \"{}\"\nrule:\n  pattern: \"{}\"\n",
                rule.id,
                lang,
                rule.severity.label().to_ascii_lowercase(),
                rule.message.replace('"', "'"),
                pat.replace('"', "\\\"")
            );
            Ok((yaml, "yaml"))
        }
        RuleEngine::External => Err("外部 SARIF 规则不支持序列化为本地规则文件".to_owned()),
        RuleEngine::Ai => {
            let fmt_list = |items: &[String]| -> String {
                let joined: Vec<String> = items.iter().map(|s| format!("\"{s}\"")).collect();
                format!("[{}]", joined.join(", "))
            };
            let mut out = String::new();
            out.push_str("---\n");
            out.push_str(&format!("id: {}\n", rule.id));
            out.push_str("engine: ai\n");
            out.push_str(&format!("title: \"{}\"\n", rule.title.replace('"', "'")));
            out.push_str(&format!(
                "severity: {}\n",
                rule.severity.label().to_ascii_lowercase()
            ));
            out.push_str(&format!("category: {}\n", rule.category));
            if !rule.languages.is_empty() {
                out.push_str(&format!("languages: {}\n", fmt_list(&rule.languages)));
            }
            if !rule.paths.is_empty() {
                out.push_str(&format!("paths: {}\n", fmt_list(&rule.paths)));
            }
            if !rule.exclude_paths.is_empty() {
                out.push_str(&format!(
                    "exclude_paths: {}\n",
                    fmt_list(&rule.exclude_paths)
                ));
            }
            if !rule.diff_triggers.is_empty() {
                out.push_str(&format!(
                    "diff_triggers: {}\n",
                    fmt_list(&rule.diff_triggers)
                ));
            }
            if !rule.tags.is_empty() {
                out.push_str(&format!("tags: {}\n", fmt_list(&rule.tags)));
            }
            out.push_str("---\n\n");
            if rule.body.trim().is_empty() {
                out.push_str(&rule.message);
                out.push('\n');
            } else {
                out.push_str(rule.body.trim());
                out.push('\n');
            }
            Ok((out, "md"))
        }
    }
}

/// Curated out-of-the-box built-in rules (Pattern + AI) so MVP works immediately.
pub fn builtin_rules() -> Vec<ReviewRule> {
    vec![
        ReviewRule {
            id: "builtin/no-hardcoded-secret".into(),
            title: "禁止硬编码密钥或 Token".into(),
            engine: RuleEngine::Pattern,
            severity: Severity::Error,
            category: "security".into(),
            languages: vec![],
            paths: vec!["**/*".into()],
            exclude_paths: vec![
                "**/*_test.*".into(),
                "**/tests/**".into(),
                "**/*.md".into(),
                "**/*.lock".into(),
            ],
            diff_triggers: vec![],
            tags: vec!["security".into(), "secret".into()],
            message: "检测到疑似硬编码的密钥/API Key/私钥，请改用环境变量或凭据管理。".into(),
            note: Some("将敏感凭据移入环境变量或 Glint Vault，切勿提交到 Git 仓库。".into()),
            pattern: Some(
                r#"(?i)(api[_-]?key|secret[_-]?key|access[_-]?token|private[_-]?key)\s*[:=]\s*["'][A-Za-z0-9_\-\/+=]{16,}["']"#.into(),
            ),
            exclude_pattern: Some(r"(?i)(example|placeholder|dummy|your_|xxx|test)".into()),
            fix_replace: None,
            max_lines: None,
            ast_yaml: None,
            body: String::new(),
            enabled: true,
            scope: RuleScope::Builtin,
            source_path: None,
        },
        ReviewRule {
            id: "builtin/rust-no-unwrap-in-prod".into(),
            title: "Rust 生产代码避免直接 unwrap()".into(),
            engine: RuleEngine::Pattern,
            severity: Severity::Warning,
            category: "reliability".into(),
            languages: vec!["rust".into()],
            paths: vec!["**/*.rs".into()],
            exclude_paths: vec![
                "**/tests/**".into(),
                "**/*_test.rs".into(),
                "**/tests.rs".into(),
                "**/examples/**".into(),
            ],
            diff_triggers: vec![],
            tags: vec!["rust".into(), "panic".into()],
            message: "生产代码中使用 `.unwrap()` 在异常分支会触发 panic。".into(),
            note: Some("优先使用 `?`、`.ok_or(...)`、`unwrap_or_default()` 或带上下文说明的 `.expect(...)`。".into()),
            pattern: Some(r"\.unwrap\(\)".into()),
            exclude_pattern: Some(r"//\s*allow-unwrap|#\[test\]".into()),
            fix_replace: None,
            max_lines: None,
            ast_yaml: None,
            body: String::new(),
            enabled: true,
            scope: RuleScope::Builtin,
            source_path: None,
        },
        ReviewRule {
            id: "builtin/no-debug-print".into(),
            title: "避免遗留临时调试打印".into(),
            engine: RuleEngine::Pattern,
            severity: Severity::Info,
            category: "style".into(),
            languages: vec![],
            paths: vec!["**/*.rs".into(), "**/*.ts".into(), "**/*.tsx".into(), "**/*.js".into(), "**/*.go".into()],
            exclude_paths: vec!["**/tests/**".into(), "**/*_test.*".into(), "**/examples/**".into()],
            diff_triggers: vec![],
            tags: vec!["debug".into(), "cleanup".into()],
            message: "检测到疑似调试输出语句（dbg!/console.log/fmt.Println），请确认是否应改用日志库或清理。".into(),
            note: Some("生产路径请使用结构化日志（tracing / slog / logger）替代临时打印。".into()),
            pattern: Some(r"\b(dbg!|console\.log\(|fmt\.Println\()".into()),
            exclude_pattern: None,
            fix_replace: None,
            max_lines: None,
            ast_yaml: None,
            body: String::new(),
            enabled: true,
            scope: RuleScope::Builtin,
            source_path: None,
        },
        ReviewRule {
            id: "builtin/todo-fixme-marker".into(),
            title: "检查新增的 FIXME / HACK 标记".into(),
            engine: RuleEngine::Pattern,
            severity: Severity::Info,
            category: "maintainability".into(),
            languages: vec![],
            paths: vec!["**/*".into()],
            exclude_paths: vec!["**/*.md".into()],
            diff_triggers: vec![],
            tags: vec!["tech-debt".into()],
            message: "新增代码包含 FIXME/HACK 注释，请确认是否存在未闭环的临时绕过。".into(),
            note: Some("若需延后处理，请关联具体 Issue 或说明清理条件。".into()),
            pattern: Some(r"(?://|/\*|#)\s*(FIXME|HACK|XXX)\b".into()),
            exclude_pattern: None,
            fix_replace: None,
            max_lines: None,
            ast_yaml: None,
            body: String::new(),
            enabled: true,
            scope: RuleScope::Builtin,
            source_path: None,
        },
        ReviewRule {
            id: "builtin/ai-logic-and-error-handling".into(),
            title: "AI 语义检查：边界条件、错误处理与资源释放".into(),
            engine: RuleEngine::Ai,
            severity: Severity::Warning,
            category: "reliability".into(),
            languages: vec![],
            paths: vec![
                "**/*.rs".into(),
                "**/*.go".into(),
                "**/*.ts".into(),
                "**/*.tsx".into(),
                "**/*.py".into(),
                "**/*.java".into(),
            ],
            exclude_paths: vec!["**/tests/**".into(), "**/*_test.*".into()],
            diff_triggers: vec![],
            tags: vec!["ai".into(), "reliability".into()],
            message: "检查变更中的空值/越界边界条件、被静默吞掉的错误以及潜在的锁/句柄泄漏。".into(),
            note: None,
            pattern: None,
            exclude_pattern: None,
            fix_replace: None,
            max_lines: None,
            ast_yaml: None,
            body: "## 检查要点\n1. 检查新增或修改的逻辑是否存在空值、数组越界、整数溢出、竞态或死锁风险。\n2. 检查错误返回值是否被静默丢弃导致状态不一致。\n3. 仅针对 Diff 中真实存在缺陷的代码行报错，不要对未修改代码或纯代码风格发散评论。\n\n## 误报排除（False Positive Guards）\n- 仅做注释、文档或格式化调整的变更直接忽略。".into(),
            enabled: true,
            scope: RuleScope::Builtin,
            source_path: None,
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_ai_markdown_rule() {
        let raw = r#"---
id: team/rpc-idempotency
engine: ai
title: "写接口必须幂等"
severity: error
category: reliability
languages: ["go"]
paths: ["internal/service/**"]
diff_triggers: ["Insert|Update"]
---

## 检查要点
1. 必须校验幂等键。
"#;
        let parsed = parse_markdown_rule(raw, RuleScope::Project).unwrap();
        assert_eq!(parsed.id, "team/rpc-idempotency");
        assert_eq!(parsed.severity, Severity::Error);
        assert_eq!(parsed.languages, vec!["go"]);
        assert_eq!(parsed.paths, vec!["internal/service/**"]);
        assert_eq!(parsed.diff_triggers, vec!["Insert|Update"]);
        assert!(parsed.body.contains("必须校验幂等键"));

        let (serialized, ext) = serialize_rule(&parsed).unwrap();
        assert_eq!(ext, "md");
        let reparsed = parse_markdown_rule(&serialized, RuleScope::Project).unwrap();
        assert_eq!(reparsed.id, parsed.id);
        assert_eq!(reparsed.severity, parsed.severity);
        assert_eq!(reparsed.paths, parsed.paths);
    }

    #[test]
    fn parses_ast_grep_yaml_rule() {
        let yaml = r#"id: go/no-defer-in-loop
language: Go
severity: error
message: "禁止在 for 循环内使用 defer"
metadata:
  title: "禁止循环内 defer"
  paths: ["**/*.go"]
  exclude_paths: ["**/*_test.go"]
rule:
  pattern: defer $EXPR
"#;
        let parsed = parse_ast_yaml_rule(yaml, RuleScope::Project).unwrap();
        assert_eq!(parsed.id, "go/no-defer-in-loop");
        assert_eq!(parsed.engine, RuleEngine::Ast);
        assert_eq!(parsed.severity, Severity::Error);
        assert_eq!(parsed.languages, vec!["go"]);
        assert_eq!(parsed.title, "禁止循环内 defer");
        assert_eq!(parsed.paths, vec!["**/*.go"]);
        assert_eq!(parsed.exclude_paths, vec!["**/*_test.go"]);
        assert!(parsed.ast_yaml.as_deref().is_some_and(|y| y.contains("defer $EXPR")));

        let (serialized, ext) = serialize_rule(&parsed).unwrap();
        assert_eq!(ext, "yaml");
        assert!(serialized.contains("defer $EXPR"));
    }
}
