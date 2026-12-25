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

const MAX_MAKEFILE_BYTES: usize = 2 * 1024 * 1024;
const MAX_INCLUDE_DEPTH: usize = 8;
const MAX_INCLUDED_FILES: usize = 32;

#[derive(Debug, PartialEq, Eq)]
enum MakeItem {
    Target(String),
    Include(String),
}

fn strip_include_directive(line: &str, continued: bool) -> Option<&str> {
    let rest = line
        .strip_prefix("include")
        .or_else(|| line.strip_prefix("-include"))
        .or_else(|| line.strip_prefix("sinclude"))?;
    if rest.is_empty() {
        return continued.then_some("");
    }
    if !rest.starts_with(|c: char| c.is_ascii_whitespace()) {
        return None;
    }
    let rest = rest.trim_start();
    if rest.starts_with('=')
        || rest.starts_with(":=")
        || rest.starts_with("::=")
        || rest.starts_with("+=")
        || rest.starts_with("?=")
        || rest.starts_with("!=")
    {
        return None;
    }
    Some(rest)
}

fn push_include_paths(items: &mut Vec<MakeItem>, rest: &str) {
    for token in rest.split_whitespace() {
        if let Some(path) = normalize_include_path(token) {
            items.push(MakeItem::Include(path));
        }
    }
}

fn normalize_include_path(raw: &str) -> Option<String> {
    if raw.is_empty()
        || raw.contains(['$', '*', '?', '[', ']', '%', '\0'])
        || raw.starts_with(['/', '\\'])
    {
        return None;
    }
    let bytes = raw.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        return None;
    }
    let mut parts = Vec::new();
    for part in raw.split(['/', '\\']) {
        match part {
            "" | "." => continue,
            ".." => {
                parts.pop()?;
            }
            _ => parts.push(part),
        }
    }
    if parts.is_empty() {
        None
    } else {
        Some(parts.join("/"))
    }
}

fn parse_make_items(source: &str) -> Vec<MakeItem> {
    let mut items = vec![];
    let mut define_depth = 0usize;
    let mut continuation = false;
    let mut include_continuation = false;
    for raw_line in source.lines() {
        let continued = continuation;
        let trimmed_end = raw_line.trim_end();
        continuation = trimmed_end.ends_with('\\');
        let line_without_slash = if continuation {
            &trimmed_end[..trimmed_end.len() - 1]
        } else {
            trimmed_end
        };
        if continued {
            if include_continuation {
                let line = line_without_slash.split('#').next().unwrap_or("").trim();
                push_include_paths(&mut items, line);
                if !continuation {
                    include_continuation = false;
                }
            }
            continue;
        }
        include_continuation = false;
        if raw_line.starts_with('\t') {
            continue;
        }
        let line = line_without_slash.split('#').next().unwrap_or("").trim();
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
        if let Some(rest) = strip_include_directive(line, continuation) {
            push_include_paths(&mut items, rest);
            include_continuation = continuation;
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
            items.push(MakeItem::Target(target.into()));
        }
    }
    items
}

pub fn make_actions(source: &str) -> Vec<Action> {
    let mut seen = HashSet::new();
    let mut actions = vec![];
    for item in parse_make_items(source) {
        if let MakeItem::Target(target) = item
            && seen.insert(target.clone())
        {
            actions.push(Action {
                name: target.clone(),
                command: format!("make {target}"),
                target: Some(target),
            });
        }
    }
    actions
}

fn push_target_action(seen: &mut HashSet<String>, actions: &mut Vec<Action>, target: String) {
    if seen.insert(target.clone()) {
        actions.push(Action {
            name: target.clone(),
            command: format!("make {target}"),
            target: Some(target),
        });
    }
}

async fn read_remote_makefile(
    remote: &ssh_project::Remote,
    path: &str,
    max_bytes: usize,
) -> Result<Option<String>, String> {
    let first = remote
        .action(
            "read_file",
            serde_json::json!({"path":path,"line_numbers":false,"include_metadata":true,"lines":500}),
            false,
        )
        .await;
    let first = match first {
        Ok(value) => value,
        Err(error) if error.contains("No such file") || error.contains("不存在") => {
            return Ok(None);
        }
        Err(error) => return Err(error),
    };
    let mut text = first["content"].as_str().unwrap_or_default().to_string();
    if text.len() > max_bytes {
        return Err("Makefile 过大，未完成识别".into());
    }
    let mut next = first["next_line"].as_u64();
    while let Some(start) = next {
        if text.len() > max_bytes || start > 20000 {
            return Err("Makefile 过大，未完成识别".into());
        }
        let page = remote
            .action(
                "read_file",
                serde_json::json!({"path":path,"line_numbers":false,"include_metadata":true,"lines":500,"start_line":start}),
                false,
            )
            .await?;
        text.push_str(page["content"].as_str().unwrap_or_default());
        next = page["next_line"].as_u64();
    }
    Ok(Some(text))
}

fn read_local_included(
    root: &Path,
    rel_path: &str,
    remaining_bytes: usize,
    visited: &mut HashSet<PathBuf>,
) -> Option<String> {
    let path = root.join(rel_path);
    let meta = std::fs::metadata(&path).ok()?;
    if !meta.is_file() || meta.len() as usize > remaining_bytes {
        return None;
    }
    let key = std::fs::canonicalize(&path).unwrap_or_else(|_| path.clone());
    if !visited.insert(key) {
        return None;
    }
    std::fs::read_to_string(path).ok()
}

pub async fn discover(root: PathBuf) -> Result<Vec<Action>, String> {
    const NAMES: [&str; 3] = ["GNUmakefile", "makefile", "Makefile"];
    if ssh_project::is_remote(&root) {
        let remote = ssh_project::Remote::from_path(&root)?;
        // Probe names via read-only file operations; never invoke make, even -n.
        for name in NAMES {
            let Some(root_text) = read_remote_makefile(&remote, name, MAX_MAKEFILE_BYTES).await?
            else {
                continue;
            };
            let mut seen = HashSet::new();
            let mut actions = Vec::new();
            let mut visited = HashSet::from([name.to_string()]);
            let mut total_bytes = root_text.len();
            let mut files_read = 1usize;
            let mut stack = vec![(0usize, parse_make_items(&root_text).into_iter())];
            while let Some((depth, iter)) = stack.last_mut() {
                let Some(item) = iter.next() else {
                    stack.pop();
                    continue;
                };
                let depth = *depth;
                match item {
                    MakeItem::Target(target) => push_target_action(&mut seen, &mut actions, target),
                    MakeItem::Include(rel_path) => {
                        if depth >= MAX_INCLUDE_DEPTH || files_read >= MAX_INCLUDED_FILES {
                            continue;
                        }
                        if !visited.insert(rel_path.clone()) {
                            continue;
                        }
                        let remaining = MAX_MAKEFILE_BYTES.saturating_sub(total_bytes);
                        if remaining == 0 {
                            continue;
                        }
                        if let Ok(Some(text)) =
                            read_remote_makefile(&remote, &rel_path, remaining).await
                        {
                            total_bytes = total_bytes.saturating_add(text.len());
                            files_read += 1;
                            stack.push((depth + 1, parse_make_items(&text).into_iter()));
                        }
                    }
                }
            }
            return Ok(actions);
        }
        return Ok(vec![]);
    }
    tokio::task::spawn_blocking(move || {
        for name in NAMES {
            let path = root.join(name);
            match std::fs::metadata(&path) {
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
                Err(e) => return Err(e.to_string()),
                Ok(meta) if meta.len() as usize > MAX_MAKEFILE_BYTES => {
                    return Err("Makefile 超过 2MB，未识别".into());
                }
                Ok(_) => {
                    let root_key = std::fs::canonicalize(&path).unwrap_or_else(|_| path.clone());
                    let root_text = std::fs::read_to_string(&path).map_err(|e| e.to_string())?;
                    let mut seen = HashSet::new();
                    let mut actions = Vec::new();
                    let mut visited = HashSet::from([root_key]);
                    let mut total_bytes = root_text.len();
                    let mut files_read = 1usize;
                    let mut stack = vec![(0usize, parse_make_items(&root_text).into_iter())];
                    while let Some((depth, iter)) = stack.last_mut() {
                        let Some(item) = iter.next() else {
                            stack.pop();
                            continue;
                        };
                        let depth = *depth;
                        match item {
                            MakeItem::Target(target) => {
                                push_target_action(&mut seen, &mut actions, target);
                            }
                            MakeItem::Include(rel_path) => {
                                if depth >= MAX_INCLUDE_DEPTH || files_read >= MAX_INCLUDED_FILES {
                                    continue;
                                }
                                let remaining = MAX_MAKEFILE_BYTES.saturating_sub(total_bytes);
                                if remaining == 0 {
                                    continue;
                                }
                                if let Some(text) =
                                    read_local_included(&root, &rel_path, remaining, &mut visited)
                                {
                                    total_bytes = total_bytes.saturating_add(text.len());
                                    files_read += 1;
                                    stack.push((depth + 1, parse_make_items(&text).into_iter()));
                                }
                            }
                        }
                    }
                    return Ok(actions);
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
include := not-an-include
%.o: %.c
	$(CC) -c $<
define HELPER
ignored:
endef
build test:
	echo ok
include:
	echo literal-target
"#;
        let actions = make_actions(src);
        let names: Vec<_> = actions.iter().map(|a| a.name.as_str()).collect();
        assert_eq!(names, vec!["build", "test", "include"]);
        assert_eq!(action_command(&actions[0]), "make -- build");
    }

    #[tokio::test]
    async fn discover_follows_static_includes_and_guards_cycles_and_missing_files() {
        let dir = tempfile::tempdir().unwrap();
        let script_dir = dir.path().join("script");
        std::fs::create_dir_all(&script_dir).unwrap();
        std::fs::write(
            dir.path().join("Makefile"),
            r#"
before:
	echo before
-include script/template.mk
include \
    script/extra.mk \
    script/missing.mk
sinclude $(DYNAMIC)/ignored.mk ../outside.mk /etc/passwd
after:
	echo after
"#,
        )
        .unwrap();
        std::fs::write(
            script_dir.join("template.mk"),
            r#"
-include script/nested.mk
template_build:
	echo template
after:
	echo duplicate-in-template
"#,
        )
        .unwrap();
        std::fs::write(
            script_dir.join("nested.mk"),
            r#"
# Circular reference back to Makefile and template.mk
-include Makefile script/template.mk
nested_task:
	echo nested
"#,
        )
        .unwrap();
        std::fs::write(
            script_dir.join("extra.mk"),
            r#"
extra_task:
	echo extra
"#,
        )
        .unwrap();

        let actions = discover(dir.path().to_path_buf()).await.unwrap();
        let names: Vec<_> = actions.iter().map(|a| a.name.as_str()).collect();
        assert_eq!(
            names,
            vec!["before", "nested_task", "template_build", "after", "extra_task"]
        );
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
