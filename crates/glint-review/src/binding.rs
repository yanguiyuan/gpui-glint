//! Zero-intrusion project binding (`~/.glint/review/projects/<key>/binding.toml`).

use crate::fingerprint::RepoFingerprint;
use crate::model::{DiffFilterMode, Severity};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProjectBinding {
    pub schema_version: u32,
    pub project: ProjectMeta,
    pub rules: RulesConfig,
    pub overrides: RuleOverrides,
    pub ignore: IgnoreConfig,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProjectMeta {
    pub display_name: String,
    pub remote_key: Option<String>,
    pub known_paths: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct RulesConfig {
    pub profiles: Vec<String>,
    pub subscribed_packs: Vec<String>,
    pub read_repo_agent_docs: bool,
    pub diff_filter_mode: DiffFilterMode,
}

impl Default for RulesConfig {
    fn default() -> Self {
        Self {
            profiles: Vec::new(),
            subscribed_packs: Vec::new(),
            read_repo_agent_docs: true,
            diff_filter_mode: DiffFilterMode::Added,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct RuleOverrides {
    pub disabled_rules: Vec<String>,
    pub severity: BTreeMap<String, Severity>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct IgnoreConfig {
    pub paths: Vec<String>,
}

impl Default for ProjectBinding {
    fn default() -> Self {
        Self {
            schema_version: 1,
            project: ProjectMeta::default(),
            rules: RulesConfig::default(),
            overrides: RuleOverrides::default(),
            ignore: IgnoreConfig::default(),
        }
    }
}

impl ProjectBinding {
    pub fn for_fingerprint(fp: &RepoFingerprint) -> Self {
        Self {
            schema_version: 1,
            project: ProjectMeta {
                display_name: fp.display_name.clone(),
                remote_key: fp.remote_key.clone(),
                known_paths: vec![fp.normalized_path.clone()],
            },
            ..Self::default()
        }
    }

    pub fn load_or_create(path: &Path, fp: &RepoFingerprint) -> Result<Self, String> {
        if path.is_file() {
            let raw = std::fs::read_to_string(path)
                .map_err(|e| format!("读取 binding.toml 失败: {e}"))?;
            let mut binding: Self = toml::from_str(&raw)
                .map_err(|e| format!("解析 binding.toml 失败: {e}"))?;
            if !binding
                .project
                .known_paths
                .iter()
                .any(|p| p.eq_ignore_ascii_case(&fp.normalized_path))
            {
                binding.project.known_paths.push(fp.normalized_path.clone());
                let _ = binding.save(path);
            }
            return Ok(binding);
        }

        let binding = Self::for_fingerprint(fp);
        binding.save(path)?;
        Ok(binding)
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("创建项目规则目录失败: {e}"))?;
        }
        let body = toml::to_string_pretty(self)
            .map_err(|e| format!("序列化 binding.toml 失败: {e}"))?;
        std::fs::write(path, body).map_err(|e| format!("写入 binding.toml 失败: {e}"))
    }

    pub fn set_rule_enabled(&mut self, rule_id: &str, enabled: bool) {
        if enabled {
            self.overrides.disabled_rules.retain(|id| id != rule_id);
        } else if !self.overrides.disabled_rules.iter().any(|id| id == rule_id) {
            self.overrides.disabled_rules.push(rule_id.to_owned());
        }
    }

    pub fn is_rule_disabled(&self, rule_id: &str) -> bool {
        self.overrides.disabled_rules.iter().any(|id| id == rule_id)
    }
}
