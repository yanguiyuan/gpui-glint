//! Pure domain models for `glint-review` (L3 — zero `gpui` dependency).

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// What Git change scope a review run inspects.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ReviewTarget {
    WorkingTree,
    Staged,
    BranchDiff { base: String },
}

impl ReviewTarget {
    pub fn label(&self) -> String {
        match self {
            Self::WorkingTree => "工作区变更".to_owned(),
            Self::Staged => "已暂存变更".to_owned(),
            Self::BranchDiff { base } => format!("对比 {base}"),
        }
    }
}

/// How findings are filtered against the Git diff.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DiffFilterMode {
    /// Only report findings on added/modified lines in the diff.
    #[default]
    Added,
    /// Report findings anywhere in files touched by the diff.
    ModifiedFile,
    /// Do not filter by diff lines.
    Full,
}

impl DiffFilterMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Added => "仅变更行",
            Self::ModifiedFile => "变更文件全量",
            Self::Full => "全量不过滤",
        }
    }
}

/// Execution engine backing a review rule.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RuleEngine {
    /// Fast deterministic regex/pattern check (zero LLM cost).
    Pattern,
    /// Semantic LLM review rule injected when path/language/trigger matches.
    Ai,
    /// Structural `ast-grep` (`sg`) YAML rule.
    Ast,
    /// External SARIF 2.1.0 / Cargo Clippy diagnostic imported into review.
    External,
}

impl RuleEngine {
    pub fn label(self) -> &'static str {
        match self {
            Self::Pattern => "Pattern",
            Self::Ai => "AI",
            Self::Ast => "AST",
            Self::External => "SARIF",
        }
    }
}

/// Severity level of a rule or finding.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    Error,
    #[default]
    Warning,
    Info,
}

impl Severity {
    pub fn label(self) -> &'static str {
        match self {
            Self::Error => "Error",
            Self::Warning => "Warning",
            Self::Info => "Info",
        }
    }

    pub fn from_str_loose(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "error" | "critical" | "high" => Self::Error,
            "info" | "hint" | "low" | "note" => Self::Info,
            _ => Self::Warning,
        }
    }
}

/// Four-tier zero-intrusion rule origin.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum RuleScope {
    Builtin,
    Global,
    Profile(String),
    Project,
    Adhoc,
}

impl RuleScope {
    pub fn label(&self) -> String {
        match self {
            Self::Builtin => "内置".to_owned(),
            Self::Global => "全局".to_owned(),
            Self::Profile(name) => format!("Profile:{name}"),
            Self::Project => "项目".to_owned(),
            Self::Adhoc => "临时".to_owned(),
        }
    }

    pub fn priority(&self) -> u8 {
        match self {
            Self::Builtin => 1,
            Self::Global => 2,
            Self::Profile(_) => 3,
            Self::Project => 4,
            Self::Adhoc => 5,
        }
    }
}

/// Unified review rule across Pattern, AI, and AST engines.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReviewRule {
    pub id: String,
    pub title: String,
    pub engine: RuleEngine,
    pub severity: Severity,
    pub category: String,
    pub languages: Vec<String>,
    pub paths: Vec<String>,
    pub exclude_paths: Vec<String>,
    /// Optional regex triggers evaluated against unified diff text before activating AI rules.
    pub diff_triggers: Vec<String>,
    pub tags: Vec<String>,
    /// Short explanation displayed when the rule fires.
    pub message: String,
    /// Optional actionable fix hint.
    pub note: Option<String>,
    /// Regex pattern for `RuleEngine::Pattern`.
    pub pattern: Option<String>,
    /// Optional line-level exclusion regex for `RuleEngine::Pattern`.
    pub exclude_pattern: Option<String>,
    /// Optional replacement template for `RuleEngine::Pattern`.
    pub fix_replace: Option<String>,
    /// Raw `ast-grep` YAML document for `RuleEngine::Ast`.
    pub ast_yaml: Option<String>,
    /// Markdown body for `RuleEngine::Ai` (checklist, bad/good examples, false-positive guards).
    pub body: String,
    /// Effective enabled state after applying project `binding.toml` overrides.
    pub enabled: bool,
    pub scope: RuleScope,
    /// On-disk path inside `~/.glint/review/...` (None for Builtin / Adhoc).
    pub source_path: Option<PathBuf>,
}

/// Single diagnostic finding produced by any engine.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReviewFinding {
    pub id: String,
    pub rule_id: String,
    pub rule_title: String,
    pub engine: RuleEngine,
    pub severity: Severity,
    pub file_path: String,
    /// 1-indexed line number in the new file.
    pub line: usize,
    pub end_line: Option<usize>,
    pub message: String,
    pub suggestion: Option<String>,
    pub code_snippet: Option<String>,
    /// Stable fingerprint for suppressing false positives across runs.
    pub fingerprint: String,
}

/// Aggregated summary of one completed review run.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReviewReport {
    pub run_id: String,
    pub repo_key: String,
    pub target_label: String,
    pub scanned_files: usize,
    pub applied_pattern_rules: usize,
    pub applied_ast_rules: usize,
    pub applied_ai_rules: usize,
    pub findings: Vec<ReviewFinding>,
    pub ai_model_used: Option<String>,
    pub ai_error: Option<String>,
    pub ast_notice: Option<String>,
    pub created_at: String,
}

impl ReviewReport {
    pub fn count_by_severity(&self, severity: Severity) -> usize {
        self.findings
            .iter()
            .filter(|f| f.severity == severity)
            .count()
    }
}

/// Persisted health metrics for a rule.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RuleMetrics {
    pub hits: u64,
    pub accepted: u64,
    pub dismissed: u64,
}
