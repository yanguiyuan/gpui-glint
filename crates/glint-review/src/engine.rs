//! Hybrid Code Review execution engine:
//! 1. Rule-Guided Dispatch (deterministic path/language/trigger matching)
//! 2. Fast deterministic Pattern scanning (zero LLM cost, diff-line filtered)
//! 3. Structured AI prompt builder, JSON response parser & line verification

use crate::diff_collector::FileDiffContext;
use crate::model::{DiffFilterMode, ReviewFinding, ReviewRule, RuleEngine, Severity};
use globset::{Glob, GlobSet, GlobSetBuilder};
use regex::{Regex, RegexSet};
use serde::Deserialize;
use sha2::{Digest, Sha256};

const RUST_NO_UNWRAP_RULE_ID: &str = "builtin/rust-no-unwrap-in-prod";

enum CompiledDiffTriggers {
    None,
    Impossible,
    Set(RegexSet),
    List(Vec<Regex>),
}

impl CompiledDiffTriggers {
    fn compile(triggers: &[String]) -> Self {
        if triggers.is_empty() {
            return Self::None;
        }
        if let Ok(set) = RegexSet::new(triggers) {
            return Self::Set(set);
        }
        let compiled: Vec<Regex> = triggers
            .iter()
            .filter_map(|expr| Regex::new(expr).ok())
            .collect();
        if compiled.is_empty() {
            Self::Impossible
        } else {
            Self::List(compiled)
        }
    }

    fn is_match(&self, diff: &str) -> bool {
        match self {
            Self::None => true,
            Self::Impossible => false,
            Self::Set(set) => set.is_match(diff),
            Self::List(list) => list.iter().any(|re| re.is_match(diff)),
        }
    }
}

fn compile_globset(patterns: &[String]) -> Option<GlobSet> {
    if patterns.is_empty() {
        return None;
    }
    let mut builder = GlobSetBuilder::new();
    for p in patterns {
        if let Ok(g) = Glob::new(p) {
            builder.add(g);
        }
    }
    builder.build().ok()
}

/// A single enabled [`ReviewRule`] with its path globs and regular expressions pre-compiled.
pub struct CompiledRule<'a> {
    rule: &'a ReviewRule,
    include_globs: Option<GlobSet>,
    exclude_globs: Option<GlobSet>,
    diff_triggers: CompiledDiffTriggers,
    pattern: Option<Regex>,
    exclude_pattern: Option<Regex>,
    is_rust_unwrap_rule: bool,
}

impl<'a> CompiledRule<'a> {
    fn compile(rule: &'a ReviewRule) -> Self {
        let include_globs = compile_globset(&rule.paths);
        let exclude_globs = compile_globset(&rule.exclude_paths);
        let diff_triggers = CompiledDiffTriggers::compile(&rule.diff_triggers);
        let (pattern, exclude_pattern) = if rule.engine == RuleEngine::Pattern {
            (
                rule.pattern.as_deref().and_then(|s| Regex::new(s).ok()),
                rule.exclude_pattern
                    .as_deref()
                    .and_then(|s| Regex::new(s).ok()),
            )
        } else {
            (None, None)
        };
        let is_rust_unwrap_rule = rule.id == RUST_NO_UNWRAP_RULE_ID;
        Self {
            rule,
            include_globs,
            exclude_globs,
            diff_triggers,
            pattern,
            exclude_pattern,
            is_rust_unwrap_rule,
        }
    }

    pub fn rule(&self) -> &'a ReviewRule {
        self.rule
    }

    fn matches_file(&self, file: &FileDiffContext) -> bool {
        if !self.rule.languages.is_empty() {
            let Some(file_lang) = file.language.as_deref() else {
                return false;
            };
            if !self
                .rule
                .languages
                .iter()
                .any(|l| l.eq_ignore_ascii_case(file_lang))
            {
                return false;
            }
        }
        if let Some(set) = &self.include_globs
            && !set.is_match(&file.rel_path)
        {
            return false;
        }
        if let Some(set) = &self.exclude_globs
            && set.is_match(&file.rel_path)
        {
            return false;
        }
        if !self.diff_triggers.is_match(&file.raw_unified_diff) {
            return false;
        }
        true
    }
}

/// Rules dispatched for a single file from a [`CompiledRuleSet`].
pub struct DispatchedRules<'c, 'a> {
    pub pattern_rules: Vec<&'c CompiledRule<'a>>,
    pub ast_rules: Vec<&'a ReviewRule>,
    pub ai_rules: Vec<&'a ReviewRule>,
}

/// Pre-compiled rule set reused across all files in a scan to avoid per-file glob/regex compilation.
pub struct CompiledRuleSet<'a> {
    rules: Vec<CompiledRule<'a>>,
}

impl<'a> CompiledRuleSet<'a> {
    /// Compiles all enabled rules once for repeated dispatch and pattern scanning.
    pub fn new(rules: &'a [ReviewRule]) -> Self {
        let compiled = rules
            .iter()
            .filter(|rule| rule.enabled)
            .map(CompiledRule::compile)
            .collect();
        Self { rules: compiled }
    }

    /// Deterministically selects which enabled rules apply to `file`.
    pub fn dispatch_for_file(&self, file: &FileDiffContext) -> DispatchedRules<'_, 'a> {
        let mut pattern_rules = Vec::new();
        let mut ast_rules = Vec::new();
        let mut ai_rules = Vec::new();

        for compiled in &self.rules {
            if !compiled.matches_file(file) {
                continue;
            }
            match compiled.rule.engine {
                RuleEngine::Pattern => pattern_rules.push(compiled),
                RuleEngine::Ast => ast_rules.push(compiled.rule),
                RuleEngine::Ai => ai_rules.push(compiled.rule),
                RuleEngine::External => {}
            }
        }
        DispatchedRules {
            pattern_rules,
            ast_rules,
            ai_rules,
        }
    }

    /// Runs pre-compiled deterministic pattern rules on `file`, filtered according to `filter_mode`.
    pub fn run_pattern_rules(
        &self,
        file: &FileDiffContext,
        rules: &[&CompiledRule<'a>],
        filter_mode: DiffFilterMode,
    ) -> Vec<ReviewFinding> {
        if rules.is_empty() {
            return Vec::new();
        }
        let lines: Vec<&str> = file.content.lines().collect();
        let mut findings = Vec::new();
        let mut rust_test_start_cache: Option<Option<usize>> = None;

        for compiled in rules {
            let rust_test_start_line = if compiled.is_rust_unwrap_rule
                && file.language.as_deref() == Some("rust")
            {
                *rust_test_start_cache
                    .get_or_insert_with(|| find_rust_test_start_line(&lines, file, filter_mode))
            } else {
                None
            };
            run_pattern_rule_on_lines(
                file,
                &lines,
                compiled.rule,
                compiled.pattern.as_ref(),
                compiled.exclude_pattern.as_ref(),
                rust_test_start_line,
                filter_mode,
                &mut findings,
            );
        }
        findings
    }
}

fn find_rust_test_start_line(
    lines: &[&str],
    file: &FileDiffContext,
    filter_mode: DiffFilterMode,
) -> Option<usize> {
    let search_limit = if filter_mode == DiffFilterMode::Added {
        file.added_new_lines
            .last()
            .copied()
            .map_or(0, |last| last.min(lines.len()))
    } else {
        lines.len()
    };
    lines[..search_limit]
        .iter()
        .position(|l| l.trim().starts_with("#[cfg(test)]"))
        .map(|i| i + 1)
}

#[allow(clippy::too_many_arguments)]
fn push_line_finding(
    file: &FileDiffContext,
    rule: &ReviewRule,
    re: &Regex,
    exclude_re: Option<&Regex>,
    line_no: usize,
    line_text: &str,
    findings: &mut Vec<ReviewFinding>,
) {
    if !re.is_match(line_text) {
        return;
    }
    if exclude_re.is_some_and(|ex| ex.is_match(line_text)) {
        return;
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

#[allow(clippy::too_many_arguments)]
fn run_pattern_rule_on_lines(
    file: &FileDiffContext,
    lines: &[&str],
    rule: &ReviewRule,
    pattern: Option<&Regex>,
    exclude_re: Option<&Regex>,
    rust_test_start_line: Option<usize>,
    filter_mode: DiffFilterMode,
    findings: &mut Vec<ReviewFinding>,
) {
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

    let Some(re) = pattern else {
        return;
    };

    if filter_mode == DiffFilterMode::Added {
        for &line_no in &file.added_new_lines {
            if rust_test_start_line.is_some_and(|start| line_no >= start) {
                break;
            }
            let Some(&line_text) = line_no.checked_sub(1).and_then(|i| lines.get(i)) else {
                continue;
            };
            push_line_finding(file, rule, re, exclude_re, line_no, line_text, findings);
        }
    } else {
        let scan_end =
            rust_test_start_line.map_or(lines.len(), |s| s.saturating_sub(1).min(lines.len()));
        for (idx, line_text) in lines[..scan_end].iter().enumerate() {
            push_line_finding(file, rule, re, exclude_re, idx + 1, line_text, findings);
        }
    }
}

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
    if rules.is_empty() {
        return Vec::new();
    }
    let mut findings = Vec::new();
    let lines: Vec<&str> = file.content.lines().collect();
    let mut rust_test_start_cache: Option<Option<usize>> = None;

    for rule in rules {
        let re = rule.pattern.as_deref().and_then(|s| Regex::new(s).ok());
        let exclude_re = rule
            .exclude_pattern
            .as_deref()
            .and_then(|s| Regex::new(s).ok());
        let rust_test_start_line = if rule.id == RUST_NO_UNWRAP_RULE_ID
            && file.language.as_deref() == Some("rust")
        {
            *rust_test_start_cache
                .get_or_insert_with(|| find_rust_test_start_line(&lines, file, filter_mode))
        } else {
            None
        };
        run_pattern_rule_on_lines(
            file,
            &lines,
            rule,
            re.as_ref(),
            exclude_re.as_ref(),
            rust_test_start_line,
            filter_mode,
            &mut findings,
        );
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
你必须严格依据给定的审查规则与 Git Diff，仅报告真实存在缺陷的新增或变更代码行，绝不虚构行号或编造不存在的问题。\n\
审查要求：\n\
1. 务必先核对每个变更块顶部的「外层作用域上下文」以及行首显式标注的新文件行号（如 `L876 +`）。\n\
2. 若某段变更位于较深缩进块内且更外层代码未完整展示，严禁臆测外层缺少条件守卫（如 `if`/`match`）、锁保护、边界校验或资源释放；只有在当前可见上下文中能够明确证实缺失时才可报告。\n\
3. 报告中的 `line` 必须使用以 `L<行号>` 标注的新文件行号，不要对已删除行（`---- -`）报错。\n\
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

    user.push_str("## 变更详情（含外层作用域与新文件行号）\n```diff\n");
    user.push_str(&format_ai_diff_context(file));
    user.push_str("\n```\n");

    (system_prompt, user)
}

const AI_DIFF_CHAR_BUDGET: usize = 16_000;
const HUNK_EXTRA_CONTEXT_LINES: usize = 5;
const MAX_ENCLOSING_SCOPES: usize = 8;

/// Formats file hunks with enclosing control-flow/function scope chains, expanded
/// surrounding lines from `file.content`, explicit new-file line numbers (`L<n>`),
/// and clean hunk-boundary truncation.
fn format_ai_diff_context(file: &FileDiffContext) -> String {
    if file.hunks.is_empty() || file.content.is_empty() {
        return file
            .raw_unified_diff
            .chars()
            .take(AI_DIFF_CHAR_BUDGET)
            .collect();
    }

    let file_lines: Vec<&str> = file.content.lines().collect();
    let total_lines = file_lines.len();
    let is_indent_lang = matches!(file.language.as_deref(), Some("python" | "yaml"));
    let mut out = String::new();
    let mut last_emitted_line = 0usize;
    let total_hunks = file.hunks.len();

    for (idx, hunk) in file.hunks.iter().enumerate() {
        let mut block = String::new();
        let hunk_lines = glint_platform::diff_hunk::unified_diff_lines(&hunk.patch);
        let first_new_line = hunk_lines
            .iter()
            .filter_map(|l| l.new_number)
            .min()
            .unwrap_or(hunk.new_start.max(1));
        let last_new_line = hunk_lines
            .iter()
            .filter_map(|l| l.new_number)
            .max()
            .unwrap_or(first_new_line);

        let extra_start = first_new_line
            .saturating_sub(HUNK_EXTRA_CONTEXT_LINES)
            .max(1)
            .max(last_emitted_line + 1);
        let extra_end = (last_new_line + HUNK_EXTRA_CONTEXT_LINES).min(total_lines);

        if idx > 0 {
            block.push('\n');
        }
        block.push_str(&format!("--- Hunk {}/{} ({}) ---\n", idx + 1, total_hunks, hunk.header));

        let scope_anchor = extra_start.min(first_new_line);
        let scopes = extract_enclosing_scopes(&file_lines, scope_anchor, is_indent_lang);
        let visible_scopes: Vec<_> = scopes
            .into_iter()
            .filter(|(line_no, _)| *line_no < scope_anchor)
            .collect();
        if !visible_scopes.is_empty() {
            block.push_str("// 外层作用域上下文:\n");
            for (line_no, text) in visible_scopes {
                block.push_str(&format!("// L{line_no}: {text}\n"));
            }
        }

        // Expanded leading context lines before the git -U3 hunk.
        for line_no in extra_start..first_new_line {
            if let Some(text) = file_lines.get(line_no - 1) {
                block.push_str(&format!("L{line_no}   {text}\n"));
            }
        }

        for dl in &hunk_lines {
            match dl.kind {
                gpui_glint::components::DiffLineKind::Added => {
                    if let Some(n) = dl.new_number {
                        block.push_str(&format!("L{n} + {}\n", dl.text));
                    } else {
                        block.push_str(&format!("+ {}\n", dl.text));
                    }
                }
                gpui_glint::components::DiffLineKind::Deleted => {
                    block.push_str(&format!("---- - {}\n", dl.text));
                }
                gpui_glint::components::DiffLineKind::Context => {
                    if let Some(n) = dl.new_number {
                        block.push_str(&format!("L{n}   {}\n", dl.text));
                    } else {
                        block.push_str(&format!("  {}\n", dl.text));
                    }
                }
            }
        }

        // Expanded trailing context lines after the git -U3 hunk (without overlapping next hunk).
        let next_hunk_start = file
            .hunks
            .get(idx + 1)
            .map(|h| h.new_start.max(1))
            .unwrap_or(total_lines + 1);
        let trail_end = extra_end.min(next_hunk_start.saturating_sub(1));
        for line_no in (last_new_line + 1)..=trail_end {
            if let Some(text) = file_lines.get(line_no - 1) {
                block.push_str(&format!("L{line_no}   {text}\n"));
            }
        }

        if !out.is_empty() && out.len() + block.len() > AI_DIFF_CHAR_BUDGET {
            let omitted = total_hunks - idx;
            out.push_str(&format!(
                "\n... (其余 {omitted} 个变更块因长度限制已省略，请仅基于以上完整变更块审查)\n"
            ));
            break;
        }
        if out.is_empty() && block.len() > AI_DIFF_CHAR_BUDGET {
            out.push_str(&block.chars().take(AI_DIFF_CHAR_BUDGET).collect::<String>());
            out.push_str("\n... (单个变更块过长已截断)\n");
            break;
        }
        out.push_str(&block);
        last_emitted_line = trail_end.max(last_new_line);
    }

    out.trim_end().to_owned()
}

/// Walks upward from `target_line` (1-indexed) to collect enclosing scope header lines
/// (functions, impl blocks, `if`/`match`/`for` guards) in outermost-to-innermost order.
fn extract_enclosing_scopes(
    file_lines: &[&str],
    target_line: usize,
    is_indent_lang: bool,
) -> Vec<(usize, String)> {
    if target_line <= 1 || file_lines.is_empty() {
        return Vec::new();
    }
    let anchor_idx = (target_line - 1).min(file_lines.len() - 1);
    let mut scopes = Vec::new();

    if is_indent_lang {
        let mut min_indent = leading_indent(file_lines[anchor_idx]);
        for row in (0..anchor_idx).rev() {
            let line = file_lines[row];
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                continue;
            }
            let indent = leading_indent(line);
            if indent < min_indent {
                min_indent = indent;
                if trimmed.ends_with(':') {
                    scopes.push((row + 1, truncate_scope_line(trimmed)));
                }
                if indent == 0 {
                    break;
                }
            }
        }
    } else {
        let mut brace_balance: i32 = 0;
        for row in (0..anchor_idx).rev() {
            let (opens, closes) = count_code_braces(file_lines[row]);
            brace_balance += closes;
            brace_balance -= opens;
            if brace_balance < 0 {
                let (header_row, header_text) = resolve_scope_header(file_lines, row);
                if scopes.last().is_none_or(|(prev, _)| *prev != header_row + 1) {
                    scopes.push((header_row + 1, truncate_scope_line(&header_text)));
                }
                brace_balance = 0;
                if leading_indent(file_lines[header_row]) == 0 {
                    break;
                }
            }
        }
    }

    scopes.reverse();
    if scopes.len() > MAX_ENCLOSING_SCOPES {
        scopes.drain(0..(scopes.len() - MAX_ENCLOSING_SCOPES));
    }
    scopes
}

fn leading_indent(line: &str) -> usize {
    line.bytes().take_while(|&b| b == b' ' || b == b'\t').count()
}

fn count_code_braces(line: &str) -> (i32, i32) {
    let mut opens = 0i32;
    let mut closes = 0i32;
    let bytes = line.as_bytes();
    let mut i = 0;
    let mut in_quote: Option<u8> = None;
    while i < bytes.len() {
        let b = bytes[i];
        if let Some(q) = in_quote {
            if b == b'\\' {
                i += 2;
                continue;
            }
            if b == q {
                in_quote = None;
            }
            i += 1;
            continue;
        }
        if b == b'/' && bytes.get(i + 1) == Some(&b'/') {
            break;
        }
        if b == b'"' || b == b'\'' {
            in_quote = Some(b);
            i += 1;
            continue;
        }
        if b == b'{' {
            opens += 1;
        } else if b == b'}' {
            closes += 1;
        }
        i += 1;
    }
    (opens, closes)
}

fn resolve_scope_header(file_lines: &[&str], brace_row: usize) -> (usize, String) {
    let trimmed = file_lines[brace_row].trim();
    let looks_like_continuation = trimmed == "{"
        || trimmed.starts_with(')')
        || trimmed.starts_with("&&")
        || trimmed.starts_with("||")
        || trimmed.starts_with("where ");
    if !looks_like_continuation {
        return (brace_row, trimmed.to_owned());
    }
    let start = brace_row.saturating_sub(5);
    for row in (start..brace_row).rev() {
        let cand = file_lines[row].trim();
        if cand.is_empty() || cand.starts_with("//") {
            continue;
        }
        if is_scope_header_start(cand) {
            return (row, format!("{cand} ... {{"));
        }
    }
    (brace_row, trimmed.to_owned())
}

fn is_scope_header_start(trimmed: &str) -> bool {
    const PREFIXES: &[&str] = &[
        "pub ", "fn ", "async ", "impl", "if ", "else", "for ", "while ", "loop", "match ",
        "func ", "class ", "struct ", "enum ", "trait ", "mod ", "switch ", "try", "catch",
        "function ", "export ",
    ];
    PREFIXES.iter().any(|p| trimmed.starts_with(p))
}

fn truncate_scope_line(text: &str) -> String {
    const MAX_LEN: usize = 120;
    let count = text.chars().count();
    if count <= MAX_LEN {
        text.to_owned()
    } else {
        let mut s: String = text.chars().take(MAX_LEN - 1).collect();
        s.push('…');
        s
    }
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

/// Computes a deterministic SHA-256 cache key for an AI file-level review job.
///
/// Any change to the file's diff hunks, active AI rules/prompts, repo guidelines,
/// filter mode, model override, or thinking level invalidates the cache key.
pub fn ai_hunk_cache_key(
    repo_key: &str,
    file: &FileDiffContext,
    filter_mode: DiffFilterMode,
    system_prompt: &str,
    user_prompt: &str,
    model_override: Option<&str>,
    thinking: Option<&str>,
) -> String {
    let mut hasher = Sha256::new();
    hasher.update(b"glint-review-ai-hunk-cache-v1\0");
    hasher.update(repo_key.as_bytes());
    hasher.update(b"\0");
    hasher.update(file.rel_path.as_bytes());
    hasher.update(b"\0");
    hasher.update(file.raw_unified_diff.as_bytes());
    hasher.update(b"\0");
    let mode_tag = match filter_mode {
        DiffFilterMode::Added => "added",
        DiffFilterMode::ModifiedFile => "modified_file",
        DiffFilterMode::Full => "full",
    };
    hasher.update(mode_tag.as_bytes());
    hasher.update(b"\0");
    hasher.update(model_override.unwrap_or("default").as_bytes());
    hasher.update(b"\0");
    hasher.update(thinking.unwrap_or("default").as_bytes());
    hasher.update(b"\0");
    hasher.update(system_prompt.as_bytes());
    hasher.update(b"\0");
    hasher.update(user_prompt.as_bytes());
    let digest = hasher.finalize();
    let mut hex = String::with_capacity(64);
    for b in digest {
        use std::fmt::Write as _;
        let _ = write!(&mut hex, "{b:02x}");
    }
    hex
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::RuleScope;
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

    #[test]
    fn ai_prompt_includes_enclosing_guard_scope_and_line_numbers() {
        let mut lines = vec![
            "fn run_scan(include_ai: bool) {",
            "    if include_ai && !rules.is_empty() {",
        ];
        for _ in 0..16 {
            lines.push("        do_work();");
        }
        lines.push("        query_cache();");
        lines.push("        finish();");
        lines.push("    }");
        lines.push("}");
        let content = format!("{}\n", lines.join("\n"));
        let diff = concat!(
            "--- a/src/scan.rs\n",
            "+++ b/src/scan.rs\n",
            "@@ -17,3 +17,4 @@\n",
            "         do_work();\n",
            "         do_work();\n",
            "+        query_cache();\n",
            "         finish();\n",
        );
        let file = FileDiffContext::from_raw_diff(
            Path::new("/repo"),
            "src/scan.rs".into(),
            diff.into(),
            content,
        );
        let rules = builtin_rules();
        let (_, _, ai_rules) = dispatch_rules_for_file(&file, &rules);
        let (sys, usr) = build_ai_review_prompt(&file, &ai_rules, None);
        assert!(sys.contains("外层作用域上下文"));
        assert!(usr.contains("// L1: fn run_scan(include_ai: bool) {"));
        assert!(usr.contains("// L2: if include_ai && !rules.is_empty() {"));
        assert!(usr.contains("L19 +         query_cache();"));
    }

    #[test]
    fn compiled_ruleset_matches_legacy_dispatch_and_pattern_execution() {
        let mut rules = builtin_rules();
        rules.push(ReviewRule {
            id: "custom/max-lines".into(),
            title: "文件过长".into(),
            engine: RuleEngine::Pattern,
            severity: Severity::Warning,
            category: "maintainability".into(),
            languages: vec!["rust".into()],
            paths: vec!["**/*.rs".into()],
            exclude_paths: vec![],
            diff_triggers: vec![],
            tags: vec![],
            message: "请拆分模块".into(),
            note: None,
            pattern: None,
            exclude_pattern: None,
            fix_replace: None,
            max_lines: Some(4),
            ast_yaml: None,
            body: String::new(),
            enabled: true,
            scope: RuleScope::Project,
            source_path: None,
        });
        rules.push(ReviewRule {
            id: "custom/fix-replace".into(),
            title: "替换 foo".into(),
            engine: RuleEngine::Pattern,
            severity: Severity::Info,
            category: "style".into(),
            languages: vec!["rust".into()],
            paths: vec!["src/**".into()],
            exclude_paths: vec![],
            diff_triggers: vec!["[invalid".into(), "added_hit".into()],
            tags: vec![],
            message: "改用 bar".into(),
            note: None,
            pattern: Some(r"foo_\w+".into()),
            exclude_pattern: Some(r"foo_ok".into()),
            fix_replace: Some("bar".into()),
            max_lines: None,
            ast_yaml: None,
            body: String::new(),
            enabled: true,
            scope: RuleScope::Project,
            source_path: None,
        });
        rules.push(ReviewRule {
            id: "custom/all-invalid-triggers".into(),
            title: "无效触发器".into(),
            engine: RuleEngine::Pattern,
            severity: Severity::Error,
            category: "bug".into(),
            languages: vec![],
            paths: vec!["**/*".into()],
            exclude_paths: vec![],
            diff_triggers: vec!["[unclosed".into()],
            tags: vec![],
            message: "never matches".into(),
            note: None,
            pattern: Some(".*".into()),
            exclude_pattern: None,
            fix_replace: None,
            max_lines: None,
            ast_yaml: None,
            body: String::new(),
            enabled: true,
            scope: RuleScope::Project,
            source_path: None,
        });

        let diff = "\
--- a/src/sample.rs
+++ b/src/sample.rs
@@ -1,4 +1,6 @@
 let old_u = a.unwrap();
+let added_hit = foo_bad(b.unwrap());
+let ignored = foo_ok();
 #[cfg(test)]
+fn t() { c.unwrap(); }
 fn end() {}
";
        let content = "\
let old_u = a.unwrap();
let added_hit = foo_bad(b.unwrap());
let ignored = foo_ok();
#[cfg(test)]
fn t() { c.unwrap(); }
fn end() {}
"
        .to_owned();
        let file = FileDiffContext::from_raw_diff(
            Path::new("/repo"),
            "src/sample.rs".into(),
            diff.into(),
            content,
        );

        let compiled = CompiledRuleSet::new(&rules);
        let (leg_pat, leg_ast, leg_ai) = dispatch_rules_for_file(&file, &rules);
        let dis = compiled.dispatch_for_file(&file);

        assert_eq!(
            dis.pattern_rules
                .iter()
                .map(|r| r.rule().id.as_str())
                .collect::<Vec<_>>(),
            leg_pat.iter().map(|r| r.id.as_str()).collect::<Vec<_>>()
        );
        assert_eq!(
            dis.ast_rules.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(),
            leg_ast.iter().map(|r| r.id.as_str()).collect::<Vec<_>>()
        );
        assert_eq!(
            dis.ai_rules.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(),
            leg_ai.iter().map(|r| r.id.as_str()).collect::<Vec<_>>()
        );
        assert!(
            !dis.pattern_rules
                .iter()
                .any(|r| r.rule().id == "custom/all-invalid-triggers")
        );

        for mode in [DiffFilterMode::Added, DiffFilterMode::ModifiedFile] {
            let legacy = run_pattern_rules(&file, &leg_pat, mode);
            let fast = compiled.run_pattern_rules(&file, &dis.pattern_rules, mode);
            let key = |f: &ReviewFinding| {
                (
                    f.rule_id.clone(),
                    f.line,
                    f.suggestion.clone(),
                    f.fingerprint.clone(),
                )
            };
            assert_eq!(
                fast.iter().map(key).collect::<Vec<_>>(),
                legacy.iter().map(key).collect::<Vec<_>>(),
                "mismatch in mode {mode:?}"
            );
        }

        let added = compiled.run_pattern_rules(&file, &dis.pattern_rules, DiffFilterMode::Added);
        assert!(added.iter().any(|f| f.rule_id == "custom/max-lines"));
        assert!(
            added
                .iter()
                .any(|f| f.rule_id == "custom/fix-replace"
                    && f.line == 2
                    && f.suggestion.as_deref() == Some("let added_hit = bar(b.unwrap());"))
        );
        assert!(
            !added
                .iter()
                .any(|f| f.rule_id == "builtin/rust-no-unwrap-in-prod" && f.line == 5)
        );
    }
}
