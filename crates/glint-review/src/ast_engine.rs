//! `ast-grep` (`sg`) rule execution engine (L3 — zero `gpui` dependency).
//!
//! Runs `.yaml` / `.yml` `ast-grep` rules via the `sg` / `ast-grep` CLI using
//! `--json=stream` and maps matches into [`ReviewFinding`] filtered by Git Diff.

use crate::diff_collector::FileDiffContext;
use crate::engine::finding_fingerprint;
use crate::model::{DiffFilterMode, ReviewFinding, ReviewRule, RuleEngine, Severity};
use serde::Deserialize;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Debug, Deserialize)]
struct SgPosition {
    /// 0-indexed line number in `ast-grep` JSON output.
    line: usize,
}

#[derive(Debug, Deserialize)]
struct SgRange {
    start: SgPosition,
    end: SgPosition,
}

#[derive(Debug, Deserialize)]
struct SgMatch {
    #[serde(rename = "ruleId", default)]
    rule_id: String,
    #[serde(default)]
    file: String,
    #[serde(default)]
    text: String,
    #[serde(default)]
    message: Option<String>,
    #[serde(default)]
    note: Option<String>,
    #[serde(default)]
    severity: Option<String>,
    #[serde(default)]
    replacement: Option<String>,
    range: SgRange,
}

/// Checks whether `sg` or `ast-grep` is available on PATH and returns the executable name.
pub fn detect_ast_grep_binary() -> Option<&'static str> {
    for bin in ["sg", "ast-grep"] {
        let mut cmd = Command::new(bin);
        cmd.arg("--version");
        #[cfg(target_os = "windows")]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }
        if let Ok(out) = cmd.output()
            && out.status.success()
        {
            return Some(bin);
        }
    }
    None
}

/// Executes all matching `ast-grep` rules against `files` and filters findings by `filter_mode`.
///
/// Returns `(findings, optional_notice)` so missing `sg` binary never breaks Pattern/AI review.
pub fn run_ast_grep_rules(
    repo_root: &Path,
    files: &[FileDiffContext],
    rules: &[&ReviewRule],
    filter_mode: DiffFilterMode,
) -> (Vec<ReviewFinding>, Option<String>) {
    if rules.is_empty() || files.is_empty() {
        return (Vec::new(), None);
    }

    let Some(bin) = detect_ast_grep_binary() else {
        return (
            Vec::new(),
            Some(
                "未检测到 ast-grep (`sg`)，已跳过 AST 规则；可通过 `scoop install ast-grep` 或 `cargo install ast-grep --locked` 安装。"
                    .to_owned(),
            ),
        );
    };

    let file_map: HashMap<String, &FileDiffContext> = files
        .iter()
        .map(|f| (normalize_rel(&f.rel_path), f))
        .collect();
    let rule_map: HashMap<&str, &ReviewRule> = rules.iter().map(|r| (r.id.as_str(), *r)).collect();

    let mut findings = Vec::new();
    let mut errors = Vec::new();

    for rule in rules {
        let target_files: Vec<PathBuf> = files.iter().map(|f| f.abs_path.clone()).collect();
        let output = if let Some(src_path) = rule.source_path.as_deref()
            && src_path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|ext| ext.eq_ignore_ascii_case("yaml") || ext.eq_ignore_ascii_case("yml"))
        {
            run_sg_with_rule_file(bin, repo_root, src_path, &target_files)
        } else if let Some(yaml) = rule.ast_yaml.as_deref()
            && !yaml.trim().is_empty()
        {
            run_sg_with_inline_yaml(bin, repo_root, yaml, &target_files)
        } else {
            continue;
        };

        match output {
            Ok(stdout) => {
                findings.extend(parse_ast_grep_stream(
                    &stdout,
                    repo_root,
                    &file_map,
                    &rule_map,
                    Some(rule),
                    filter_mode,
                ));
            }
            Err(err) => errors.push(format!("{}: {err}", rule.id)),
        }
    }

    let notice = if errors.is_empty() {
        None
    } else {
        Some(format!("部分 AST 规则执行失败：{}", errors.join("；")))
    };
    (findings, notice)
}

fn run_sg_with_rule_file(
    bin: &str,
    repo_root: &Path,
    rule_path: &Path,
    files: &[PathBuf],
) -> Result<String, String> {
    let mut cmd = Command::new(bin);
    cmd.args(["scan", "--rule"])
        .arg(rule_path)
        .arg("--json=stream")
        .args(files)
        .current_dir(repo_root);
    configure_hidden(&mut cmd);
    collect_sg_stdout(cmd)
}

fn run_sg_with_inline_yaml(
    bin: &str,
    repo_root: &Path,
    yaml: &str,
    files: &[PathBuf],
) -> Result<String, String> {
    let mut cmd = Command::new(bin);
    cmd.args(["scan", "--inline-rules", yaml, "--json=stream"])
        .args(files)
        .current_dir(repo_root);
    configure_hidden(&mut cmd);
    collect_sg_stdout(cmd)
}

fn configure_hidden(cmd: &mut Command) {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(not(target_os = "windows"))]
    let _ = cmd;
}

fn collect_sg_stdout(mut cmd: Command) -> Result<String, String> {
    let out = cmd.output().map_err(|e| format!("启动 ast-grep 失败: {e}"))?;
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    // `sg scan` exits with code 1 when error-severity matches are found; treat stdout with JSON as success.
    if !out.status.success() && stdout.trim().is_empty() {
        let stderr = String::from_utf8_lossy(&out.stderr).trim().to_owned();
        if !stderr.is_empty() {
            return Err(stderr);
        }
    }
    Ok(stdout)
}

/// Parses `sg scan --json=stream` JSONL output and filters findings against diff lines.
pub fn parse_ast_grep_stream(
    stdout: &str,
    repo_root: &Path,
    file_map: &HashMap<String, &FileDiffContext>,
    rule_map: &HashMap<&str, &ReviewRule>,
    fallback_rule: Option<&ReviewRule>,
    filter_mode: DiffFilterMode,
) -> Vec<ReviewFinding> {
    let mut out = Vec::new();
    for line in stdout.lines().map(str::trim).filter(|l| !l.is_empty()) {
        let Ok(m) = serde_json::from_str::<SgMatch>(line) else {
            continue;
        };
        let rel_path = to_repo_relative(repo_root, &m.file);
        let norm_rel = normalize_rel(&rel_path);
        let file_ctx = file_map.get(&norm_rel).copied();

        let start_line = m.range.start.line + 1;
        let end_line = (m.range.end.line + 1).max(start_line);

        match filter_mode {
            DiffFilterMode::Added => {
                let Some(ctx) = file_ctx else {
                    continue;
                };
                if !(start_line..=end_line).any(|l| ctx.added_new_lines.contains(&l)) {
                    continue;
                }
            }
            DiffFilterMode::ModifiedFile => {
                if file_ctx.is_none() {
                    continue;
                }
            }
            DiffFilterMode::Full => {}
        }

        let matched_rule = rule_map
            .get(m.rule_id.as_str())
            .copied()
            .or(fallback_rule);
        let rule_id = if m.rule_id.is_empty() {
            matched_rule
                .map(|r| r.id.clone())
                .unwrap_or_else(|| "ast-grep/rule".to_owned())
        } else {
            m.rule_id
        };
        let rule_title = matched_rule
            .map(|r| r.title.clone())
            .unwrap_or_else(|| rule_id.clone());
        let severity = m
            .severity
            .as_deref()
            .map(Severity::from_str_loose)
            .or_else(|| matched_rule.map(|r| r.severity))
            .unwrap_or(Severity::Warning);
        let message = m
            .message
            .filter(|s| !s.trim().is_empty())
            .or_else(|| matched_rule.map(|r| r.message.clone()))
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| rule_title.clone());
        let suggestion = m
            .replacement
            .filter(|s| !s.trim().is_empty())
            .map(|rep| format!("建议替换为：`{rep}`"))
            .or(m.note.filter(|s| !s.trim().is_empty()))
            .or_else(|| matched_rule.and_then(|r| r.note.clone()));
        let snippet = m
            .text
            .lines()
            .next()
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty());
        let fp_basis = snippet.as_deref().unwrap_or(message.as_str());
        let fp = finding_fingerprint(&rule_id, &rel_path, fp_basis);

        out.push(ReviewFinding {
            id: uuid::Uuid::new_v4().to_string(),
            rule_id,
            rule_title,
            engine: RuleEngine::Ast,
            severity,
            file_path: rel_path,
            line: start_line,
            end_line: Some(end_line),
            message,
            suggestion,
            code_snippet: snippet,
            fingerprint: fp,
        });
    }
    out
}

fn normalize_rel(p: &str) -> String {
    let cleaned = p.replace('\\', "/");
    let stripped = cleaned.strip_prefix("./").unwrap_or(&cleaned);
    if cfg!(windows) {
        stripped.to_ascii_lowercase()
    } else {
        stripped.to_owned()
    }
}

fn to_repo_relative(repo_root: &Path, file: &str) -> String {
    let raw_path = Path::new(file);
    let rel = if raw_path.is_absolute() {
        raw_path
            .strip_prefix(repo_root)
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_else(|_| {
                let norm_root = gpui_glint::paths::display_path(repo_root).replace('\\', "/");
                let norm_file = gpui_glint::paths::display_path(raw_path).replace('\\', "/");
                norm_file
                    .strip_prefix(&format!("{}/", norm_root.trim_end_matches('/')))
                    .unwrap_or(&norm_file)
                    .to_owned()
            })
    } else {
        file.to_owned()
    };
    rel.replace('\\', "/")
        .trim_start_matches("./")
        .to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_ast_grep_stream_and_filters_by_added_lines() {
        let diff = "--- a/pkg/svc.go\n+++ b/pkg/svc.go\n@@ -1,2 +1,3 @@\n defer a.Close()\n+defer b.Close()\n return nil\n";
        let content = "defer a.Close()\ndefer b.Close()\nreturn nil\n".to_owned();
        let file = FileDiffContext::from_raw_diff(
            Path::new("/repo"),
            "pkg/svc.go".into(),
            diff.into(),
            content,
        );
        let mut file_map = HashMap::new();
        file_map.insert(normalize_rel(&file.rel_path), &file);

        // Two matches: line 0 (1-indexed line 1, untouched) and line 1 (1-indexed line 2, added).
        let stream = concat!(
            r#"{"ruleId":"go/no-defer-in-loop","file":"pkg/svc.go","text":"defer a.Close()","message":"avoid defer in loop","severity":"error","range":{"start":{"line":0},"end":{"line":0}}}"#,
            "\n",
            r#"{"ruleId":"go/no-defer-in-loop","file":"pkg/svc.go","text":"defer b.Close()","message":"avoid defer in loop","severity":"error","replacement":"b.Close()","range":{"start":{"line":1},"end":{"line":1}}}"#,
            "\n"
        );

        let findings = parse_ast_grep_stream(
            stream,
            Path::new("/repo"),
            &file_map,
            &HashMap::new(),
            None,
            DiffFilterMode::Added,
        );
        assert_eq!(findings.len(), 1);
        assert_eq!(findings[0].engine, RuleEngine::Ast);
        assert_eq!(findings[0].line, 2);
        assert_eq!(findings[0].severity, Severity::Error);
        assert!(findings[0]
            .suggestion
            .as_deref()
            .is_some_and(|s| s.contains("b.Close()")));
    }
}
