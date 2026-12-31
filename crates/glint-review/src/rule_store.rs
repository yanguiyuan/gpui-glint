//! Zero-intrusion four-tier rule store rooted at `~/.glint/review/`.

use crate::binding::ProjectBinding;
use crate::fingerprint::RepoFingerprint;
use crate::model::{ReviewRule, RuleScope};
use crate::rule_parser::{builtin_rules, parse_rule_file, serialize_rule};
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

const MAX_REPO_RULE_DEPTH: usize = 3;
const MAX_REPO_RULE_FILES: usize = 256;

/// Global AI model & thinking preferences for Code Review (`~/.glint/review/config.toml`).
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct ReviewAiConfig {
    /// `None` or empty means follow the Agent workspace's active model;
    /// otherwise `"<provider_uuid>::<model>"`.
    pub model: Option<String>,
    /// `"off"` | `"low"` | `"medium"` | `"high"` | `"default"`
    pub thinking: String,
}

impl Default for ReviewAiConfig {
    fn default() -> Self {
        Self {
            model: None,
            thinking: "low".to_owned(),
        }
    }
}

impl ReviewAiConfig {
    pub fn thinking_label(&self) -> &'static str {
        match self.thinking.as_str() {
            "off" => "关",
            "low" => "低",
            "medium" => "中",
            "high" => "高",
            _ => "默认",
        }
    }

    pub fn next_thinking(&self) -> &'static str {
        match self.thinking.as_str() {
            "off" => "low",
            "low" => "medium",
            "medium" => "default",
            _ => "off",
        }
    }
}

/// Manages `~/.glint/review/` without touching target repositories.
#[derive(Clone, Debug)]
pub struct RuleStore {
    root: PathBuf,
}

impl Default for RuleStore {
    fn default() -> Self {
        Self::new(default_review_root())
    }
}

pub fn default_review_root() -> PathBuf {
    if let Some(home) = gpui_glint::paths::home_dir() {
        return home.join(".glint").join("review");
    }
    PathBuf::from(".glint").join("review")
}

impl RuleStore {
    pub fn new(root: PathBuf) -> Self {
        Self { root }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn db_path(&self) -> PathBuf {
        self.root.join("review.sqlite3")
    }

    pub fn ai_config_path(&self) -> PathBuf {
        self.root.join("config.toml")
    }

    pub fn load_ai_config(&self) -> ReviewAiConfig {
        let path = self.ai_config_path();
        std::fs::read_to_string(&path)
            .ok()
            .and_then(|raw| toml::from_str::<ReviewAiConfig>(&raw).ok())
            .unwrap_or_default()
    }

    pub fn save_ai_config(&self, cfg: &ReviewAiConfig) -> Result<(), String> {
        let path = self.ai_config_path();
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("创建审查配置目录失败: {e}"))?;
        }
        let body = toml::to_string_pretty(cfg)
            .map_err(|e| format!("序列化审查 AI 配置失败: {e}"))?;
        std::fs::write(&path, body).map_err(|e| format!("写入审查 AI 配置失败: {e}"))
    }

    pub fn global_rules_dir(&self) -> PathBuf {
        self.root.join("global").join("rules")
    }

    pub fn profile_rules_dir(&self, profile: &str) -> PathBuf {
        self.root.join("profiles").join(profile).join("rules")
    }

    pub fn subscribed_pack_dir(&self, pack: &str) -> PathBuf {
        self.root.join("subscribed").join(pack)
    }

    pub fn project_dir(&self, repo_key: &str) -> PathBuf {
        self.root.join("projects").join(repo_key)
    }

    pub fn project_binding_path(&self, repo_key: &str) -> PathBuf {
        self.project_dir(repo_key).join("binding.toml")
    }

    pub fn project_rules_dir(&self, repo_key: &str) -> PathBuf {
        self.project_dir(repo_key).join("rules")
    }

    /// Supported read-only repository rule directories in precedence order (lowest to highest).
    /// Glint never writes to these directories, but automatically recognizes rules placed there.
    pub fn repo_rule_dirs(repo_root: &Path) -> Vec<PathBuf> {
        vec![
            repo_root.join(".agents").join("review"),
            repo_root.join(".agents").join("review").join("rules"),
            repo_root.join(".glint").join("review"),
            repo_root.join(".glint").join("review").join("rules"),
        ]
    }

    /// Loads read-only external review rules from `.agents/review/` and `.glint/review/`
    /// inside `repo_root`, allocating scan quota from highest to lowest precedence
    /// (`.glint/review/rules/` first) and returning rules from lowest to highest precedence.
    pub fn load_repo_rules(repo_root: &Path) -> Vec<ReviewRule> {
        let Ok(canonical_repo_root) = repo_root.canonicalize() else {
            return Vec::new();
        };
        if !canonical_repo_root.is_dir() {
            return Vec::new();
        }
        let mut visited_dirs = HashSet::new();
        let mut remaining = MAX_REPO_RULE_FILES;
        let scan_specs = [
            (
                repo_root.join(".glint").join("review").join("rules"),
                MAX_REPO_RULE_DEPTH,
            ),
            (repo_root.join(".glint").join("review"), 0usize),
            (
                repo_root.join(".agents").join("review").join("rules"),
                MAX_REPO_RULE_DEPTH,
            ),
            (repo_root.join(".agents").join("review"), 0usize),
        ];
        let mut tier_batches = Vec::with_capacity(scan_specs.len());
        for (dir, max_depth) in scan_specs {
            if remaining == 0 {
                break;
            }
            let mut batch = Vec::new();
            load_rules_in_dir_bounded(
                &dir,
                RuleScope::Repository,
                max_depth,
                Some(canonical_repo_root.as_path()),
                &mut visited_dirs,
                &mut remaining,
                &mut batch,
            );
            tier_batches.push(batch);
        }
        tier_batches.into_iter().rev().flatten().collect()
    }

    /// Loads or initializes `binding.toml` for `fp` under `~/.glint/review/projects/<key>/`.
    pub fn load_binding(&self, fp: &RepoFingerprint) -> Result<ProjectBinding, String> {
        let path = self.project_binding_path(&fp.key);
        ProjectBinding::load_or_create(&path, fp)
    }

    pub fn save_binding(&self, repo_key: &str, binding: &ProjectBinding) -> Result<(), String> {
        binding.save(&self.project_binding_path(repo_key))
    }

    /// Resolves the merged rule set in priority order:
    /// Builtin < Global < Profile/Subscribed < Repository (read-only) < Project < Adhoc.
    pub fn resolve_rules(
        &self,
        fp: &RepoFingerprint,
        binding: &ProjectBinding,
        adhoc_rules: &[ReviewRule],
    ) -> Vec<ReviewRule> {
        let mut by_id: BTreeMap<String, ReviewRule> = BTreeMap::new();

        // Tier 4: Builtin defaults
        for rule in builtin_rules() {
            by_id.insert(rule.id.clone(), rule);
        }

        // Tier 4b: User global rules
        for rule in load_rules_in_dir(&self.global_rules_dir(), RuleScope::Global) {
            by_id.insert(rule.id.clone(), rule);
        }

        // Tier 3: Bound profiles & subscribed packs
        for profile in &binding.rules.profiles {
            for rule in load_rules_in_dir(
                &self.profile_rules_dir(profile),
                RuleScope::Profile(profile.clone()),
            ) {
                by_id.insert(rule.id.clone(), rule);
            }
        }
        for pack in &binding.rules.subscribed_packs {
            let pack_dir = self.subscribed_pack_dir(pack);
            for rule in load_rules_in_dir(&pack_dir.join("rules"), RuleScope::Profile(pack.clone()))
            {
                by_id.insert(rule.id.clone(), rule);
            }
            for profile in &binding.rules.profiles {
                for rule in load_rules_in_dir(
                    &pack_dir.join("profiles").join(profile).join("rules"),
                    RuleScope::Profile(format!("{pack}/{profile}")),
                ) {
                    by_id.insert(rule.id.clone(), rule);
                }
            }
        }

        // Tier 2b: Read-only repository rules placed externally in `.agents/review/` or `.glint/review/`
        let repo_root = Path::new(&fp.normalized_path);
        for rule in Self::load_repo_rules(repo_root) {
            by_id.insert(rule.id.clone(), rule);
        }

        // Tier 2a: Zero-intrusion project-specific rules (overrides repository rules locally)
        for rule in load_rules_in_dir(&self.project_rules_dir(&fp.key), RuleScope::Project) {
            by_id.insert(rule.id.clone(), rule);
        }

        // Tier 1: Ad-hoc rules
        for rule in adhoc_rules {
            by_id.insert(rule.id.clone(), rule.clone());
        }

        // Apply project binding overrides (disabled_rules & severity)
        let mut out: Vec<ReviewRule> = by_id
            .into_values()
            .map(|mut rule| {
                if binding.is_rule_disabled(&rule.id) {
                    rule.enabled = false;
                }
                if let Some(&sev) = binding.overrides.severity.get(&rule.id) {
                    rule.severity = sev;
                }
                rule
            })
            .collect();

        out.sort_by(|a, b| {
            b.scope
                .priority()
                .cmp(&a.scope.priority())
                .then_with(|| a.severity.cmp(&b.severity))
                .then_with(|| a.id.cmp(&b.id))
        });
        out
    }

    /// Returns true if `path` exists and resolves canonically inside this store's root directory.
    pub fn owns_rule_path(&self, path: &Path) -> bool {
        self.resolve_owned_existing_path(path).is_ok()
    }

    fn canonical_root(&self) -> Result<PathBuf, String> {
        self.root
            .canonicalize()
            .map_err(|e| format!("解析规则根目录失败: {e}"))
    }

    fn resolve_owned_existing_path(&self, path: &Path) -> Result<PathBuf, String> {
        let canonical_root = self.canonical_root()?;
        let canonical_path = path
            .canonicalize()
            .map_err(|e| format!("解析规则文件路径失败: {e}"))?;
        if !canonical_path.starts_with(&canonical_root) {
            return Err("拒绝操作规则目录之外的文件".to_owned());
        }
        Ok(canonical_path)
    }

    fn resolve_safe_write_path(
        &self,
        dir: &Path,
        filename: &str,
        source_path: Option<&Path>,
    ) -> Result<(PathBuf, PathBuf), String> {
        let canonical_root = self.canonical_root()?;
        let canonical_dir = dir
            .canonicalize()
            .map_err(|e| format!("解析规则目录失败: {e}"))?;
        if !canonical_dir.starts_with(&canonical_root) {
            return Err("拒绝写入规则目录之外的路径".to_owned());
        }

        let canonical_target = if let Some(src) = source_path
            && let Ok(canonical_src) = src.canonicalize()
            && canonical_src.starts_with(&canonical_root)
            && canonical_src.is_file()
        {
            canonical_src
        } else {
            let candidate = canonical_dir.join(filename);
            if std::fs::symlink_metadata(&candidate).is_ok() {
                let canonical_candidate = candidate
                    .canonicalize()
                    .map_err(|e| format!("解析目标规则文件失败: {e}"))?;
                if !canonical_candidate.starts_with(&canonical_root) {
                    return Err("拒绝写入规则目录之外的文件".to_owned());
                }
                canonical_candidate
            } else {
                candidate
            }
        };

        let rel = canonical_target
            .strip_prefix(&canonical_root)
            .map_err(|_| "拒绝写入规则目录之外的文件".to_owned())?;
        Ok((canonical_target.clone(), self.root.join(rel)))
    }

    /// Saves a new or updated rule file into Global, Profile, or Project scope.
    pub fn save_rule(
        &self,
        repo_key: Option<&str>,
        rule: &ReviewRule,
    ) -> Result<PathBuf, String> {
        let dir = match &rule.scope {
            RuleScope::Global => self.global_rules_dir(),
            RuleScope::Profile(name) => self.profile_rules_dir(name),
            RuleScope::Project => {
                let key = repo_key.ok_or_else(|| "缺少当前项目标识，无法保存项目级规则".to_owned())?;
                self.project_rules_dir(key)
            }
            RuleScope::Builtin | RuleScope::Repository | RuleScope::Adhoc => {
                return Err("内置、仓库只读或临时规则不支持直接写入，请另存为本地项目规则".to_owned());
            }
        };
        std::fs::create_dir_all(&dir).map_err(|e| format!("创建规则目录失败: {e}"))?;
        let (content, ext) = serialize_rule(rule)?;
        let filename = format!("{}.{}", sanitize_filename(&rule.id), ext);
        let (write_path, display_path) =
            self.resolve_safe_write_path(&dir, &filename, rule.source_path.as_deref())?;
        std::fs::write(&write_path, content).map_err(|e| format!("写入规则文件失败: {e}"))?;
        Ok(display_path)
    }

    /// Deletes a user-managed rule file under `~/.glint/review/`.
    pub fn delete_rule(&self, rule: &ReviewRule) -> Result<(), String> {
        if matches!(rule.scope, RuleScope::Repository) {
            return Err("仓库规则为只读来源，不支持删除，可通过勾选框在本地禁用".to_owned());
        }
        if matches!(rule.scope, RuleScope::Builtin | RuleScope::Adhoc) {
            return Err("内置规则不支持删除，可通过勾选框禁用".to_owned());
        }
        let Some(path) = rule.source_path.as_deref() else {
            return Err("未找到该规则对应的本地文件".to_owned());
        };
        let canonical_target = self
            .resolve_owned_existing_path(path)
            .map_err(|_| "拒绝删除规则目录之外的文件".to_owned())?;
        std::fs::remove_file(canonical_target).map_err(|e| format!("删除规则文件失败: {e}"))
    }

    /// Appends a false-positive guard line to an AI Markdown rule so it stops firing on similar cases.
    pub fn append_false_positive_guard(
        &self,
        repo_key: &str,
        rule: &ReviewRule,
        reason: &str,
    ) -> Result<PathBuf, String> {
        let mut updated = rule.clone();
        if matches!(
            updated.scope,
            RuleScope::Builtin | RuleScope::Repository | RuleScope::Adhoc
        ) || updated
            .source_path
            .as_deref()
            .is_some_and(|p| !self.owns_rule_path(p))
        {
            updated.scope = RuleScope::Project;
            updated.source_path = None;
        }
        let guard_header = "## 误报排除（False Positive Guards）";
        if !updated.body.contains(guard_header) {
            if !updated.body.is_empty() && !updated.body.ends_with('\n') {
                updated.body.push('\n');
            }
            updated.body.push_str("\n");
            updated.body.push_str(guard_header);
            updated.body.push('\n');
        }
        updated.body.push_str(&format!("- {}\n", reason.trim()));
        self.save_rule(Some(repo_key), &updated)
    }
}

fn is_ignored_rule_filename(file_name: &str) -> bool {
    let lower = file_name.to_ascii_lowercase();
    matches!(
        lower.as_str(),
        "readme.md" | "readme.markdown" | "changelog.md" | "changelog.markdown" | "binding.toml" | "config.toml"
    )
}

fn load_rules_in_dir(dir: &Path, scope: RuleScope) -> Vec<ReviewRule> {
    let mut visited_dirs = HashSet::new();
    let mut remaining = usize::MAX;
    let mut rules = Vec::new();
    load_rules_in_dir_bounded(
        dir,
        scope,
        0,
        None,
        &mut visited_dirs,
        &mut remaining,
        &mut rules,
    );
    rules
}

fn load_rules_in_dir_bounded(
    dir: &Path,
    scope: RuleScope,
    max_depth: usize,
    boundary_root: Option<&Path>,
    visited_dirs: &mut HashSet<PathBuf>,
    remaining: &mut usize,
    out: &mut Vec<ReviewRule>,
) {
    if *remaining == 0 {
        return;
    }
    let Ok(canonical_dir) = dir.canonicalize() else {
        return;
    };
    if !canonical_dir.is_dir() {
        return;
    }
    if let Some(boundary) = boundary_root
        && !canonical_dir.starts_with(boundary)
    {
        return;
    }
    if !visited_dirs.insert(canonical_dir.clone()) {
        return;
    }
    let Ok(entries) = std::fs::read_dir(&canonical_dir) else {
        return;
    };
    let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    paths.sort();
    let is_repo_scope = matches!(scope, RuleScope::Repository);
    for path in paths {
        if *remaining == 0 {
            break;
        }
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if name.starts_with('.') {
            continue;
        }
        if path.is_dir() {
            if max_depth > 0 {
                load_rules_in_dir_bounded(
                    &dir.join(name),
                    scope.clone(),
                    max_depth - 1,
                    boundary_root,
                    visited_dirs,
                    remaining,
                    out,
                );
            }
            continue;
        }
        if !path.is_file() || (is_repo_scope && is_ignored_rule_filename(name)) {
            continue;
        }
        if let Some(boundary) = boundary_root {
            let Ok(canonical_file) = path.canonicalize() else {
                continue;
            };
            if !canonical_file.starts_with(boundary) {
                continue;
            }
        }
        *remaining -= 1;
        if let Ok(mut rule) = parse_rule_file(&path, scope.clone()) {
            rule.source_path = Some(dir.join(name));
            out.push(rule);
        }
    }
}

fn sanitize_filename(id: &str) -> String {
    let mut out = String::new();
    for ch in id.chars() {
        if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' {
            out.push(ch.to_ascii_lowercase());
        } else {
            out.push('_');
        }
    }
    let trimmed = out.trim_matches('_');
    if trimmed.is_empty() {
        "custom_rule".to_owned()
    } else {
        trimmed.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{RuleEngine, Severity};

    #[test]
    fn project_rule_overrides_global_and_binding_disables_without_touching_repo() {
        let review_root = tempfile::tempdir().unwrap();
        let target_repo = tempfile::tempdir().unwrap();
        let store = RuleStore::new(review_root.path().to_path_buf());
        let fp = crate::fingerprint::resolve_repo_fingerprint(target_repo.path());
        let mut binding = store.load_binding(&fp).unwrap();

        // Target repo remains completely untouched (zero-intrusion).
        assert_eq!(std::fs::read_dir(target_repo.path()).unwrap().count(), 0);

        let global_rule = ReviewRule {
            id: "custom/no-println".into(),
            title: "Global rule".into(),
            engine: RuleEngine::Pattern,
            severity: Severity::Info,
            category: "style".into(),
            languages: vec!["rust".into()],
            paths: vec!["**/*.rs".into()],
            exclude_paths: vec![],
            diff_triggers: vec![],
            tags: vec![],
            message: "global".into(),
            note: None,
            pattern: Some("println!".into()),
            exclude_pattern: None,
            fix_replace: None,
            max_lines: None,
            ast_yaml: None,
            body: String::new(),
            enabled: true,
            scope: RuleScope::Global,
            source_path: None,
        };
        store.save_rule(None, &global_rule).unwrap();

        let mut project_rule = global_rule.clone();
        project_rule.title = "Project override".into();
        project_rule.severity = Severity::Error;
        project_rule.scope = RuleScope::Project;
        store.save_rule(Some(&fp.key), &project_rule).unwrap();

        binding.set_rule_enabled("builtin/no-debug-print", false);
        store.save_binding(&fp.key, &binding).unwrap();

        let resolved = store.resolve_rules(&fp, &binding, &[]);
        let custom = resolved.iter().find(|r| r.id == "custom/no-println").unwrap();
        assert_eq!(custom.scope, RuleScope::Project);
        assert_eq!(custom.severity, Severity::Error);
        assert_eq!(custom.title, "Project override");

        let disabled = resolved
            .iter()
            .find(|r| r.id == "builtin/no-debug-print")
            .unwrap();
        assert!(!disabled.enabled);

        // Still zero files created inside the target repo.
        assert_eq!(std::fs::read_dir(target_repo.path()).unwrap().count(), 0);
    }

    #[test]
    fn discovers_external_repo_rules_read_only_and_keeps_writes_outside_repo() {
        let review_root = tempfile::tempdir().unwrap();
        let target_repo = tempfile::tempdir().unwrap();
        let repo = target_repo.path();

        // Populate external rules across all supported repo directories.
        let glint_rules = repo.join(".glint/review/rules");
        let glint_nested = glint_rules.join("security");
        let glint_root = repo.join(".glint/review");
        let agents_rules = repo.join(".agents/review/rules");
        std::fs::create_dir_all(&glint_nested).unwrap();
        std::fs::create_dir_all(&agents_rules).unwrap();

        let no_todo_path = glint_rules.join("no-todo.toml");
        let no_todo_content = r#"
id = "repo/no-todo"
title = "禁止遗留 TODO"
engine = "pattern"
severity = "warning"
paths = ["**/*.rs"]
pattern = "TODO"
message = "请先处理 TODO"
"#;
        std::fs::write(&no_todo_path, no_todo_content).unwrap();

        let no_eval_path = glint_nested.join("no-eval.yaml");
        let no_eval_content = "\
id: repo/no-eval
language: javascript
severity: error
message: \"禁止使用 eval\"
rule:
  pattern: eval($X)
";
        std::fs::write(&no_eval_path, no_eval_content).unwrap();

        let arch_path = glint_root.join("arch.md");
        let arch_content = "\
---
id: repo/arch-guard
engine: ai
title: \"分层约束\"
severity: warning
paths: [\"**/*.rs\"]
---

检查 L3 层是否引入了 UI 依赖。
";
        std::fs::write(&arch_path, arch_content).unwrap();

        let agents_rule_path = agents_rules.join("agent-rule.md");
        let agents_rule_content = "\
---
id: repo/agent-only
engine: ai
title: \"Agent 补充规则\"
severity: info
---

来自 .agents/review/rules 的补充检查项。
";
        std::fs::write(&agents_rule_path, agents_rule_content).unwrap();

        // Duplicate ID in .agents/review/ must lose to .glint/review/.
        std::fs::write(
            agents_rules.join("dup-todo.toml"),
            r#"
id = "repo/no-todo"
title = "来自 .agents 的旧版"
engine = "pattern"
severity = "info"
pattern = "FIXME"
"#,
        )
        .unwrap();

        // Docs and config files must be ignored.
        std::fs::write(glint_root.join("README.md"), "# Not a rule\n").unwrap();
        std::fs::write(glint_root.join("binding.toml"), "schema_version = 1\n").unwrap();

        let store = RuleStore::new(review_root.path().to_path_buf());
        let fp = crate::fingerprint::resolve_repo_fingerprint(repo);
        let mut binding = store.load_binding(&fp).unwrap();
        let resolved = store.resolve_rules(&fp, &binding, &[]);

        let repo_rules: Vec<&ReviewRule> = resolved
            .iter()
            .filter(|r| r.scope == RuleScope::Repository)
            .collect();
        assert_eq!(repo_rules.len(), 4);

        let no_todo = resolved.iter().find(|r| r.id == "repo/no-todo").unwrap();
        assert_eq!(no_todo.scope, RuleScope::Repository);
        assert_eq!(no_todo.title, "禁止遗留 TODO");
        assert_eq!(no_todo.severity, Severity::Warning);
        assert!(resolved.iter().all(|r| r.id != "README" && r.id != "binding"));

        // Saving directly as RuleScope::Repository must fail.
        let err = store.save_rule(Some(&fp.key), no_todo).unwrap_err();
        assert!(err.contains("只读"));

        // Saving as RuleScope::Project with a spoofed source_path pointing into the repo
        // must still write under review_root and leave the repo file untouched.
        let mut local_override = no_todo.clone();
        local_override.scope = RuleScope::Project;
        local_override.title = "本地覆写版".into();
        local_override.severity = Severity::Error;
        let saved_override_path = store.save_rule(Some(&fp.key), &local_override).unwrap();
        assert!(saved_override_path.starts_with(store.root()));
        assert_eq!(
            std::fs::read_to_string(&no_todo_path).unwrap(),
            no_todo_content
        );

        let resolved_after_override = store.resolve_rules(&fp, &binding, &[]);
        let overridden = resolved_after_override
            .iter()
            .find(|r| r.id == "repo/no-todo")
            .unwrap();
        assert_eq!(overridden.scope, RuleScope::Project);
        assert_eq!(overridden.title, "本地覆写版");
        assert_eq!(overridden.severity, Severity::Error);

        // Deleting a Repository rule must fail and leave the repo file intact.
        let arch_rule = resolved.iter().find(|r| r.id == "repo/arch-guard").unwrap();
        assert!(store.delete_rule(arch_rule).is_err());
        assert_eq!(std::fs::read_to_string(&arch_path).unwrap(), arch_content);

        // False-positive guard on a Repository rule writes into review_root only.
        let guard_path = store
            .append_false_positive_guard(&fp.key, arch_rule, "测试文件允许直接引用")
            .unwrap();
        assert!(guard_path.starts_with(store.root()));
        assert_eq!(std::fs::read_to_string(&arch_path).unwrap(), arch_content);

        // Disabling a Repository rule via binding works locally without touching the repo.
        binding.set_rule_enabled("repo/no-eval", false);
        store.save_binding(&fp.key, &binding).unwrap();
        let resolved_disabled = store.resolve_rules(&fp, &binding, &[]);
        let disabled_eval = resolved_disabled
            .iter()
            .find(|r| r.id == "repo/no-eval")
            .unwrap();
        assert!(!disabled_eval.enabled);
        assert_eq!(
            std::fs::read_to_string(&no_eval_path).unwrap(),
            no_eval_content
        );
    }

    #[test]
    fn repo_rule_quota_prioritizes_glint_over_agents_and_caps_invalid_files() {
        let target_repo = tempfile::tempdir().unwrap();
        let repo = target_repo.path();
        let agents_rules = repo.join(".agents/review/rules");
        let glint_rules = repo.join(".glint/review/rules");
        std::fs::create_dir_all(&agents_rules).unwrap();
        std::fs::create_dir_all(&glint_rules).unwrap();

        // Exhaust quota in lower-priority .agents/review/rules/ with > MAX_REPO_RULE_FILES files.
        for i in 0..(MAX_REPO_RULE_FILES + 5) {
            std::fs::write(agents_rules.join(format!("bad-{i:03}.txt")), "unsupported").unwrap();
        }
        std::fs::write(
            agents_rules.join("zzz-low.toml"),
            r#"
id = "repo/shared"
title = "低优先级版本"
engine = "pattern"
pattern = "LOW"
"#,
        )
        .unwrap();

        // Higher-priority .glint/review/rules/ must still be scanned and win on ID conflict.
        std::fs::write(
            glint_rules.join("high.toml"),
            r#"
id = "repo/shared"
title = "高优先级版本"
engine = "pattern"
pattern = "HIGH"
"#,
        )
        .unwrap();

        let loaded = RuleStore::load_repo_rules(repo);
        assert!(loaded.len() <= MAX_REPO_RULE_FILES);
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].id, "repo/shared");
        assert_eq!(loaded[0].title, "高优先级版本");
    }

    #[test]
    fn save_and_delete_reject_parent_traversal_and_keep_non_repo_readme_rule() {
        let parent = tempfile::tempdir().unwrap();
        let review_root = parent.path().join("review");
        std::fs::create_dir_all(&review_root).unwrap();
        let victim_path = parent.path().join("victim.toml");
        std::fs::write(&victim_path, "keep me").unwrap();

        let target_repo = tempfile::tempdir().unwrap();
        let store = RuleStore::new(review_root.clone());
        let fp = crate::fingerprint::resolve_repo_fingerprint(target_repo.path());
        let binding = store.load_binding(&fp).unwrap();

        // save_rule with `..` source_path must NOT write outside review_root.
        let escaped_source = review_root.join("projects/../escaped.toml");
        let rule = ReviewRule {
            id: "custom/safe".into(),
            title: "Safe rule".into(),
            engine: RuleEngine::Pattern,
            severity: Severity::Warning,
            category: "custom".into(),
            languages: vec![],
            paths: vec!["**/*".into()],
            exclude_paths: vec![],
            diff_triggers: vec![],
            tags: vec![],
            message: "msg".into(),
            note: None,
            pattern: Some("foo".into()),
            exclude_pattern: None,
            fix_replace: None,
            max_lines: None,
            ast_yaml: None,
            body: String::new(),
            enabled: true,
            scope: RuleScope::Project,
            source_path: Some(escaped_source),
        };
        let saved = store.save_rule(Some(&fp.key), &rule).unwrap();
        assert!(saved.starts_with(store.root()));
        assert!(!parent.path().join("escaped.toml").exists());

        // delete_rule with `..` source_path pointing to victim must fail and preserve victim.
        let mut bad_delete = rule.clone();
        bad_delete.source_path = Some(review_root.join("../victim.toml"));
        assert!(store.delete_rule(&bad_delete).is_err());
        assert_eq!(std::fs::read_to_string(&victim_path).unwrap(), "keep me");

        // Non-repo rule with id "readme" saved as readme.md must reload cleanly.
        let mut readme_rule = rule;
        readme_rule.id = "readme".into();
        readme_rule.title = "README 检查".into();
        readme_rule.engine = RuleEngine::Ai;
        readme_rule.pattern = None;
        readme_rule.body = "检查说明文档是否同步更新。".into();
        readme_rule.source_path = None;
        let readme_path = store.save_rule(Some(&fp.key), &readme_rule).unwrap();
        assert_eq!(readme_path.file_name().unwrap(), "readme.md");

        let resolved = store.resolve_rules(&fp, &binding, &[]);
        assert!(
            resolved
                .iter()
                .any(|r| r.id == "readme" && r.scope == RuleScope::Project)
        );
    }

    #[cfg(unix)]
    #[test]
    fn repo_rule_scanner_ignores_symlinks_escaping_repo() {
        use std::os::unix::fs::symlink;

        let outside = tempfile::tempdir().unwrap();
        let outside_dir = outside.path().join("ext_dir");
        std::fs::create_dir_all(&outside_dir).unwrap();
        let outside_file = outside.path().join("ext.toml");
        std::fs::write(
            &outside_file,
            r#"
id = "outside/file"
title = "逃逸文件"
engine = "pattern"
pattern = "EXT"
"#,
        )
        .unwrap();
        std::fs::write(
            outside_dir.join("in_dir.toml"),
            r#"
id = "outside/dir"
title = "逃逸目录"
engine = "pattern"
pattern = "EXT_DIR"
"#,
        )
        .unwrap();

        let target_repo = tempfile::tempdir().unwrap();
        let glint_rules = target_repo.path().join(".glint/review/rules");
        std::fs::create_dir_all(&glint_rules).unwrap();
        symlink(&outside_file, glint_rules.join("linked.toml")).unwrap();
        symlink(&outside_dir, glint_rules.join("linked_dir")).unwrap();

        let loaded = RuleStore::load_repo_rules(target_repo.path());
        assert!(loaded.is_empty());
    }
}
