//! User-triggered, project-scoped and cross-project quick commands.
//! Discovery parses Makefiles statically and never evaluates make code.

use crate::{atomic_file, ssh_project};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashSet},
    path::{Path, PathBuf},
};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Action {
    pub name: String,
    pub command: String,
    #[serde(default)]
    pub target: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActionScope {
    Project,
    Global,
}

#[derive(Default, Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Config {
    #[serde(default)]
    pub global: Vec<Action>,
    #[serde(default)]
    pub projects: BTreeMap<PathBuf, Vec<Action>>,
}

pub fn load_config(path: &Path) -> Result<(Option<String>, Config), String> {
    atomic_file::current(path).and_then(|text| {
        let config = text
            .as_deref()
            .map(serde_json::from_str::<Config>)
            .transpose()
            .map_err(|e| format!("项目操作配置无效：{e}"))?
            .unwrap_or_default();
        Ok((text, config))
    })
}

pub fn save_config(path: &Path, before: Option<&str>, config: &Config) -> Result<String, String> {
    let text = serde_json::to_string_pretty(config).map_err(|e| e.to_string())?;
    let parent = path.parent().ok_or("配置目录无效")?;
    std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    let file_name = path.file_name().ok_or("配置文件名无效")?;
    let canonical = parent.canonicalize().map_err(|e| e.to_string())?.join(file_name);
    atomic_file::replace(&canonical, before, &text)?;
    Ok(text)
}

pub fn make_actions(source: &str) -> Vec<Action> {
    let mut seen = HashSet::new();
    let mut actions = vec![];
    let mut define_depth = 0usize;
    let mut continuation = false;
    for line in source.lines() {
        let continued = continuation;
        continuation = line.trim_end().ends_with('\\');
        if continued || line.starts_with('\t') {
            continue;
        }
        let line = line.split('#').next().unwrap_or("").trim();
        if line.starts_with("define ") {
            define_depth += 1;
            continue;
        }
        if line == "endef" {
            define_depth = define_depth.saturating_sub(1);
            continue;
        }
        if define_depth > 0 {
            continue;
        }
        let Some((targets, rest)) = line.split_once(':') else {
            continue;
        };
        if targets.contains(['=', '$', '%', '\\']) || rest.starts_with('=') {
            continue;
        }
        for target in targets.split_whitespace() {
            // Deliberately offer only literal, shell-safe targets. Computed and
            // pattern rules cannot be discovered without evaluating make code.
            if target.starts_with(['.', '-'])
                || !target
                    .chars()
                    .all(|c| c.is_alphanumeric() || "_./-".contains(c))
            {
                continue;
            }
            if seen.insert(target.to_string()) {
                actions.push(Action {
                    name: target.into(),
                    command: format!("make {target}"),
                    target: Some(target.into()),
                });
            }
        }
    }
    actions
}

pub async fn discover(root: PathBuf) -> Result<Vec<Action>, String> {
    const NAMES: [&str; 3] = ["GNUmakefile", "makefile", "Makefile"];
    if ssh_project::is_remote(&root) {
        let remote = ssh_project::Remote::from_path(&root)?;
        // Probe names via read-only file operations; never invoke make, even -n.
        for name in NAMES {
            let first = remote
                .action(
                    "read_file",
                    serde_json::json!({"path":name,"line_numbers":false,"include_metadata":true,"lines":500}),
                    false,
                )
                .await;
            let first = match first {
                Ok(value) => value,
                Err(error) if error.contains("No such file") || error.contains("不存在") => {
                    continue;
                }
                Err(error) => return Err(error),
            };
            let mut text = first["content"].as_str().unwrap_or_default().to_string();
            let mut next = first["next_line"].as_u64();
            while let Some(start) = next {
                if text.len() > 2 * 1024 * 1024 || start > 20000 {
                    return Err("Makefile 过大，未完成识别".into());
                }
                let page = remote
                    .action(
                        "read_file",
                        serde_json::json!({"path":name,"line_numbers":false,"include_metadata":true,"lines":500,"start_line":start}),
                        false,
                    )
                    .await?;
                text.push_str(page["content"].as_str().unwrap_or_default());
                next = page["next_line"].as_u64();
            }
            return Ok(make_actions(&text));
        }
        return Ok(vec![]);
    }
    tokio::task::spawn_blocking(move || {
        for name in NAMES {
            let path = root.join(name);
            match std::fs::metadata(&path) {
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
                Err(e) => return Err(e.to_string()),
                Ok(meta) if meta.len() > 2 * 1024 * 1024 => {
                    return Err("Makefile 超过 2MB，未识别".into());
                }
                Ok(_) => {
                    return std::fs::read_to_string(path)
                        .map(|text| make_actions(&text))
                        .map_err(|e| e.to_string());
                }
            }
        }
        Ok(vec![])
    })
    .await
    .map_err(|e| e.to_string())?
}

pub fn action_command(action: &Action) -> String {
    action
        .target
        .as_ref()
        .map(|target| format!("make -- {target}"))
        .unwrap_or_else(|| action.command.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn make_actions_parses_literal_targets_and_skips_variables_and_patterns() {
        let src = r#"
.PHONY: build test
CC := gcc
%.o: %.c
	$(CC) -c $<
define HELPER
ignored:
endef
build test:
	echo ok
"#;
        let actions = make_actions(src);
        let names: Vec<_> = actions.iter().map(|a| a.name.as_str()).collect();
        assert_eq!(names, vec!["build", "test"]);
        assert_eq!(action_command(&actions[0]), "make -- build");
    }

    #[test]
    fn config_roundtrips_global_and_project_actions() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("project-actions.json");
        let mut cfg = Config::default();
        cfg.global.push(Action {
            name: "status".into(),
            command: "git status -s".into(),
            target: None,
        });
        let saved = save_config(&path, None, &cfg).unwrap();
        let (raw, loaded) = load_config(&path).unwrap();
        assert_eq!(raw.as_deref(), Some(saved.as_str()));
        assert_eq!(loaded, cfg);
    }
}
