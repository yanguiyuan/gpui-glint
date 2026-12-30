//! Shared Agent & MCP tool catalog and executor for `glint-review` (L3 — zero `gpui` dependency).
//!
//! Exposed simultaneously to:
//! 1. Built-in `glint-agent` via `HostTools` (`glint-workbench/src/api_tools.rs`)
//! 2. External MCP clients via `glint-workbench --mcp` (`glint-api` loopback MCP bridge)

use crate::ast_engine::run_ast_grep_rules;
use crate::diff_collector::collect_diffs;
use crate::engine::CompiledRuleSet;
use crate::fingerprint::resolve_repo_fingerprint;
use crate::model::{DiffFilterMode, ReviewRule, ReviewTarget, RuleEngine, RuleScope, Severity};
use crate::pack_sync::{bind_pack_to_project, subscribe_pack};
use crate::rule_store::RuleStore;
use crate::storage::ReviewStorage;
use regex::Regex;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

/// Returns the MCP-compatible JSON schema catalog for all `glint_review_*` tools.
pub fn tool_catalog() -> Vec<Value> {
    vec![
        json!({
            "name": "glint_review_list_rules",
            "description": "List resolved Code Review rules (Builtin, Global, Profile/Subscribed, read-only Repository rules under .glint/review/ or .agents/review/, and local Project rules) for a repository, including enabled state, engine, severity, scope, and hit/dismiss metrics.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "repo_path": {
                        "type": "string",
                        "description": "Optional repository path. Defaults to the active project in Glint Workbench."
                    },
                    "engine": {
                        "type": "string",
                        "enum": ["pattern", "ast", "ai"],
                        "description": "Optional engine filter."
                    },
                    "include_disabled": {
                        "type": "boolean",
                        "description": "Whether to include disabled rules (defaults to true)."
                    }
                }
            },
            "annotations": { "readOnlyHint": true }
        }),
        json!({
            "name": "glint_review_add_rule",
            "description": "Create or update a zero-intrusion Code Review rule stored under ~/.glint/review/ (never modifies the target repository). Use when the user asks to codify a review rule, forbid a pattern, or prevent a recurring bug.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "title": {
                        "type": "string",
                        "description": "Short human-readable rule title."
                    },
                    "id": {
                        "type": "string",
                        "description": "Optional stable kebab-case rule ID (e.g. 'no-raw-sql-concat'). Auto-generated from title if omitted."
                    },
                    "engine": {
                        "type": "string",
                        "enum": ["pattern", "ast", "ai"],
                        "description": "Rule execution engine: 'pattern' for deterministic regex on diff lines, 'ast' for ast-grep structural rules, 'ai' for semantic LLM review rules."
                    },
                    "severity": {
                        "type": "string",
                        "enum": ["error", "warning", "info"],
                        "description": "Severity level (defaults to 'warning')."
                    },
                    "scope": {
                        "type": "string",
                        "enum": ["project", "global"],
                        "description": "Where to save the rule: 'project' (bound to current repo under ~/.glint/review/projects/<key>/) or 'global' (all repos). Defaults to 'project'."
                    },
                    "category": {
                        "type": "string",
                        "description": "Category tag such as 'security', 'correctness', 'performance', 'architecture', or 'style'."
                    },
                    "languages": {
                        "type": "array",
                        "items": { "type": "string" },
                        "description": "Optional language filters (e.g. ['rust', 'go', 'typescript'])."
                    },
                    "paths": {
                        "type": "array",
                        "items": { "type": "string" },
                        "description": "File glob patterns to match (defaults to ['**/*'])."
                    },
                    "exclude_paths": {
                        "type": "array",
                        "items": { "type": "string" },
                        "description": "File glob patterns to exclude (e.g. ['**/*_test.go', '**/tests/**'])."
                    },
                    "diff_triggers": {
                        "type": "array",
                        "items": { "type": "string" },
                        "description": "Optional regex triggers against unified diff text to lazily activate AI rules."
                    },
                    "tags": {
                        "type": "array",
                        "items": { "type": "string" },
                        "description": "Optional search tags."
                    },
                    "message": {
                        "type": "string",
                        "description": "Diagnostic message shown when the rule fires (defaults to title)."
                    },
                    "note": {
                        "type": "string",
                        "description": "Optional remediation / fix suggestion."
                    },
                    "pattern": {
                        "type": "string",
                        "description": "Required when engine='pattern': Rust regex matched against added/modified diff lines."
                    },
                    "exclude_pattern": {
                        "type": "string",
                        "description": "Optional line-level exclusion regex for engine='pattern'."
                    },
                    "ast_yaml": {
                        "type": "string",
                        "description": "Full ast-grep YAML rule document for engine='ast'. Alternatively pass ast_pattern + language."
                    },
                    "ast_pattern": {
                        "type": "string",
                        "description": "Shorthand ast-grep pattern (used with language to build ast_yaml when ast_yaml is omitted)."
                    },
                    "language": {
                        "type": "string",
                        "description": "Target language for ast_pattern shorthand (e.g. 'rust', 'go', 'typescript', 'python')."
                    },
                    "body": {
                        "type": "string",
                        "description": "Markdown checklist, bad/good examples, and false-positive guards (recommended for engine='ai')."
                    },
                    "repo_path": {
                        "type": "string",
                        "description": "Optional repository path for scope='project'. Defaults to the active project."
                    }
                },
                "required": ["title", "engine"]
            },
            "annotations": { "readOnlyHint": false }
        }),
        json!({
            "name": "glint_review_delete_rule",
            "description": "Delete a user-managed Code Review rule file from ~/.glint/review/ by rule_id. Built-in and read-only repository rules cannot be deleted (use glint_review_toggle_rule to disable them locally).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "rule_id": {
                        "type": "string",
                        "description": "Exact ID of the rule to delete."
                    },
                    "repo_path": {
                        "type": "string",
                        "description": "Optional repository path. Defaults to the active project."
                    }
                },
                "required": ["rule_id"]
            },
            "annotations": { "readOnlyHint": false, "destructiveHint": true }
        }),
        json!({
            "name": "glint_review_toggle_rule",
            "description": "Enable or disable a Code Review rule (including built-in or subscribed pack rules) for the current project via its zero-intrusion binding.toml.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "rule_id": {
                        "type": "string",
                        "description": "Exact ID of the rule to enable or disable."
                    },
                    "enabled": {
                        "type": "boolean",
                        "description": "True to enable, false to disable."
                    },
                    "repo_path": {
                        "type": "string",
                        "description": "Optional repository path. Defaults to the active project."
                    }
                },
                "required": ["rule_id", "enabled"]
            },
            "annotations": { "readOnlyHint": false }
        }),
        json!({
            "name": "glint_review_add_false_positive_guard",
            "description": "Append a false-positive exclusion guard to an existing Code Review rule so future reviews skip that benign pattern.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "rule_id": {
                        "type": "string",
                        "description": "Exact ID of the rule to refine."
                    },
                    "reason": {
                        "type": "string",
                        "description": "Clear description of the benign case that should NOT trigger this rule."
                    },
                    "repo_path": {
                        "type": "string",
                        "description": "Optional repository path. Defaults to the active project."
                    }
                },
                "required": ["rule_id", "reason"]
            },
            "annotations": { "readOnlyHint": false }
        }),
        json!({
            "name": "glint_review_subscribe_pack",
            "description": "Clone or sync a team Git rule pack into ~/.glint/review/subscribed/ and bind it to the current project's zero-intrusion binding.toml.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "git_url": {
                        "type": "string",
                        "description": "Git repository URL or local Git path containing rules/ or profiles/."
                    },
                    "pack_name": {
                        "type": "string",
                        "description": "Optional local pack slug override."
                    },
                    "repo_path": {
                        "type": "string",
                        "description": "Optional repository path to bind the pack to. Defaults to the active project."
                    }
                },
                "required": ["git_url"]
            },
            "annotations": { "readOnlyHint": false }
        }),
        json!({
            "name": "glint_review_run",
            "description": "Run deterministic Code Review (Pattern + ast-grep rules) against a repository's Git diff and return structured findings filtered to changed lines.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "repo_path": {
                        "type": "string",
                        "description": "Optional repository path. Defaults to the active project."
                    },
                    "target": {
                        "type": "string",
                        "description": "Diff target: 'working_tree' (default), 'staged', or 'branch:<base>' (e.g. 'branch:main')."
                    },
                    "max_findings": {
                        "type": "integer",
                        "description": "Maximum number of findings returned (defaults to 50)."
                    }
                }
            },
            "annotations": { "readOnlyHint": true }
        }),
    ]
}

/// Returns true when the tool mutates rules or project bindings and should trigger a live UI reload.
pub fn is_mutating_tool(name: &str) -> bool {
    matches!(
        name,
        "glint_review_add_rule"
            | "glint_review_delete_rule"
            | "glint_review_toggle_rule"
            | "glint_review_add_false_positive_guard"
            | "glint_review_subscribe_pack"
    )
}

/// Executes a `glint_review_*` tool against the default `~/.glint/review/` store.
pub fn execute_tool(
    name: &str,
    arguments: Value,
    default_repo_root: Option<&Path>,
) -> Result<Value, String> {
    let store = RuleStore::default();
    execute_tool_with_store(&store, name, arguments, default_repo_root)
}

/// Executes a `glint_review_*` tool against a custom [`RuleStore`] (used by tests and callers).
pub fn execute_tool_with_store(
    store: &RuleStore,
    name: &str,
    arguments: Value,
    default_repo_root: Option<&Path>,
) -> Result<Value, String> {
    if !arguments.is_object() && !arguments.is_null() {
        return Err("工具参数必须是 JSON 对象".to_owned());
    }
    match name {
        "glint_review_list_rules" => handle_list_rules(store, &arguments, default_repo_root),
        "glint_review_add_rule" => handle_add_rule(store, &arguments, default_repo_root),
        "glint_review_delete_rule" => handle_delete_rule(store, &arguments, default_repo_root),
        "glint_review_toggle_rule" => handle_toggle_rule(store, &arguments, default_repo_root),
        "glint_review_add_false_positive_guard" => {
            handle_add_false_positive_guard(store, &arguments, default_repo_root)
        }
        "glint_review_subscribe_pack" => {
            handle_subscribe_pack(store, &arguments, default_repo_root)
        }
        "glint_review_run" => handle_run_review(store, &arguments, default_repo_root),
        _ => Err(format!("未知的 Code Review 工具: {name}")),
    }
}

fn resolve_repo_path(args: &Value, default_repo_root: Option<&Path>) -> Result<PathBuf, String> {
    if let Some(raw) = args["repo_path"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        return Ok(PathBuf::from(raw));
    }
    default_repo_root
        .map(Path::to_path_buf)
        .ok_or_else(|| "未提供 repo_path 且当前未打开项目，请传入目标仓库路径".to_owned())
}

fn string_vec(args: &Value, key: &str) -> Vec<String> {
    args[key]
        .as_array()
        .map(|arr| {
            arr.iter()
                .filter_map(|v| v.as_str().map(str::trim))
                .filter(|s| !s.is_empty())
                .map(ToOwned::to_owned)
                .collect()
        })
        .unwrap_or_default()
}

fn slugify_rule_id(raw: &str) -> String {
    let mut out = String::new();
    let mut prev_dash = false;
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            prev_dash = false;
        } else if (ch == '-' || ch == '_' || ch == ' ' || ch == '/') && !prev_dash && !out.is_empty()
        {
            out.push('-');
            prev_dash = true;
        }
    }
    let cleaned = out.trim_matches('-').to_owned();
    if cleaned.is_empty() {
        format!("rule-{}", &uuid::Uuid::new_v4().simple().to_string()[..8])
    } else {
        cleaned
    }
}

fn handle_list_rules(
    store: &RuleStore,
    args: &Value,
    default_repo_root: Option<&Path>,
) -> Result<Value, String> {
    let repo_path = resolve_repo_path(args, default_repo_root)?;
    let fp = resolve_repo_fingerprint(&repo_path);
    let binding = store.load_binding(&fp)?;
    let rules = store.resolve_rules(&fp, &binding, &[]);
    let metrics = ReviewStorage::open(&store.db_path())
        .ok()
        .map(|s| s.all_metrics())
        .unwrap_or_default();

    let engine_filter = args["engine"].as_str().map(str::trim).filter(|s| !s.is_empty());
    let include_disabled = args["include_disabled"].as_bool().unwrap_or(true);

    let items: Vec<Value> = rules
        .into_iter()
        .filter(|rule| include_disabled || rule.enabled)
        .filter(|rule| match engine_filter {
            Some("pattern") => rule.engine == RuleEngine::Pattern,
            Some("ast") => rule.engine == RuleEngine::Ast,
            Some("ai") => rule.engine == RuleEngine::Ai,
            _ => true,
        })
        .map(|rule| {
            let m = metrics.get(&rule.id).cloned().unwrap_or_default();
            json!({
                "id": rule.id,
                "title": rule.title,
                "engine": rule.engine,
                "severity": rule.severity,
                "scope": rule.scope.label(),
                "enabled": rule.enabled,
                "category": rule.category,
                "languages": rule.languages,
                "paths": rule.paths,
                "exclude_paths": rule.exclude_paths,
                "message": rule.message,
                "note": rule.note,
                "pattern": rule.pattern,
                "source_path": rule.source_path.as_ref().map(|p| gpui_glint::paths::display_path(p)),
                "metrics": {
                    "hits": m.hits,
                    "accepted": m.accepted,
                    "dismissed": m.dismissed,
                }
            })
        })
        .collect();

    let mut repo_rule_dirs = Vec::new();
    let mut repo_rule_dir_warnings = Vec::new();
    for dir in RuleStore::repo_rule_dirs(&repo_path) {
        let rel = gpui_glint::paths::display_relative_path(&dir, Some(&repo_path));
        match std::fs::metadata(&dir) {
            Ok(meta) if meta.is_dir() => repo_rule_dirs.push(rel),
            Ok(_) => {}
            Err(err)
                if matches!(
                    err.kind(),
                    std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory
                ) => {}
            Err(err) => repo_rule_dir_warnings.push(format!("{rel}: {err}")),
        }
    }

    Ok(json!({
        "repo_key": fp.key,
        "repo_root": fp.normalized_path,
        "review_home": gpui_glint::paths::display_path(store.root()),
        "repo_rule_dirs": repo_rule_dirs,
        "repo_rule_dir_warnings": repo_rule_dir_warnings,
        "subscribed_packs": binding.rules.subscribed_packs,
        "total": items.len(),
        "rules": items,
    }))
}

fn handle_add_rule(
    store: &RuleStore,
    args: &Value,
    default_repo_root: Option<&Path>,
) -> Result<Value, String> {
    let title = args["title"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "缺少必填参数 title".to_owned())?
        .to_owned();

    let engine_str = args["engine"]
        .as_str()
        .map(str::trim)
        .ok_or_else(|| "缺少必填参数 engine（可选: pattern / ast / ai）".to_owned())?;
    let engine = match engine_str.to_ascii_lowercase().as_str() {
        "pattern" | "regex" => RuleEngine::Pattern,
        "ast" | "ast-grep" => RuleEngine::Ast,
        "ai" | "llm" => RuleEngine::Ai,
        other => {
            return Err(format!(
                "不支持的 engine: `{other}`，仅支持 pattern / ast / ai"
            ));
        }
    };

    let scope_str = args["scope"].as_str().unwrap_or("project").trim();
    let (scope, repo_key) = match scope_str.to_ascii_lowercase().as_str() {
        "global" => (RuleScope::Global, None),
        "project" => {
            let repo_path = resolve_repo_path(args, default_repo_root)?;
            let fp = resolve_repo_fingerprint(&repo_path);
            let _ = store.load_binding(&fp)?;
            (RuleScope::Project, Some(fp.key))
        }
        other => {
            return Err(format!(
                "不支持的 scope: `{other}`，仅支持 project 或 global"
            ));
        }
    };

    let id = args["id"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(slugify_rule_id)
        .unwrap_or_else(|| slugify_rule_id(&title));

    let severity = args["severity"]
        .as_str()
        .map(Severity::from_str_loose)
        .unwrap_or(Severity::Warning);

    let category = args["category"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("general")
        .to_owned();

    let mut paths = string_vec(args, "paths");
    if paths.is_empty() {
        paths.push("**/*".to_owned());
    }
    let exclude_paths = string_vec(args, "exclude_paths");
    let mut languages = string_vec(args, "languages");
    let diff_triggers = string_vec(args, "diff_triggers");
    let tags = string_vec(args, "tags");

    let message = args["message"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(&title)
        .to_owned();
    let note = args["note"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned);

    let pattern = args["pattern"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned);
    let exclude_pattern = args["exclude_pattern"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned);

    if engine == RuleEngine::Pattern {
        let Some(ref pat) = pattern else {
            return Err("engine='pattern' 时必须提供有效的正则表达式参数 pattern".to_owned());
        };
        Regex::new(pat).map_err(|e| format!("pattern 正则表达式语法无效: {e}"))?;
        if let Some(ref ex) = exclude_pattern {
            Regex::new(ex).map_err(|e| format!("exclude_pattern 正则表达式语法无效: {e}"))?;
        }
    }

    let ast_yaml = if engine == RuleEngine::Ast {
        if let Some(raw_yaml) = args["ast_yaml"]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            Some(raw_yaml.to_owned())
        } else {
            let ast_pattern = args["ast_pattern"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| {
                    "engine='ast' 时必须提供 ast_yaml 或 ast_pattern + language".to_owned()
                })?;
            let language = args["language"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(ToOwned::to_owned)
                .or_else(|| languages.first().cloned())
                .ok_or_else(|| "使用 ast_pattern 时必须提供 language（如 rust / go / typescript）".to_owned())?;
            if languages.is_empty() {
                languages.push(language.clone());
            }
            let sev_str = match severity {
                Severity::Error => "error",
                Severity::Warning => "warning",
                Severity::Info => "info",
            };
            let mut yaml = format!(
                "id: {id}\nlanguage: {language}\nseverity: {sev_str}\nmessage: {:?}\n",
                message
            );
            if let Some(ref n) = note {
                yaml.push_str(&format!("note: {:?}\n", n));
            }
            yaml.push_str(&format!("rule:\n  pattern: {:?}\n", ast_pattern));
            Some(yaml)
        }
    } else {
        None
    };

    let body = args["body"]
        .as_str()
        .map(str::trim)
        .unwrap_or("")
        .to_owned();

    let rule = ReviewRule {
        id: id.clone(),
        title: title.clone(),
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
        fix_replace: None,
        max_lines: args.get("max_lines").and_then(|v| v.as_u64()).map(|n| n as usize),
        ast_yaml,
        body,
        enabled: true,
        scope: scope.clone(),
        source_path: None,
    };

    let saved_path = store.save_rule(repo_key.as_deref(), &rule)?;

    Ok(json!({
        "saved": true,
        "rule_id": rule.id,
        "title": rule.title,
        "engine": rule.engine,
        "severity": rule.severity,
        "scope": scope.label(),
        "repo_key": repo_key,
        "file_path": gpui_glint::paths::display_path(&saved_path),
    }))
}

fn handle_delete_rule(
    store: &RuleStore,
    args: &Value,
    default_repo_root: Option<&Path>,
) -> Result<Value, String> {
    let rule_id = args["rule_id"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "缺少必填参数 rule_id".to_owned())?;
    let repo_path = resolve_repo_path(args, default_repo_root)?;
    let fp = resolve_repo_fingerprint(&repo_path);
    let binding = store.load_binding(&fp)?;
    let rules = store.resolve_rules(&fp, &binding, &[]);
    let Some(rule) = rules.into_iter().find(|r| r.id == rule_id) else {
        return Err(format!("未找到规则 `{rule_id}`"));
    };
    let deleted_path = rule
        .source_path
        .as_ref()
        .map(|p| gpui_glint::paths::display_path(p));
    store.delete_rule(&rule)?;
    Ok(json!({
        "deleted": true,
        "rule_id": rule_id,
        "file_path": deleted_path,
    }))
}

fn handle_toggle_rule(
    store: &RuleStore,
    args: &Value,
    default_repo_root: Option<&Path>,
) -> Result<Value, String> {
    let rule_id = args["rule_id"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "缺少必填参数 rule_id".to_owned())?;
    let enabled = args["enabled"]
        .as_bool()
        .ok_or_else(|| "缺少布尔参数 enabled".to_owned())?;
    let repo_path = resolve_repo_path(args, default_repo_root)?;
    let fp = resolve_repo_fingerprint(&repo_path);
    let mut binding = store.load_binding(&fp)?;
    binding.set_rule_enabled(rule_id, enabled);
    store.save_binding(&fp.key, &binding)?;
    Ok(json!({
        "updated": true,
        "rule_id": rule_id,
        "enabled": enabled,
        "repo_key": fp.key,
    }))
}

fn handle_add_false_positive_guard(
    store: &RuleStore,
    args: &Value,
    default_repo_root: Option<&Path>,
) -> Result<Value, String> {
    let rule_id = args["rule_id"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "缺少必填参数 rule_id".to_owned())?;
    let reason = args["reason"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "缺少必填参数 reason".to_owned())?;
    let repo_path = resolve_repo_path(args, default_repo_root)?;
    let fp = resolve_repo_fingerprint(&repo_path);
    let binding = store.load_binding(&fp)?;
    let rules = store.resolve_rules(&fp, &binding, &[]);
    let Some(rule) = rules.into_iter().find(|r| r.id == rule_id) else {
        return Err(format!("未找到规则 `{rule_id}`"));
    };
    let saved_path = store.append_false_positive_guard(&fp.key, &rule, reason)?;
    Ok(json!({
        "updated": true,
        "rule_id": rule_id,
        "reason": reason,
        "file_path": gpui_glint::paths::display_path(&saved_path),
    }))
}

fn handle_subscribe_pack(
    store: &RuleStore,
    args: &Value,
    default_repo_root: Option<&Path>,
) -> Result<Value, String> {
    let git_url = args["git_url"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "缺少必填参数 git_url".to_owned())?;
    let pack_name = args["pack_name"].as_str();
    let repo_path = resolve_repo_path(args, default_repo_root)?;
    let fp = resolve_repo_fingerprint(&repo_path);
    let mut binding = store.load_binding(&fp)?;
    let result = subscribe_pack(store, git_url, pack_name)?;
    bind_pack_to_project(store, &fp, &mut binding, &result.pack_name)?;
    Ok(json!({
        "subscribed": true,
        "pack_name": result.pack_name,
        "pack_dir": gpui_glint::paths::display_path(&result.pack_dir),
        "rule_count": result.rule_count,
        "updated": result.updated,
        "repo_key": fp.key,
    }))
}

fn handle_run_review(
    store: &RuleStore,
    args: &Value,
    default_repo_root: Option<&Path>,
) -> Result<Value, String> {
    let repo_path = resolve_repo_path(args, default_repo_root)?;
    let fp = resolve_repo_fingerprint(&repo_path);
    let binding = store.load_binding(&fp)?;
    let rules = store.resolve_rules(&fp, &binding, &[]);

    let target_raw = args["target"].as_str().unwrap_or("working_tree").trim();
    let target = if target_raw.eq_ignore_ascii_case("staged") {
        ReviewTarget::Staged
    } else if let Some(base) = target_raw.strip_prefix("branch:") {
        let base = base.trim();
        ReviewTarget::BranchDiff {
            base: if base.is_empty() {
                "main".to_owned()
            } else {
                base.to_owned()
            },
        }
    } else {
        ReviewTarget::WorkingTree
    };

    let max_findings = args["max_findings"]
        .as_u64()
        .map(|n| n.clamp(1, 200) as usize)
        .unwrap_or(50);

    let files = collect_diffs(&repo_path, &target, &binding.ignore.paths)?;
    let mut findings = Vec::new();
    let mut pattern_rule_ids = std::collections::HashSet::new();
    let mut ast_rule_ids = std::collections::HashSet::new();
    let mut active_ast_rules: Vec<&ReviewRule> = Vec::new();

    let compiled_rules = CompiledRuleSet::new(&rules);
    for file in &files {
        let dispatched = compiled_rules.dispatch_for_file(file);
        for r in &dispatched.pattern_rules {
            pattern_rule_ids.insert(r.rule().id.clone());
        }
        findings.extend(compiled_rules.run_pattern_rules(
            file,
            &dispatched.pattern_rules,
            DiffFilterMode::Added,
        ));

        for r in dispatched.ast_rules {
            if ast_rule_ids.insert(r.id.clone()) {
                active_ast_rules.push(r);
            }
        }
    }

    let (ast_findings, ast_notice) =
        run_ast_grep_rules(&repo_path, &files, &active_ast_rules, DiffFilterMode::Added);
    findings.extend(ast_findings);

    findings.sort_by(|a, b| {
        a.severity
            .cmp(&b.severity)
            .then_with(|| a.file_path.cmp(&b.file_path))
            .then_with(|| a.line.cmp(&b.line))
    });

    let total_findings = findings.len();
    let truncated = total_findings > max_findings;
    findings.truncate(max_findings);

    let errors = findings
        .iter()
        .filter(|f| f.severity == Severity::Error)
        .count();
    let warnings = findings
        .iter()
        .filter(|f| f.severity == Severity::Warning)
        .count();
    let infos = findings
        .iter()
        .filter(|f| f.severity == Severity::Info)
        .count();

    Ok(json!({
        "repo_key": fp.key,
        "target": target.label(),
        "scanned_files": files.len(),
        "applied_pattern_rules": pattern_rule_ids.len(),
        "applied_ast_rules": ast_rule_ids.len(),
        "ast_notice": ast_notice,
        "summary": {
            "total": total_findings,
            "returned": findings.len(),
            "truncated": truncated,
            "errors": errors,
            "warnings": warnings,
            "infos": infos,
        },
        "findings": findings,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_exposes_all_seven_review_tools() {
        let catalog = tool_catalog();
        let names: Vec<&str> = catalog
            .iter()
            .filter_map(|v| v["name"].as_str())
            .collect();
        assert_eq!(
            names,
            vec![
                "glint_review_list_rules",
                "glint_review_add_rule",
                "glint_review_delete_rule",
                "glint_review_toggle_rule",
                "glint_review_add_false_positive_guard",
                "glint_review_subscribe_pack",
                "glint_review_run",
            ]
        );
    }

    #[test]
    fn agent_can_add_list_toggle_guard_and_delete_rule_without_touching_repo() {
        let review_dir = tempfile::tempdir().unwrap();
        let repo_dir = tempfile::tempdir().unwrap();
        let store = RuleStore::new(review_dir.path().to_path_buf());

        // 1. Add a project-scoped pattern rule
        let added = execute_tool_with_store(
            &store,
            "glint_review_add_rule",
            json!({
                "title": "禁止直接拼接 SQL",
                "id": "no-raw-sql-concat",
                "engine": "pattern",
                "severity": "error",
                "scope": "project",
                "paths": ["**/*.rs", "**/*.go"],
                "pattern": "SELECT .*\\+",
                "message": "请使用参数化查询，禁止直接字符串拼接 SQL"
            }),
            Some(repo_dir.path()),
        )
        .unwrap();
        assert_eq!(added["saved"], true);
        assert_eq!(added["rule_id"], "no-raw-sql-concat");

        // Verify zero-intrusion: target repo directory remains completely empty
        assert_eq!(std::fs::read_dir(repo_dir.path()).unwrap().count(), 0);

        // 2. List rules and confirm it appears
        let listed = execute_tool_with_store(
            &store,
            "glint_review_list_rules",
            json!({ "engine": "pattern" }),
            Some(repo_dir.path()),
        )
        .unwrap();
        let rules = listed["rules"].as_array().unwrap();
        assert!(rules.iter().any(|r| r["id"] == "no-raw-sql-concat" && r["enabled"] == true));

        // 3. Toggle disabled
        let toggled = execute_tool_with_store(
            &store,
            "glint_review_toggle_rule",
            json!({ "rule_id": "no-raw-sql-concat", "enabled": false }),
            Some(repo_dir.path()),
        )
        .unwrap();
        assert_eq!(toggled["enabled"], false);
        let listed_after = execute_tool_with_store(
            &store,
            "glint_review_list_rules",
            json!({ "include_disabled": false }),
            Some(repo_dir.path()),
        )
        .unwrap();
        assert!(!listed_after["rules"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["id"] == "no-raw-sql-concat"));

        // 4. Add an AI rule and append a false-positive guard
        execute_tool_with_store(
            &store,
            "glint_review_add_rule",
            json!({
                "title": "禁止在循环内发起 RPC",
                "id": "no-rpc-in-loop",
                "engine": "ai",
                "severity": "warning",
                "body": "检查 for/while 循环内是否存在同步网络请求"
            }),
            Some(repo_dir.path()),
        )
        .unwrap();
        let guarded = execute_tool_with_store(
            &store,
            "glint_review_add_false_positive_guard",
            json!({
                "rule_id": "no-rpc-in-loop",
                "reason": "分页游标拉取循环（带最大页数限制）属于合理用法"
            }),
            Some(repo_dir.path()),
        )
        .unwrap();
        assert_eq!(guarded["updated"], true);

        // 5. Delete the pattern rule
        let deleted = execute_tool_with_store(
            &store,
            "glint_review_delete_rule",
            json!({ "rule_id": "no-raw-sql-concat" }),
            Some(repo_dir.path()),
        )
        .unwrap();
        assert_eq!(deleted["deleted"], true);
    }

    #[test]
    fn invalid_regex_pattern_is_rejected() {
        let review_dir = tempfile::tempdir().unwrap();
        let repo_dir = tempfile::tempdir().unwrap();
        let store = RuleStore::new(review_dir.path().to_path_buf());
        let err = execute_tool_with_store(
            &store,
            "glint_review_add_rule",
            json!({
                "title": "坏正则",
                "engine": "pattern",
                "pattern": "[unclosed"
            }),
            Some(repo_dir.path()),
        )
        .unwrap_err();
        assert!(err.contains("正则"));
    }

    #[test]
    fn agent_recognizes_external_repo_rules_read_only() {
        let review_dir = tempfile::tempdir().unwrap();
        let repo_dir = tempfile::tempdir().unwrap();
        let repo = repo_dir.path();

        // Initialize a minimal git repo with one tracked-ish uncommitted change.
        let run_git = |args: &[&str]| {
            let status = std::process::Command::new("git")
                .env_remove("GIT_DIR")
                .env_remove("GIT_WORK_TREE")
                .env_remove("GIT_INDEX_FILE")
                .env_remove("GIT_COMMON_DIR")
                .env_remove("GIT_OBJECT_DIRECTORY")
                .env_remove("GIT_ALTERNATE_OBJECT_DIRECTORIES")
                .args(args)
                .current_dir(repo)
                .status()
                .unwrap();
            assert!(status.success(), "git {args:?} failed");
        };
        run_git(&["init"]);
        run_git(&["config", "user.email", "test@example.com"]);
        run_git(&["config", "user.name", "Test"]);
        std::fs::write(repo.join("lib.rs"), "pub fn ok() {}\n").unwrap();
        run_git(&["add", "."]);
        run_git(&["commit", "-m", "init"]);

        // Place an external repo rule under `.glint/review/rules/`.
        let rules_dir = repo.join(".glint/review/rules");
        std::fs::create_dir_all(&rules_dir).unwrap();
        let external_rule_path = rules_dir.join("no-magic-token.toml");
        let external_rule_raw = r#"
id = "repo/no-magic-token"
title = "禁止魔术令牌"
engine = "pattern"
severity = "error"
paths = ["**/*.rs"]
pattern = "MAGIC_TOKEN"
message = "不要硬编码 MAGIC_TOKEN"
"#;
        std::fs::write(&external_rule_path, external_rule_raw).unwrap();
        std::fs::write(
            repo.join("lib.rs"),
            "pub fn ok() {}\npub const T: &str = \"MAGIC_TOKEN\";\n",
        )
        .unwrap();

        let store = RuleStore::new(review_dir.path().to_path_buf());

        // 1. list_rules sees the external rule and reports repo_rule_dirs.
        let listed = execute_tool_with_store(
            &store,
            "glint_review_list_rules",
            json!({}),
            Some(repo),
        )
        .unwrap();
        assert!(
            listed["repo_rule_dirs"]
                .as_array()
                .unwrap()
                .iter()
                .any(|v| v.as_str() == Some(".glint/review/rules"))
        );
        assert!(
            listed["repo_rule_dir_warnings"]
                .as_array()
                .unwrap()
                .is_empty()
        );
        let found = listed["rules"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["id"] == "repo/no-magic-token")
            .unwrap();
        assert_eq!(found["scope"], "仓库");

        // 2. glint_review_run executes the external rule on working-tree diff.
        let run = execute_tool_with_store(
            &store,
            "glint_review_run",
            json!({ "target": "working_tree" }),
            Some(repo),
        )
        .unwrap();
        assert!(
            run["findings"]
                .as_array()
                .unwrap()
                .iter()
                .any(|f| f["rule_id"] == "repo/no-magic-token")
        );

        // 3. delete_rule refuses to delete the read-only repo rule.
        assert!(
            execute_tool_with_store(
                &store,
                "glint_review_delete_rule",
                json!({ "rule_id": "repo/no-magic-token" }),
                Some(repo),
            )
            .is_err()
        );
        assert_eq!(
            std::fs::read_to_string(&external_rule_path).unwrap(),
            external_rule_raw
        );

        // 4. add_rule writes only into review_dir (never inside repo/.glint/review/rules).
        let added = execute_tool_with_store(
            &store,
            "glint_review_add_rule",
            json!({
                "id": "local/extra-rule",
                "title": "本地新增规则",
                "engine": "pattern",
                "pattern": "FIXME"
            }),
            Some(repo),
        )
        .unwrap();
        let saved_path = PathBuf::from(added["file_path"].as_str().unwrap());
        assert!(saved_path.starts_with(review_dir.path()));
        assert_eq!(std::fs::read_dir(&rules_dir).unwrap().count(), 1);

        // 5. toggle_rule disables the external rule locally via binding.toml.
        execute_tool_with_store(
            &store,
            "glint_review_toggle_rule",
            json!({ "rule_id": "repo/no-magic-token", "enabled": false }),
            Some(repo),
        )
        .unwrap();
        let run_after_disable = execute_tool_with_store(
            &store,
            "glint_review_run",
            json!({ "target": "working_tree" }),
            Some(repo),
        )
        .unwrap();
        assert!(
            !run_after_disable["findings"]
                .as_array()
                .unwrap()
                .iter()
                .any(|f| f["rule_id"] == "repo/no-magic-token")
        );
        assert_eq!(
            std::fs::read_to_string(&external_rule_path).unwrap(),
            external_rule_raw
        );
    }
}
