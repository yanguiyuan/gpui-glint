use crate::model::WebAppSpec;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct SavedWebWorkspace {
    #[serde(default)]
    pub apps: Vec<WebAppSpec>,
    #[serde(default)]
    pub active_app_id: Option<String>,
    #[serde(default)]
    pub sidebar_width: Option<f32>,
    #[serde(default = "default_true")]
    pub sidebar_visible: bool,
    #[serde(default)]
    pub harness_preset_added: bool,
}

fn default_true() -> bool {
    true
}

fn base_dir() -> PathBuf {
    if let Some(home) = gpui_glint::paths::home_dir() {
        return home.join(".glint");
    }
    PathBuf::from(".glint")
}

pub fn default_config_path() -> PathBuf {
    base_dir().join("web_apps.json")
}

pub fn default_profiles_dir() -> PathBuf {
    base_dir().join("web_profiles")
}

pub fn load_config(path: &Path) -> SavedWebWorkspace {
    let mut saved = std::fs::read_to_string(path)
        .ok()
        .and_then(|raw| serde_json::from_str::<SavedWebWorkspace>(&raw).ok())
        .unwrap_or_else(|| SavedWebWorkspace {
            apps: Vec::new(),
            active_app_id: None,
            sidebar_width: None,
            sidebar_visible: true,
            harness_preset_added: false,
        });
    if saved.apps.is_empty() {
        saved.apps = WebAppSpec::builtin_presets();
    } else if !saved.harness_preset_added && !saved.apps.iter().any(|a| a.id == crate::harness::ID)
    {
        saved.apps.push(WebAppSpec::deepseek_harness());
    }
    saved.harness_preset_added = true;
    if saved
        .active_app_id
        .as_ref()
        .is_none_or(|id| !saved.apps.iter().any(|a| &a.id == id))
    {
        saved.active_app_id = saved.apps.first().map(|a| a.id.clone());
    }
    saved
}

pub fn save_config(path: &Path, state: &SavedWebWorkspace) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("创建目录失败：{e}"))?;
    }
    let json =
        serde_json::to_string_pretty(state).map_err(|e| format!("序列化 Web 应用配置失败：{e}"))?;
    std::fs::write(path, json).map_err(|e| format!("保存 Web 应用配置失败：{e}"))?;
    Ok(())
}

#[test]
fn upgrades_existing_apps_once_and_respects_removal() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("apps.json");
    std::fs::write(&path, r#"{"apps":[{"id":"mine","name":"Mine","url":"https://example.org"}],"active_app_id":"mine"}"#).unwrap();
    let mut saved = load_config(&path);
    assert_eq!(saved.active_app_id.as_deref(), Some("mine"));
    assert_eq!(saved.apps.len(), 2);
    assert_eq!(saved.apps.pop().unwrap(), WebAppSpec::deepseek_harness());
    save_config(&path, &saved).unwrap();
    assert_eq!(load_config(&path).apps, saved.apps);
}
