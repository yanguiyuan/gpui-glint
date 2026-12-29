//! Zero-intrusion four-tier rule store rooted at `~/.glint/review/`.

use crate::binding::ProjectBinding;
use crate::fingerprint::RepoFingerprint;
use crate::model::{ReviewRule, RuleScope};
use crate::rule_parser::{builtin_rules, parse_rule_file, serialize_rule};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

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

    /// Loads or initializes `binding.toml` for `fp` under `~/.glint/review/projects/<key>/`.
    pub fn load_binding(&self, fp: &RepoFingerprint) -> Result<ProjectBinding, String> {
        let path = self.project_binding_path(&fp.key);
        ProjectBinding::load_or_create(&path, fp)
    }

    pub fn save_binding(&self, repo_key: &str, binding: &ProjectBinding) -> Result<(), String> {
        binding.save(&self.project_binding_path(repo_key))
    }

    /// Resolves the merged rule set in four-tier priority order:
    /// Builtin < Global < Profile/Subscribed < Project < Adhoc.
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

        // Tier 2: Zero-intrusion project-specific rules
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
            RuleScope::Builtin | RuleScope::Adhoc => {
                return Err("内置或临时规则不支持直接写入磁盘".to_owned());
            }
        };
        std::fs::create_dir_all(&dir).map_err(|e| format!("创建规则目录失败: {e}"))?;
        let (content, ext) = serialize_rule(rule)?;
        let filename = format!("{}.{}", sanitize_filename(&rule.id), ext);
        let path = rule
            .source_path
            .clone()
            .unwrap_or_else(|| dir.join(filename));
        std::fs::write(&path, content).map_err(|e| format!("写入规则文件失败: {e}"))?;
        Ok(path)
    }

    /// Deletes a user-managed rule file under `~/.glint/review/`.
    pub fn delete_rule(&self, rule: &ReviewRule) -> Result<(), String> {
        if matches!(rule.scope, RuleScope::Builtin | RuleScope::Adhoc) {
            return Err("内置规则不支持删除，可通过勾选框禁用".to_owned());
        }
        let Some(path) = rule.source_path.as_deref() else {
            return Err("未找到该规则对应的本地文件".to_owned());
        };
        if !path.starts_with(&self.root) {
            return Err("拒绝删除规则目录之外的文件".to_owned());
        }
        std::fs::remove_file(path).map_err(|e| format!("删除规则文件失败: {e}"))
    }

    /// Appends a false-positive guard line to an AI Markdown rule so it stops firing on similar cases.
    pub fn append_false_positive_guard(
        &self,
        repo_key: &str,
        rule: &ReviewRule,
        reason: &str,
    ) -> Result<PathBuf, String> {
        let mut updated = rule.clone();
        if matches!(updated.scope, RuleScope::Builtin | RuleScope::Adhoc) {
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

fn load_rules_in_dir(dir: &Path, scope: RuleScope) -> Vec<ReviewRule> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut rules = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        if let Ok(rule) = parse_rule_file(&path, scope.clone()) {
            rules.push(rule);
        }
    }
    rules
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
}
