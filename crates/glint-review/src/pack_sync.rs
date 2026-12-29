//! Git-based team rule pack subscription & synchronization (`~/.glint/review/subscribed/`).

use crate::binding::ProjectBinding;
use crate::fingerprint::RepoFingerprint;
use crate::rule_parser::parse_rule_file;
use crate::model::RuleScope;
use crate::rule_store::RuleStore;
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Clone, Debug)]
pub struct PackSyncResult {
    pub pack_name: String,
    pub pack_dir: PathBuf,
    pub rule_count: usize,
    pub updated: bool,
}

/// Derives a safe local directory slug from a Git URL or local repo path.
pub fn pack_name_from_url(url: &str) -> String {
    let trimmed = url.trim().trim_end_matches(['/', '\\']);
    let without_git = trimmed.strip_suffix(".git").unwrap_or(trimmed);
    let tail = without_git
        .rsplit(['/', '\\', ':'])
        .next()
        .unwrap_or("team-rules");
    let mut slug = String::new();
    for ch in tail.chars() {
        if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' {
            slug.push(ch.to_ascii_lowercase());
        } else {
            slug.push('-');
        }
    }
    let cleaned = slug.trim_matches('-');
    if cleaned.is_empty() {
        "team-rules".to_owned()
    } else {
        cleaned.to_owned()
    }
}

/// Clones (or fast-forward pulls if already present) a Git rule pack into
/// `~/.glint/review/subscribed/<pack_name>/`.
pub fn subscribe_pack(
    store: &RuleStore,
    repo_url: &str,
    pack_name_override: Option<&str>,
) -> Result<PackSyncResult, String> {
    let url = repo_url.trim();
    if url.is_empty() {
        return Err("请输入规则包 Git 仓库地址或本地 Git 路径".to_owned());
    }
    let pack_name = pack_name_override
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(pack_name_from_url)
        .unwrap_or_else(|| pack_name_from_url(url));

    let pack_dir = store.subscribed_pack_dir(&pack_name);
    let updated = if pack_dir.join(".git").exists() {
        run_git(&["-C", &pack_dir.to_string_lossy(), "pull", "--ff-only"])?;
        true
    } else {
        if let Some(parent) = pack_dir.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("创建规则包目录失败: {e}"))?;
        }
        run_git(&[
            "clone",
            "--depth",
            "1",
            url,
            &pack_dir.to_string_lossy(),
        ])?;
        false
    };

    let rule_count = count_rules_in_pack(&pack_dir);
    Ok(PackSyncResult {
        pack_name,
        pack_dir,
        rule_count,
        updated,
    })
}

/// Pulls latest commits for an already-subscribed pack in `~/.glint/review/subscribed/<pack_name>/`.
pub fn sync_pack(store: &RuleStore, pack_name: &str) -> Result<PackSyncResult, String> {
    let pack_dir = store.subscribed_pack_dir(pack_name);
    if !pack_dir.join(".git").exists() {
        return Err(format!("规则包 `{pack_name}` 不存在或不是 Git 仓库"));
    }
    run_git(&["-C", &pack_dir.to_string_lossy(), "pull", "--ff-only"])?;
    let rule_count = count_rules_in_pack(&pack_dir);
    Ok(PackSyncResult {
        pack_name: pack_name.to_owned(),
        pack_dir,
        rule_count,
        updated: true,
    })
}

/// Binds `pack_name` into the current project's zero-intrusion `binding.toml`.
pub fn bind_pack_to_project(
    store: &RuleStore,
    fp: &RepoFingerprint,
    binding: &mut ProjectBinding,
    pack_name: &str,
) -> Result<(), String> {
    if !binding
        .rules
        .subscribed_packs
        .iter()
        .any(|p| p == pack_name)
    {
        binding.rules.subscribed_packs.push(pack_name.to_owned());
        store.save_binding(&fp.key, binding)?;
    }
    Ok(())
}

/// Removes `pack_name` from the current project's `binding.toml` (leaves cached repo on disk).
pub fn unbind_pack_from_project(
    store: &RuleStore,
    fp: &RepoFingerprint,
    binding: &mut ProjectBinding,
    pack_name: &str,
) -> Result<(), String> {
    binding
        .rules
        .subscribed_packs
        .retain(|p| p != pack_name);
    store.save_binding(&fp.key, binding)
}

fn count_rules_in_pack(pack_dir: &Path) -> usize {
    let mut total = count_rules_in_dir(&pack_dir.join("rules"));
    if let Ok(entries) = std::fs::read_dir(pack_dir.join("profiles")) {
        for entry in entries.flatten() {
            total += count_rules_in_dir(&entry.path().join("rules"));
        }
    }
    total
}

fn count_rules_in_dir(dir: &Path) -> usize {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return 0;
    };
    entries
        .flatten()
        .filter(|e| e.path().is_file() && parse_rule_file(&e.path(), RuleScope::Global).is_ok())
        .count()
}

fn run_git(args: &[&str]) -> Result<String, String> {
    let mut cmd = Command::new("git");
    cmd.args(args);
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let out = cmd
        .output()
        .map_err(|e| format!("执行 git 失败（请确认已安装 git）: {e}"))?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr).trim().to_owned();
        return Err(if stderr.is_empty() {
            "git 命令执行失败".to_owned()
        } else {
            stderr
        });
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn subscribes_and_syncs_local_git_rule_pack() {
        let upstream = tempfile::tempdir().unwrap();
        let review_root = tempfile::tempdir().unwrap();
        let target_repo = tempfile::tempdir().unwrap();

        let rules_dir = upstream.path().join("rules");
        std::fs::create_dir_all(&rules_dir).unwrap();
        std::fs::write(
            rules_dir.join("no-panic.toml"),
            "id = \"team/no-panic\"\ntitle = \"禁止 panic!\"\nseverity = \"error\"\npaths = [\"**/*.rs\"]\npattern = \"panic!\"\nmessage = \"avoid panic\"\n",
        )
        .unwrap();

        let up_str = upstream.path().to_string_lossy().into_owned();
        run_git(&["-C", &up_str, "init"]).unwrap();
        run_git(&["-C", &up_str, "config", "user.email", "test@example.com"]).unwrap();
        run_git(&["-C", &up_str, "config", "user.name", "Tester"]).unwrap();
        run_git(&["-C", &up_str, "add", "."]).unwrap();
        run_git(&["-C", &up_str, "commit", "-m", "init rules"]).unwrap();

        let store = RuleStore::new(review_root.path().to_path_buf());
        let fp = crate::fingerprint::resolve_repo_fingerprint(target_repo.path());
        let mut binding = store.load_binding(&fp).unwrap();

        let res = subscribe_pack(&store, &up_str, Some("team-rust-pack")).unwrap();
        assert_eq!(res.pack_name, "team-rust-pack");
        assert_eq!(res.rule_count, 1);
        assert!(!res.updated);

        bind_pack_to_project(&store, &fp, &mut binding, &res.pack_name).unwrap();
        let resolved = store.resolve_rules(&fp, &binding, &[]);
        assert!(resolved.iter().any(|r| r.id == "team/no-panic"));

        // Second sync should pull cleanly.
        let res2 = sync_pack(&store, "team-rust-pack").unwrap();
        assert!(res2.updated);
        assert_eq!(res2.rule_count, 1);

        // Target repo stays 100% untouched.
        assert_eq!(std::fs::read_dir(target_repo.path()).unwrap().count(), 0);
    }
}
