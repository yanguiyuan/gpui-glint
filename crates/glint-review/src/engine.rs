//! Hybrid Code Review execution engine:
//! 1. Rule-Guided Dispatch (deterministic path/language/trigger matching)
//! 2. Fast deterministic Pattern scanning (zero LLM cost, diff-line filtered)
//! 3. Structured AI prompt builder, JSON response parser & line verification

use crate::diff_collector::FileDiffContext;
use crate::model::{DiffFilterMode, ReviewFinding, ReviewRule, RuleEngine, Severity};
use globset::{Glob, GlobSetBuilder};
use regex::Regex;
use serde::Deserialize;
use sha2::{Digest, Sha256};

/// Deterministically selects which enabled rules apply to `file`,
/// returning `(pattern_rules, ast_rules, ai_rules)`.
pub fn dispatch_rules_for_file<'a>(
    file: &FileDiffContext,
    rules: &'a [ReviewRule],
) -> (Vec<&'a ReviewRule>, Vec<&'a ReviewRule>, Vec<&'a ReviewRule>) {
    let mut pattern_rules = Vec::new();
    let mut ast_rules = Vec::new();
    let mut ai_rules = Vec::new();

    for rule in rules {
        if !rule.enabled || !rule_matches_file(rule, file) {
            continue;
        }
        match rule.engine {
            RuleEngine::Pattern => pattern_rules.push(rule),
            RuleEngine::Ast => ast_rules.push(rule),
            RuleEngine::Ai => ai_rules.push(rule),
            RuleEngine::External => {}
        }
    }
    (pattern_rules, ast_rules, ai_rules)
}

fn rule_matches_file(rule: &ReviewRule, file: &FileDiffContext) -> bool {
    // 1. Language check
    if !rule.languages.is_empty() {
        let Some(file_lang) = file.language.as_deref() else {
            return false;
        };
        if !rule
            .languages
            .iter()
            .any(|l| l.eq_ignore_ascii_case(file_lang))
        {
            return false;
        }
    }

    // 2. Include paths glob check
    if !rule.paths.is_empty() {
        let mut builder = GlobSetBuilder::new();
        for p in &rule.paths {
            if let Ok(g) = Glob::new(p) {
                builder.add(g);
            }
        }
        if let Ok(set) = builder.build()
            && !set.is_match(&file.rel_path)
        {
            return false;
        }
    }

    // 3. Exclude paths glob check
    if !rule.exclude_paths.is_empty() {
        let mut builder = GlobSetBuilder::new();
        for p in &rule.exclude_paths {
            if let Ok(g) = Glob::new(p) {
                builder.add(g);
            }
        }
        if let Ok(set) = builder.build()
            && set.is_match(&file.rel_path)
        {
            return false;
        }
    }

    // 4. Optional diff_triggers regex check
    if !rule.diff_triggers.is_empty() {
        let triggered = rule.diff_triggers.iter().any(|expr| {
            Regex::new(expr)
                .map(|re| re.is_match(&file.raw_unified_diff))
                .unwrap_or(false)
        });
        if !triggered {
            return false;
        }
    }

    true
}

/// Runs deterministic pattern rules on `file`, filtered according to `filter_mode`.
pub fn run_pattern_rules(
    file: &FileDiffContext,
    rules: &[&ReviewRule],
    filter_mode: DiffFilterMode,
) -> Vec<ReviewFinding> {
    let mut findings = Vec::new();
    let lines: Vec<&str> = file.content.lines().collect();

    for rule in rules {
        // 1. Deterministic file-level line-count threshold check (zero LLM cost).
        if let Some(limit) = rule.max_lines
            && lines.len() > limit
        {
            let anchor_line = file.added_new_lines.iter().next().copied().unwrap_or(1);
            let snippet = lines
                .get(anchor_line.saturating_sub(1))
                .map(|l| l.trim().to_owned())
                .filter(|s| !s.is_empty());
            let fingerprint = finding_fingerprint(
                &rule.id,
                &file.rel_path,
                &format!("max_lines:{limit}"),
            );
            let base_msg = if rule.message.is_empty() {
                rule.title.clone()
            } else {
                rule.message.clone()
            };
            findings.push(ReviewFinding {
                id: uuid::Uuid::new_v4().to_string(),
                rule_id: rule.id.clone(),
                rule_title: rule.title.clone(),
                engine: RuleEngine::Pattern,
                severity: rule.severity,
                file_path: file.rel_path.clone(),
                line: anchor_line,
                end_line: Some(anchor_line),
                message: format!(
                    "当前文件共 {} 行，超过上限 {} 行。{}",
                    lines.len(),
                    limit,
                    base_msg
                ),
                suggestion: rule.note.clone(),
                code_snippet: snippet,
                fingerprint,
            });
        }

        let Some(pattern_str) = rule.pattern.as_deref() else {
            continue;
        };
        let Ok(re) = Regex::new(pattern_str) else {
            continue;
        };
        let exclude_re = rule
            .exclude_pattern
            .as_deref()
            .and_then(|s| Regex::new(s).ok());

        let skip_rust_test_mod =
            rule.id == "builtin/rust-no-unwrap-in-prod" && file.language.as_deref() == Some("rust");
        let rust_test_start_line = if skip_rust_test_mod {
            lines
                .iter()
                .position(|l| {
                    let t = l.trim();
                    t == "#[cfg(test)]" || t.starts_with("#[cfg(test)]")
                })
                .map(|i| i + 1)
        } else {
            None
        };

        for (idx, line_text) in lines.iter().enumerate() {
            let line_no = idx + 1;
            if rust_test_start_line.is_some_and(|start| line_no >= start) {
                continue;
            }
            if filter_mode == DiffFilterMode::Added && !file.added_new_lines.contains(&line_no) {
                continue;
            }
            if !re.is_match(line_text) {
                continue;
            }
            if exclude_re
                .as_ref()
                .is_some_and(|ex| ex.is_match(line_text))
            {
                continue;
            }
            let suggestion = rule
                .fix_replace
                .as_deref()
                .map(|rep| re.replace_all(line_text, rep).into_owned())
                .or_else(|| rule.note.clone());
            let fingerprint = finding_fingerprint(&rule.id, &file.rel_path, line_text.trim());
            findings.push(ReviewFinding {
                id: uuid::Uuid::new_v4().to_string(),
                rule_id: rule.id.clone(),
                rule_title: rule.title.clone(),
                engine: RuleEngine::Pattern,
                severity: rule.severity,
                file_path: file.rel_path.clone(),
                line: line_no,
                end_line: Some(line_no),
                message: if rule.message.is_empty() {
                    rule.title.clone()
                } else {
                    rule.message.clone()
                },
                suggestion,
                code_snippet: Some(line_text.trim().to_owned()),
                fingerprint,
            });
        }
    }
    findings
}

/// Builds a concise, rule-guided prompt for reviewing a single file's diff.
pub fn build_ai_review_prompt(
    file: &FileDiffContext,
    rules: &[&ReviewRule],
    extra_repo_guidelines: Option<&str>,
) -> (String, String) {
    let system_prompt = "你是一名严谨的代码审查专家（Code Reviewer）。\
你必须严格依据给定的审查规则与 Git Diff，仅报告真实存在缺陷的新增或变更代码行，绝不虚构行号或编造不存在的问题。\
输出必须是纯 JSON 数组（不要包含额外解释文字），格式如下：\n\
[{\"rule_id\":\"...\",\"severity\":\"error|warning|info\",\"line\":12,\"message\":\"简明问题描述\",\"suggestion\":\"具体修复建议\"}]\n\
如果未发现明确问题，必须返回空数组 `[]`。".to_owned();

    let mut user = String::new();
    user.push_str(&format!("## 目标文件\n- 路径: `{}`\n", file.rel_path));
    if let Some(lang) = &file.language {
        user.push_str(&format!("- 语言: `{lang}`\n"));
    }

    user.push_str("\n## 命中审查规则\n");
    for rule in rules {
        user.push_str(&format!(
            "### [{}] {} (severity: {})\n{}\n\n",
            rule.id,
            rule.title,
            rule.severity.label().to_ascii_lowercase(),
            if rule.body.trim().is_empty() {
                rule.message.as_str()
            } else {
                rule.body.trim()
            }
        ));
    }

    if let Some(docs) = extra_repo_guidelines
        && !docs.trim().is_empty()
    {
        let snippet: String = docs.chars().take(2000).collect();
        user.push_str("## 仓库既有工程规范（只读参考）\n");
        user.push_str(&snippet);
        user.push_str("\n\n");
    }

    user.push_str("## Git Diff（请基于新文件行号定位）\n```diff\n");
    let diff_snippet: String = file.raw_unified_diff.chars().take(12_000).collect();
    user.push_str(&diff_snippet);
    user.push_str("\n```\n");

    (system_prompt, user)
}

#[derive(Deserialize)]
struct RawAiFinding {
    #[serde(default)]
    rule_id: String,
    #[serde(default)]
    severity: String,
    #[serde(default)]
    line: usize,
    #[serde(default)]
    message: String,
    #[serde(default)]
    suggestion: Option<String>,
}

/// Parses LLM JSON output and verifies each finding against actual file lines & diff filter.
pub fn parse_and_verify_ai_findings(
    raw: &str,
    file: &FileDiffContext,
    rules: &[&ReviewRule],
    filter_mode: DiffFilterMode,
) -> Vec<ReviewFinding> {
    let json_slice = extract_json_array(raw).unwrap_or("[]");
    let Ok(items) = serde_json::from_str::<Vec<RawAiFinding>>(json_slice) else {
        return Vec::new();
    };

    let file_lines: Vec<&str> = file.content.lines().collect();
    let max_line = file_lines.len().max(1);
    let mut out = Vec::new();

    for item in items {
        if item.message.trim().is_empty() || item.line == 0 || item.line > max_line {
            continue;
        }
        // Position verification: in Added mode, allow ±2 line tolerance around added lines
        // to handle minor LLM line drift while still rejecting hallucinated untouched areas.
        if filter_mode == DiffFilterMode::Added && !file.added_new_lines.is_empty() {
            let near_added = (item.line.saturating_sub(2)..=item.line + 2)
                .any(|l| file.added_new_lines.contains(&l));
            if !near_added {
                continue;
            }
        }

        let matched_rule = rules
            .iter()
            .find(|r| r.id == item.rule_id)
            .or_else(|| rules.first());
        let rule_id = if item.rule_id.trim().is_empty() {
            matched_rule
                .map(|r| r.id.clone())
                .unwrap_or_else(|| "ai/review".to_owned())
        } else {
            item.rule_id
        };
        let rule_title = matched_rule
            .map(|r| r.title.clone())
            .unwrap_or_else(|| rule_id.clone());
        let severity = if item.severity.trim().is_empty() {
            matched_rule.map(|r| r.severity).unwrap_or(Severity::Warning)
        } else {
            Severity::from_str_loose(&item.severity)
        };
        let snippet = file_lines
            .get(item.line - 1)
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty());
        let fp_basis = snippet.as_deref().unwrap_or(item.message.as_str());
        let fp = finding_fingerprint(&rule_id, &file.rel_path, fp_basis);

        out.push(ReviewFinding {
            id: uuid::Uuid::new_v4().to_string(),
            rule_id,
            rule_title,
            engine: RuleEngine::Ai,
            severity,
            file_path: file.rel_path.clone(),
            line: item.line,
            end_line: Some(item.line),
            message: item.message.trim().to_owned(),
            suggestion: item.suggestion.filter(|s| !s.trim().is_empty()),
            code_snippet: snippet,
            fingerprint: fp,
        });
    }
    out
}

fn extract_json_array(raw: &str) -> Option<&str> {
    let start = raw.find('[')?;
    let end = raw.rfind(']')?;
    if end >= start {
        Some(&raw[start..=end])
    } else {
        None
    }
}

pub fn finding_fingerprint(rule_id: &str, file_path: &str, line_text: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(rule_id.as_bytes());
    hasher.update(b"|");
    hasher.update(file_path.as_bytes());
    hasher.update(b"|");
    hasher.update(line_text.as_bytes());
    let digest = hasher.finalize();
    format!(
        "{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        digest[0], digest[1], digest[2], digest[3], digest[4], digest[5], digest[6], digest[7]
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rule_parser::builtin_rules;
    use std::path::Path;

    #[test]
    fn pattern_engine_only_flags_added_lines_in_added_mode() {
        let diff = "--- a/src/app.rs\n+++ b/src/app.rs\n@@ -1,2 +1,3 @@\n let old = x.unwrap();\n+let fresh = y.unwrap();\n let ok = z;\n";
        let content = "let old = x.unwrap();\nlet fresh = y.unwrap();\nlet ok = z;\n".to_owned();
        let file = FileDiffContext::from_raw_diff(
            Path::new("/repo"),
            "src/app.rs".into(),
            diff.into(),
            content,
        );
        let rules = builtin_rules();
        let (pattern_rules, _, _) = dispatch_rules_for_file(&file, &rules);
        let findings = run_pattern_rules(&file, &pattern_rules, DiffFilterMode::Added);
        assert_eq!(findings.len(), 1);
        assert_eq!(findings[0].rule_id, "builtin/rust-no-unwrap-in-prod");
        assert_eq!(findings[0].line, 2);
    }

    #[test]
    fn ai_response_parser_verifies_lines_and_strips_fences() {
        let diff = "--- a/src/a.rs\n+++ b/src/a.rs\n@@ -1,2 +1,3 @@\n fn a() {}\n+fn b() { panic!() }\n fn c() {}\n";
        let content = "fn a() {}\nfn b() { panic!() }\nfn c() {}\n".to_owned();
        let file = FileDiffContext::from_raw_diff(
            Path::new("/repo"),
            "src/a.rs".into(),
            diff.into(),
            content,
        );
        let rules = builtin_rules();
        let (_, _, ai_rules) = dispatch_rules_for_file(&file, &rules);
        let raw = "```json\n[{\"rule_id\":\"builtin/ai-logic-and-error-handling\",\"severity\":\"error\",\"line\":2,\"message\":\"avoid panic\"},{\"rule_id\":\"builtin/ai-logic-and-error-handling\",\"severity\":\"warning\",\"line\":99,\"message\":\"hallucinated\"}]\n```";
        let findings =
            parse_and_verify_ai_findings(raw, &file, &ai_rules, DiffFilterMode::Added);
        assert_eq!(findings.len(), 1);
        assert_eq!(findings[0].line, 2);
        assert_eq!(findings[0].severity, Severity::Error);
    }
}
