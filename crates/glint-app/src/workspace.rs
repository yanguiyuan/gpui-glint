use crate::backend::Inventory;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct WorkspaceRequirement {
    pub tool_id: String,
    pub requested: String,
    pub source_file: String,
    pub installed_version: Option<String>,
    pub satisfied: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct WorkspaceReport {
    pub root: Option<PathBuf>,
    pub config_files: Vec<String>,
    pub requirements: Vec<WorkspaceRequirement>,
    pub has_mise_config: bool,
}

fn normalize_tool_id(raw: &str) -> String {
    let trimmed = raw.trim().to_ascii_lowercase();
    match trimmed.as_str() {
        "nodejs" | "node.js" => "node".into(),
        "golang" => "go".into(),
        "py" => "python".into(),
        "rustlang" => "rust".into(),
        "jdk" | "temurin" | "openjdk" => "java".into(),
        _ => trimmed,
    }
}

fn strip_comment(line: &str) -> &str {
    let mut in_single = false;
    let mut in_double = false;
    for (idx, ch) in line.char_indices() {
        match ch {
            '\'' if !in_double => in_single = !in_single,
            '"' if !in_single => in_double = !in_double,
            '#' if !in_single && !in_double => return line[..idx].trim(),
            _ => {}
        }
    }
    line.trim()
}

fn unquote(val: &str) -> String {
    val.trim()
        .trim_matches('"')
        .trim_matches('\'')
        .trim()
        .to_string()
}

fn parse_mise_toml_tools(content: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut in_tools = false;
    for raw in content.lines() {
        let line = strip_comment(raw);
        if line.is_empty() {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            let section = line[1..line.len() - 1].trim();
            in_tools = section == "tools";
            continue;
        }
        if !in_tools {
            continue;
        }
        let Some((key, val)) = line.split_once('=') else {
            continue;
        };
        let tool = normalize_tool_id(&unquote(key));
        let val = val.trim();
        if tool.is_empty() || val.is_empty() {
            continue;
        }
        if val.starts_with('[') && val.ends_with(']') {
            for item in val[1..val.len() - 1].split(',') {
                let ver = unquote(item);
                if !ver.is_empty() {
                    out.push((tool.clone(), ver));
                }
            }
        } else {
            let ver = unquote(val);
            if !ver.is_empty() {
                out.push((tool, ver));
            }
        }
    }
    out
}

fn parse_tool_versions(content: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for raw in content.lines() {
        let line = strip_comment(raw);
        if line.is_empty() {
            continue;
        }
        let mut parts = line.split_whitespace();
        let Some(tool) = parts.next() else {
            continue;
        };
        let tool_id = normalize_tool_id(tool);
        let versions: Vec<&str> = parts.collect();
        if versions.is_empty() {
            out.push((tool_id, "latest".into()));
        } else {
            for ver in versions {
                out.push((tool_id.clone(), ver.to_string()));
            }
        }
    }
    out
}

fn parse_rust_toolchain_toml(content: &str) -> Option<String> {
    for raw in content.lines() {
        let line = strip_comment(raw);
        if let Some((k, v)) = line.split_once('=')
            && k.trim() == "channel"
        {
            let channel = unquote(v);
            if !channel.is_empty() {
                return Some(channel);
            }
        }
    }
    None
}

fn version_matches(requested: &str, installed: &str) -> bool {
    let req = requested.trim().trim_start_matches('v').to_ascii_lowercase();
    let inst = installed.trim().trim_start_matches('v').to_ascii_lowercase();
    if req.is_empty() || matches!(req.as_str(), "latest" | "lts" | "stable" | "system" | "*") {
        return !inst.is_empty();
    }
    // Strip simple range operators like >=, ^, ~ for lenient satisfaction checks.
    let cleaned = req
        .trim_start_matches(">=")
        .trim_start_matches("<=")
        .trim_start_matches('>')
        .trim_start_matches('<')
        .trim_start_matches('^')
        .trim_start_matches('~')
        .trim_start_matches('=')
        .trim();
    if cleaned.is_empty() {
        return !inst.is_empty();
    }
    // Take first comparator if separated by whitespace / ||.
    let first = cleaned
        .split("||")
        .next()
        .unwrap_or(cleaned)
        .split_whitespace()
        .next()
        .unwrap_or(cleaned)
        .trim_start_matches('v');
    inst == first
        || inst
            .strip_prefix(first)
            .is_some_and(|rest| rest.starts_with('.') || rest.starts_with('-') || rest.starts_with('_'))
        || (first == "lts" && !inst.is_empty())
}

fn lookup_installed_versions(inv: &Inventory, tool_id: &str) -> Vec<String> {
    let mut versions = inv.installed_versions_for_tool(tool_id);
    if versions.is_empty()
        && let Some(ext) = inv.external.get(tool_id)
        && !ext.as_os_str().is_empty()
    {
        // Only treat external binaries as present for loose "latest" checks when no version string exists.
        versions.push(String::new());
    }
    versions
}

pub(crate) fn scan_workspace(root: &Path, inv: &Inventory) -> WorkspaceReport {
    let mut report = WorkspaceReport {
        root: Some(root.to_path_buf()),
        ..Default::default()
    };
    let mut seen: HashSet<(String, String, String)> = HashSet::new();
    let mut push = |tool_id: String, requested: String, source_file: &str| {
        let key = (tool_id.clone(), requested.clone(), source_file.to_string());
        if !seen.insert(key) {
            return;
        }
        let candidates = inv.installed_versions_for_tool(&tool_id);
        let matched = candidates
            .iter()
            .find(|v| version_matches(&requested, v))
            .cloned();
        let satisfied = matched.is_some();
        let installed_version = matched.or_else(|| candidates.into_iter().next());
        let _ = lookup_installed_versions; // keep helper used only if needed
        report.requirements.push(WorkspaceRequirement {
            tool_id,
            requested,
            source_file: source_file.to_string(),
            installed_version,
            satisfied,
        });
    };

    for name in ["mise.toml", ".mise.toml"] {
        let path = root.join(name);
        if let Ok(content) = std::fs::read_to_string(&path) {
            report.has_mise_config = true;
            report.config_files.push(name.into());
            for (tool, ver) in parse_mise_toml_tools(&content) {
                push(tool, ver, name);
            }
        }
    }

    let tv = root.join(".tool-versions");
    if let Ok(content) = std::fs::read_to_string(&tv) {
        report.has_mise_config = true;
        report.config_files.push(".tool-versions".into());
        for (tool, ver) in parse_tool_versions(&content) {
            push(tool, ver, ".tool-versions");
        }
    }

    let rt_toml = root.join("rust-toolchain.toml");
    if let Ok(content) = std::fs::read_to_string(&rt_toml) {
        report.config_files.push("rust-toolchain.toml".into());
        if let Some(ch) = parse_rust_toolchain_toml(&content) {
            push("rust".into(), ch, "rust-toolchain.toml");
        }
    } else {
        let rt = root.join("rust-toolchain");
        if let Ok(content) = std::fs::read_to_string(&rt) {
            report.config_files.push("rust-toolchain".into());
            let ch = content
                .lines()
                .map(strip_comment)
                .find(|l| !l.is_empty())
                .unwrap_or("stable");
            push("rust".into(), ch.into(), "rust-toolchain");
        }
    }

    for name in [".nvmrc", ".node-version"] {
        let path = root.join(name);
        if let Ok(content) = std::fs::read_to_string(&path) {
            report.config_files.push(name.into());
            if let Some(line) = content.lines().map(strip_comment).find(|l| !l.is_empty()) {
                let ver = line.trim_start_matches('v').trim();
                if !ver.is_empty() {
                    push("node".into(), ver.into(), name);
                }
            }
        }
    }

    let py = root.join(".python-version");
    if let Ok(content) = std::fs::read_to_string(&py) {
        report.config_files.push(".python-version".into());
        if let Some(line) = content.lines().map(strip_comment).find(|l| !l.is_empty()) {
            push("python".into(), line.trim().into(), ".python-version");
        }
    }

    let pkg_json = root.join("package.json");
    if let Ok(content) = std::fs::read_to_string(&pkg_json)
        && let Ok(val) = serde_json::from_str::<serde_json::Value>(&content)
    {
        let mut used = false;
        if let Some(pm) = val.get("packageManager").and_then(|v| v.as_str())
            && let Some((name, ver)) = pm.split_once('@')
        {
            let ver = ver.split('+').next().unwrap_or(ver).trim();
            if !name.is_empty() && !ver.is_empty() {
                push(normalize_tool_id(name), ver.into(), "package.json");
                used = true;
            }
        }
        if let Some(node) = val
            .get("engines")
            .and_then(|e| e.get("node"))
            .and_then(|v| v.as_str())
        {
            let node = node.trim();
            if !node.is_empty() {
                push("node".into(), node.into(), "package.json");
                used = true;
            }
        }
        if used {
            report.config_files.push("package.json".into());
        }
    }

    report
}

pub(crate) fn export_mise_toml(inv: &Inventory) -> String {
    let mut keys = inv.mise_global_specs();
    keys.sort_by(|a, b| a.0.cmp(&b.0));
    let mut out = String::from("[tools]\n");
    for (tool, versions) in keys {
        if versions.len() == 1 {
            out.push_str(&format!("{tool} = \"{}\"\n", versions[0]));
        } else if versions.len() > 1 {
            let arr = versions
                .iter()
                .map(|v| format!("\"{v}\""))
                .collect::<Vec<_>>()
                .join(", ");
            out.push_str(&format!("{tool} = [{arr}]\n"));
        }
    }
    out
}

pub(crate) fn export_brewfile(inv: &Inventory) -> String {
    let mut out = String::new();
    let mut formulas = inv.formula_names();
    formulas.sort();
    for f in formulas {
        out.push_str(&format!("brew \"{f}\"\n"));
    }
    let mut casks = inv.cask_names();
    casks.sort();
    for c in casks {
        out.push_str(&format!("cask \"{c}\"\n"));
    }
    out
}

pub(crate) fn parse_import_spec(text: &str) -> Vec<(String, String)> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }
    if trimmed.contains("[tools]") || trimmed.lines().any(|l| {
        let s = strip_comment(l);
        s.contains('=') && !s.starts_with("brew ") && !s.starts_with("cask ")
    }) {
        let content = if trimmed.contains("[tools]") {
            trimmed.to_string()
        } else {
            format!("[tools]\n{trimmed}")
        };
        let parsed = parse_mise_toml_tools(&content);
        if !parsed.is_empty() {
            return parsed;
        }
    }
    // Support Brewfile lines or `.tool-versions` lines.
    let mut out = Vec::new();
    for raw in trimmed.lines() {
        let line = strip_comment(raw);
        if line.is_empty() {
            continue;
        }
        if let Some(rest) = line.strip_prefix("brew ") {
            let name = unquote(rest.split(',').next().unwrap_or(rest));
            if !name.is_empty() {
                out.push((normalize_tool_id(&name), "latest".into()));
            }
            continue;
        }
        if let Some(rest) = line.strip_prefix("cask ") {
            let name = unquote(rest.split(',').next().unwrap_or(rest));
            if !name.is_empty() {
                out.push((normalize_tool_id(&name), "latest".into()));
            }
            continue;
        }
        for pair in parse_tool_versions(line) {
            out.push(pair);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scans_workspace_config_files_and_matches_versions() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("mise.toml"),
            "[tools]\nnode = \"22\"\npython = [\"3.12\", \"3.13\"] # multi\n",
        )
        .unwrap();
        std::fs::write(dir.path().join(".tool-versions"), "nodejs 20.18.0\n# comment\ngo 1.24\n")
            .unwrap();
        std::fs::write(
            dir.path().join("rust-toolchain.toml"),
            "[toolchain]\nchannel = \"1.85.0\"\n",
        )
        .unwrap();
        std::fs::write(dir.path().join(".nvmrc"), "v22.14.0\n").unwrap();
        std::fs::write(
            dir.path().join("package.json"),
            r#"{"packageManager":"pnpm@9.15.0+sha512.abc","engines":{"node":">=20"}}"#,
        )
        .unwrap();

        let inv = Inventory::with_test_versions(&[
            ("node", vec!["22.14.0", "20.18.0"]),
            ("python", vec!["3.12.7"]),
            ("go", vec!["1.24.3"]),
        ]);
        let report = scan_workspace(dir.path(), &inv);
        assert!(report.has_mise_config);
        assert!(report.config_files.contains(&"mise.toml".into()));
        assert!(report.config_files.contains(&".tool-versions".into()));
        assert!(report.config_files.contains(&"rust-toolchain.toml".into()));
        assert!(report.config_files.contains(&"package.json".into()));

        let find = |tool: &str, req: &str| {
            report
                .requirements
                .iter()
                .find(|r| r.tool_id == tool && r.requested == req)
                .unwrap()
        };
        assert!(find("node", "22").satisfied);
        assert!(find("node", "22.14.0").satisfied);
        assert!(find("node", "20.18.0").satisfied);
        assert!(find("node", ">=20").satisfied);
        assert!(find("python", "3.12").satisfied);
        assert!(!find("python", "3.13").satisfied);
        assert!(find("go", "1.24").satisfied);
        assert!(!find("rust", "1.85.0").satisfied);
        assert!(!find("pnpm", "9.15.0").satisfied);
    }

    #[test]
    fn exports_and_parses_snapshots() {
        let inv = Inventory::with_test_snapshot(
            &[("node", vec!["22", "20"]), ("python", vec!["3.13"])],
            &["sqlite", "starship"],
            &["iterm2"],
        );
        let toml = export_mise_toml(&inv);
        assert!(toml.contains("[tools]"));
        assert!(toml.contains("node = [\"22\", \"20\"]"));
        assert!(toml.contains("python = \"3.13\""));

        let parsed = parse_import_spec(&toml);
        assert!(parsed.contains(&("node".into(), "22".into())));
        assert!(parsed.contains(&("node".into(), "20".into())));
        assert!(parsed.contains(&("python".into(), "3.13".into())));

        let brewfile = export_brewfile(&inv);
        assert!(brewfile.contains("brew \"sqlite\""));
        assert!(brewfile.contains("cask \"iterm2\""));

        let tv = parse_import_spec("nodejs 22.1\ngo 1.24\n# ignore\njust\n");
        assert_eq!(
            tv,
            vec![
                ("node".into(), "22.1".into()),
                ("go".into(), "1.24".into()),
                ("just".into(), "latest".into()),
            ]
        );
    }
}
