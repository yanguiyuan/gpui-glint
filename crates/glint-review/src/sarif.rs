//! SARIF 2.1.0 & Cargo Clippy JSON importer with Git Diff filtering (L3).
//!
//! Unifies output from `semgrep --sarif`, `golangci-lint run --out-format=sarif`,
//! `eslint -f @microsoft/eslint-formatter-sarif`, and native `cargo clippy --message-format=json`
//! into [`ReviewFinding`], filtering to changed lines or touched files just like Reviewdog.

use crate::diff_collector::FileDiffContext;
use crate::engine::finding_fingerprint;
use crate::model::{DiffFilterMode, ReviewFinding, RuleEngine, Severity};
use serde::Deserialize;
use std::collections::HashMap;
use std::path::Path;
use std::process::Command;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExternalScannerPreset {
    GolangciLint,
    CargoClippy,
    Semgrep,
}

impl ExternalScannerPreset {
    pub fn label(self) -> &'static str {
        match self {
            Self::GolangciLint => "golangci-lint",
            Self::CargoClippy => "cargo clippy",
            Self::Semgrep => "semgrep",
        }
    }
}

// ── SARIF 2.1.0 subset schema ───────────────────────────────────────────────

#[derive(Debug, Deserialize)]
struct SarifLog {
    #[serde(default)]
    runs: Vec<SarifRun>,
}

#[derive(Debug, Deserialize)]
struct SarifRun {
    #[serde(default)]
    tool: Option<SarifTool>,
    #[serde(default)]
    results: Vec<SarifResult>,
}

#[derive(Debug, Deserialize)]
struct SarifTool {
    driver: SarifDriver,
}

#[derive(Debug, Deserialize)]
struct SarifDriver {
    #[serde(default)]
    name: String,
    #[serde(default)]
    rules: Vec<SarifRuleDescriptor>,
}

#[derive(Debug, Deserialize)]
struct SarifRuleDescriptor {
    id: String,
    #[serde(rename = "shortDescription", default)]
    short_description: Option<SarifMessage>,
    #[serde(rename = "defaultConfiguration", default)]
    default_configuration: Option<SarifDefaultConfig>,
}

#[derive(Debug, Deserialize)]
struct SarifDefaultConfig {
    #[serde(default)]
    level: Option<String>,
}

#[derive(Debug, Deserialize)]
struct SarifResult {
    #[serde(rename = "ruleId", default)]
    rule_id: Option<String>,
    #[serde(default)]
    level: Option<String>,
    #[serde(default)]
    message: Option<SarifMessage>,
    #[serde(default)]
    locations: Vec<SarifLocation>,
    #[serde(default)]
    fixes: Vec<SarifFix>,
}

#[derive(Debug, Deserialize)]
struct SarifMessage {
    #[serde(default)]
    text: Option<String>,
    #[serde(default)]
    markdown: Option<String>,
}

#[derive(Debug, Deserialize)]
struct SarifLocation {
    #[serde(rename = "physicalLocation", default)]
    physical_location: Option<SarifPhysicalLocation>,
}

#[derive(Debug, Deserialize)]
struct SarifPhysicalLocation {
    #[serde(rename = "artifactLocation", default)]
    artifact_location: Option<SarifArtifactLocation>,
    #[serde(default)]
    region: Option<SarifRegion>,
}

#[derive(Debug, Deserialize)]
struct SarifArtifactLocation {
    #[serde(default)]
    uri: String,
}

#[derive(Debug, Deserialize)]
struct SarifRegion {
    #[serde(rename = "startLine", default)]
    start_line: Option<usize>,
    #[serde(rename = "endLine", default)]
    end_line: Option<usize>,
    #[serde(default)]
    snippet: Option<SarifSnippet>,
}

#[derive(Debug, Deserialize)]
struct SarifSnippet {
    #[serde(default)]
    text: Option<String>,
}

#[derive(Debug, Deserialize)]
struct SarifFix {
    #[serde(default)]
    description: Option<SarifMessage>,
}

/// Parses a SARIF 2.1.0 JSON string and filters results against `files` using `filter_mode`.
pub fn parse_sarif_json(
    raw_json: &str,
    repo_root: &Path,
    files: &[FileDiffContext],
    filter_mode: DiffFilterMode,
) -> Result<Vec<ReviewFinding>, String> {
    let log: SarifLog =
        serde_json::from_str(raw_json).map_err(|e| format!("解析 SARIF 2.1.0 JSON 失败: {e}"))?;

    let file_map: HashMap<String, &FileDiffContext> = files
        .iter()
        .map(|f| (normalize_key(&f.rel_path), f))
        .collect();

    let mut findings = Vec::new();
    for run in log.runs {
        let tool_name = run
            .tool
            .as_ref()
            .map(|t| t.driver.name.trim())
            .filter(|n| !n.is_empty())
            .unwrap_or("sarif")
            .to_owned();

        let mut rule_titles: HashMap<String, String> = HashMap::new();
        let mut rule_levels: HashMap<String, Severity> = HashMap::new();
        if let Some(tool) = &run.tool {
            for r in &tool.driver.rules {
                if let Some(desc) = r
                    .short_description
                    .as_ref()
                    .and_then(|m| m.text.as_deref().or(m.markdown.as_deref()))
                {
                    rule_titles.insert(r.id.clone(), desc.to_owned());
                }
                if let Some(lvl) = r
                    .default_configuration
                    .as_ref()
                    .and_then(|c| c.level.as_deref())
                {
                    rule_levels.insert(r.id.clone(), Severity::from_str_loose(lvl));
                }
            }
        }

        for result in run.results {
            let Some(phys) = result
                .locations
                .iter()
                .find_map(|l| l.physical_location.as_ref())
            else {
                continue;
            };
            let Some(uri) = phys
                .artifact_location
                .as_ref()
                .map(|a| a.uri.as_str())
                .filter(|u| !u.is_empty())
            else {
                continue;
            };

            let rel_path = normalize_sarif_uri(repo_root, uri);
            let file_ctx = file_map.get(&normalize_key(&rel_path)).copied();
            let start_line = phys
                .region
                .as_ref()
                .and_then(|r| r.start_line)
                .unwrap_or(1)
                .max(1);
            let end_line = phys
                .region
                .as_ref()
                .and_then(|r| r.end_line)
                .unwrap_or(start_line)
                .max(start_line);

            if !passes_diff_filter(file_ctx, start_line, end_line, filter_mode) {
                continue;
            }

            let raw_rule_id = result
                .rule_id
                .clone()
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| "diagnostic".to_owned());
            let rule_id = format!("{}/{}", tool_name.to_ascii_lowercase(), raw_rule_id);
            let rule_title = rule_titles
                .get(&raw_rule_id)
                .cloned()
                .unwrap_or_else(|| raw_rule_id.clone());
            let severity = result
                .level
                .as_deref()
                .map(Severity::from_str_loose)
                .or_else(|| rule_levels.get(&raw_rule_id).copied())
                .unwrap_or(Severity::Warning);
            let message = result
                .message
                .as_ref()
                .and_then(|m| m.text.as_deref().or(m.markdown.as_deref()))
                .unwrap_or(&rule_title)
                .trim()
                .to_owned();
            let suggestion = result.fixes.iter().find_map(|fix| {
                fix.description
                    .as_ref()
                    .and_then(|d| d.text.as_deref().or(d.markdown.as_deref()))
                    .map(|s| s.trim().to_owned())
                    .filter(|s| !s.is_empty())
            });
            let snippet = phys
                .region
                .as_ref()
                .and_then(|r| r.snippet.as_ref())
                .and_then(|s| s.text.as_deref())
                .map(|s| s.trim().to_owned())
                .filter(|s| !s.is_empty())
                .or_else(|| {
                    file_ctx.and_then(|ctx| {
                        ctx.content
                            .lines()
                            .nth(start_line - 1)
                            .map(|l| l.trim().to_owned())
                            .filter(|l| !l.is_empty())
                    })
                });
            let fp_basis = snippet.as_deref().unwrap_or(message.as_str());
            let fp = finding_fingerprint(&rule_id, &rel_path, fp_basis);

            findings.push(ReviewFinding {
                id: uuid::Uuid::new_v4().to_string(),
                rule_id,
                rule_title,
                engine: RuleEngine::External,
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
    }

    Ok(findings)
}

// ── Native Cargo Clippy JSON (`cargo clippy --message-format=json`) ─────────

#[derive(Debug, Deserialize)]
struct CargoMessageLine {
    reason: String,
    #[serde(default)]
    message: Option<RustcDiagnostic>,
}

#[derive(Debug, Deserialize)]
struct RustcDiagnostic {
    #[serde(default)]
    message: String,
    #[serde(default)]
    level: String,
    #[serde(default)]
    code: Option<RustcCode>,
    #[serde(default)]
    spans: Vec<RustcSpan>,
    #[serde(default)]
    children: Vec<RustcChild>,
}

#[derive(Debug, Deserialize)]
struct RustcCode {
    code: String,
}

#[derive(Debug, Deserialize)]
struct RustcSpan {
    file_name: String,
    line_start: usize,
    line_end: usize,
    #[serde(default)]
    is_primary: bool,
    #[serde(default)]
    suggested_replacement: Option<String>,
}

#[derive(Debug, Deserialize)]
struct RustcChild {
    #[serde(default)]
    level: String,
    #[serde(default)]
    message: String,
    #[serde(default)]
    spans: Vec<RustcSpan>,
}

/// Parses `cargo clippy --message-format=json` JSONL output and filters by Git Diff.
pub fn parse_cargo_clippy_json(
    stdout: &str,
    repo_root: &Path,
    files: &[FileDiffContext],
    filter_mode: DiffFilterMode,
) -> Vec<ReviewFinding> {
    let file_map: HashMap<String, &FileDiffContext> = files
        .iter()
        .map(|f| (normalize_key(&f.rel_path), f))
        .collect();
    let mut findings = Vec::new();

    for line in stdout.lines().map(str::trim).filter(|l| !l.is_empty()) {
        let Ok(entry) = serde_json::from_str::<CargoMessageLine>(line) else {
            continue;
        };
        if entry.reason != "compiler-message" {
            continue;
        }
        let Some(diag) = entry.message else {
            continue;
        };
        if diag.level != "error" && diag.level != "warning" {
            continue;
        }
        let Some(span) = diag
            .spans
            .iter()
            .find(|s| s.is_primary)
            .or_else(|| diag.spans.first())
        else {
            continue;
        };

        let rel_path = normalize_sarif_uri(repo_root, &span.file_name);
        let file_ctx = file_map.get(&normalize_key(&rel_path)).copied();
        let start_line = span.line_start.max(1);
        let end_line = span.line_end.max(start_line);
        if !passes_diff_filter(file_ctx, start_line, end_line, filter_mode) {
            continue;
        }

        let code = diag
            .code
            .as_ref()
            .map(|c| c.code.clone())
            .unwrap_or_else(|| "clippy".to_owned());
        let rule_id = format!("clippy/{code}");
        let severity = Severity::from_str_loose(&diag.level);
        let suggestion = diag
            .children
            .iter()
            .find(|c| c.level == "help")
            .map(|c| {
                let rep = c
                    .spans
                    .iter()
                    .find_map(|s| s.suggested_replacement.as_deref())
                    .filter(|s| !s.trim().is_empty());
                match rep {
                    Some(r) => format!("{} (`{r}`)", c.message),
                    None => c.message.clone(),
                }
            });
        let snippet = file_ctx.and_then(|ctx| {
            ctx.content
                .lines()
                .nth(start_line - 1)
                .map(|l| l.trim().to_owned())
                .filter(|l| !l.is_empty())
        });
        let fp_basis = snippet.as_deref().unwrap_or(diag.message.as_str());
        let fp = finding_fingerprint(&rule_id, &rel_path, fp_basis);

        findings.push(ReviewFinding {
            id: uuid::Uuid::new_v4().to_string(),
            rule_id,
            rule_title: code,
            engine: RuleEngine::External,
            severity,
            file_path: rel_path,
            line: start_line,
            end_line: Some(end_line),
            message: diag.message,
            suggestion,
            code_snippet: snippet,
            fingerprint: fp,
        });
    }
    findings
}

/// Imports a `.sarif` or Cargo Clippy JSON file from disk and filters against `files`.
pub fn import_report_file(
    report_path: &Path,
    repo_root: &Path,
    files: &[FileDiffContext],
    filter_mode: DiffFilterMode,
) -> Result<Vec<ReviewFinding>, String> {
    let raw = std::fs::read_to_string(report_path)
        .map_err(|e| format!("读取报告文件 {} 失败: {e}", report_path.display()))?;
    if raw.trim_start().starts_with('{') && raw.contains("\"runs\"") {
        parse_sarif_json(&raw, repo_root, files, filter_mode)
    } else if raw.contains("\"compiler-message\"") {
        Ok(parse_cargo_clippy_json(&raw, repo_root, files, filter_mode))
    } else {
        parse_sarif_json(&raw, repo_root, files, filter_mode)
    }
}

/// Runs a preset external scanner (`golangci-lint`, `cargo clippy`, `semgrep`) and returns filtered findings.
pub fn run_external_scanner(
    preset: ExternalScannerPreset,
    repo_root: &Path,
    files: &[FileDiffContext],
    filter_mode: DiffFilterMode,
) -> Result<Vec<ReviewFinding>, String> {
    let mut cmd = match preset {
        ExternalScannerPreset::GolangciLint => {
            let mut c = Command::new("golangci-lint");
            c.args(["run", "--out-format=sarif", "./..."]);
            c
        }
        ExternalScannerPreset::CargoClippy => {
            let mut c = Command::new("cargo");
            c.args(["clippy", "--message-format=json", "--quiet"]);
            c
        }
        ExternalScannerPreset::Semgrep => {
            let mut c = Command::new("semgrep");
            c.args(["scan", "--sarif", "--quiet"]);
            for f in files {
                c.arg(&f.rel_path);
            }
            c
        }
    };
    cmd.current_dir(repo_root);
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }

    let out = cmd.output().map_err(|e| {
        format!(
            "无法启动 {}（请确认已安装并在 PATH 中）：{e}",
            preset.label()
        )
    })?;
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    if stdout.trim().is_empty() && !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr).trim().to_owned();
        if stderr.contains("Shim: Could not create process")
            || stderr.contains("Shim: Could not determine")
        {
            return Err(format!(
                "无法启动 {}：本地 Scoop shim 指向的可执行文件缺失或已损坏，请前往「应用管理」重新安装或修复。",
                preset.label()
            ));
        }
        return Err(if stderr.is_empty() {
            format!("{} 执行失败（无输出）", preset.label())
        } else {
            stderr
        });
    }

    match preset {
        ExternalScannerPreset::CargoClippy => {
            Ok(parse_cargo_clippy_json(&stdout, repo_root, files, filter_mode))
        }
        ExternalScannerPreset::GolangciLint | ExternalScannerPreset::Semgrep => {
            parse_sarif_json(&stdout, repo_root, files, filter_mode)
        }
    }
}

fn passes_diff_filter(
    file_ctx: Option<&FileDiffContext>,
    start_line: usize,
    end_line: usize,
    filter_mode: DiffFilterMode,
) -> bool {
    match filter_mode {
        DiffFilterMode::Added => file_ctx.is_some_and(|ctx| {
            (start_line..=end_line).any(|l| ctx.added_new_lines.contains(&l))
        }),
        DiffFilterMode::ModifiedFile => file_ctx.is_some(),
        DiffFilterMode::Full => true,
    }
}

fn normalize_key(p: &str) -> String {
    let cleaned = p.replace('\\', "/");
    let stripped = cleaned.strip_prefix("./").unwrap_or(&cleaned);
    if cfg!(windows) {
        stripped.to_ascii_lowercase()
    } else {
        stripped.to_owned()
    }
}

fn normalize_sarif_uri(repo_root: &Path, uri: &str) -> String {
    let mut s = uri.trim().to_owned();
    if let Some(rest) = s.strip_prefix("file:///") {
        // Windows `file:///D:/a/b` -> `D:/a/b`; Unix `file:///home/a` -> `/home/a`
        let bytes = rest.as_bytes();
        if bytes.len() >= 2 && bytes[1] == b':' {
            s = rest.to_owned();
        } else {
            s = format!("/{rest}");
        }
    }
    s = s.replace("%20", " ").replace('\\', "/");
    let norm_root = gpui_glint::paths::display_path(repo_root)
        .replace('\\', "/")
        .trim_end_matches('/')
        .to_owned();
    let rel = if cfg!(windows) {
        let lower_s = s.to_ascii_lowercase();
        let lower_prefix = format!("{}/", norm_root.to_ascii_lowercase());
        if lower_s.starts_with(&lower_prefix) {
            s[lower_prefix.len()..].to_owned()
        } else {
            s
        }
    } else if let Some(rest) = s.strip_prefix(&format!("{norm_root}/")) {
        rest.to_owned()
    } else {
        s
    };
    rel.trim_start_matches("./").to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_sarif_210_and_filters_to_added_diff_lines() {
        let diff = "--- a/src/auth.go\n+++ b/src/auth.go\n@@ -10,2 +10,3 @@\n old()\n+query(\"SELECT \" + user)\n ok()\n";
        let content = "\n".repeat(10) + "query(\"SELECT \" + user)\nok()\n";
        let file = FileDiffContext::from_raw_diff(
            Path::new("/repo"),
            "src/auth.go".into(),
            diff.into(),
            content,
        );
        let sarif = r#"{
          "version": "2.1.0",
          "runs": [{
            "tool": {
              "driver": {
                "name": "Semgrep",
                "rules": [{
                  "id": "go.lang.security.sqli",
                  "shortDescription": { "text": "SQL Injection" },
                  "defaultConfiguration": { "level": "error" }
                }]
              }
            },
            "results": [
              {
                "ruleId": "go.lang.security.sqli",
                "level": "error",
                "message": { "text": "Avoid string concatenation in SQL query" },
                "locations": [{
                  "physicalLocation": {
                    "artifactLocation": { "uri": "file:///repo/src/auth.go" },
                    "region": { "startLine": 11, "endLine": 11 }
                  }
                }],
                "fixes": [{ "description": { "text": "Use parameterized query" } }]
              },
              {
                "ruleId": "go.lang.security.sqli",
                "level": "warning",
                "message": { "text": "Legacy line untouched in diff" },
                "locations": [{
                  "physicalLocation": {
                    "artifactLocation": { "uri": "src/auth.go" },
                    "region": { "startLine": 3, "endLine": 3 }
                  }
                }]
              }
            ]
          }]
        }"#;

        let findings = parse_sarif_json(
            sarif,
            Path::new("/repo"),
            &[file],
            DiffFilterMode::Added,
        )
        .unwrap();
        assert_eq!(findings.len(), 1);
        assert_eq!(findings[0].rule_id, "semgrep/go.lang.security.sqli");
        assert_eq!(findings[0].engine, RuleEngine::External);
        assert_eq!(findings[0].severity, Severity::Error);
        assert_eq!(findings[0].line, 11);
        assert_eq!(
            findings[0].suggestion.as_deref(),
            Some("Use parameterized query")
        );
    }

    #[test]
    fn parses_cargo_clippy_json_and_filters_by_diff() {
        let diff = "--- a/src/lib.rs\n+++ b/src/lib.rs\n@@ -1,1 +1,2 @@\n fn a() {}\n+let x = vec![].len() == 0;\n";
        let content = "fn a() {}\nlet x = vec![].len() == 0;\n".to_owned();
        let file = FileDiffContext::from_raw_diff(
            Path::new("/repo"),
            "src/lib.rs".into(),
            diff.into(),
            content,
        );
        let jsonl = r#"{"reason":"compiler-message","message":{"message":"length comparison to zero","code":{"code":"clippy::len_zero"},"level":"warning","spans":[{"file_name":"src/lib.rs","line_start":2,"line_end":2,"is_primary":true}],"children":[{"level":"help","message":"using `is_empty` is clearer","spans":[{"file_name":"src/lib.rs","line_start":2,"line_end":2,"is_primary":true,"suggested_replacement":"vec![].is_empty()"}]}]}}"#;
        let findings = parse_cargo_clippy_json(
            jsonl,
            Path::new("/repo"),
            &[file],
            DiffFilterMode::Added,
        );
        assert_eq!(findings.len(), 1);
        assert_eq!(findings[0].rule_id, "clippy/clippy::len_zero");
        assert_eq!(findings[0].line, 2);
        assert!(findings[0]
            .suggestion
            .as_deref()
            .is_some_and(|s| s.contains("is_empty")));
    }
}
