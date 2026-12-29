//! Zero-intrusion repository fingerprinting.
//!
//! Maps any local repository or git worktree to a stable `<slug>-<hash8>` key
//! under `~/.glint/review/projects/` without writing any files into the repo.

use sha2::{Digest, Sha256};
use std::path::Path;
use std::process::Command;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RepoFingerprint {
    /// Directory name under `~/.glint/review/projects/`, e.g. `gpui-glint-a1b2c3d4`.
    pub key: String,
    pub display_name: String,
    pub remote_key: Option<String>,
    pub normalized_path: String,
}

/// Normalizes SSH / HTTPS / Git remote URLs into a canonical `host/owner/repo` string
/// so clones and worktrees of the same repository share project-level rules.
pub fn normalize_remote_url(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }

    let without_scheme = if let Some(rest) = trimmed.strip_prefix("https://") {
        rest.to_owned()
    } else if let Some(rest) = trimmed.strip_prefix("http://") {
        rest.to_owned()
    } else if let Some(rest) = trimmed.strip_prefix("ssh://") {
        rest.to_owned()
    } else if let Some(rest) = trimmed.strip_prefix("git://") {
        rest.to_owned()
    } else if let Some((host_part, path_part)) = trimmed.split_once(':') {
        // SCP-like syntax: git@gitlab.internal:im/woa-im-logic.git
        if !host_part.contains('/') && !host_part.contains('\\') {
            format!("{host_part}/{path_part}")
        } else {
            return None;
        }
    } else {
        return None;
    };

    // Strip userinfo (e.g. `git@`)
    let without_user = match without_scheme.split_once('/') {
        Some((authority, path)) => {
            let host = authority
                .rsplit_once('@')
                .map_or(authority, |(_, h)| h);
            // Strip optional explicit port (`host:22`)
            let host = host.split_once(':').map_or(host, |(h, _)| h);
            format!("{host}/{path}")
        }
        None => return None,
    };

    let cleaned = without_user
        .trim_end_matches('/')
        .strip_suffix(".git")
        .unwrap_or(without_user.trim_end_matches('/'))
        .trim_end_matches('/');

    if cleaned.is_empty() {
        None
    } else {
        Some(cleaned.to_ascii_lowercase())
    }
}

fn short_hash8(input: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(input.as_bytes());
    let digest = hasher.finalize();
    format!(
        "{:02x}{:02x}{:02x}{:02x}",
        digest[0], digest[1], digest[2], digest[3]
    )
}

fn slugify(raw: &str) -> String {
    let mut out = String::new();
    let mut prev_dash = false;
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            prev_dash = false;
        } else if !prev_dash && !out.is_empty() {
            out.push('-');
            prev_dash = true;
        }
    }
    let trimmed = out.trim_matches('-');
    if trimmed.is_empty() {
        "repo".to_owned()
    } else {
        trimmed.chars().take(32).collect()
    }
}

fn read_origin_remote(repo_root: &Path) -> Option<String> {
    let mut cmd = Command::new("git");
    cmd.args(["config", "--get", "remote.origin.url"])
        .current_dir(repo_root);
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let output = cmd.output().ok()?;
    if !output.status.success() {
        return None;
    }
    let raw = String::from_utf8_lossy(&output.stdout);
    normalize_remote_url(&raw)
}

/// Computes the zero-intrusion fingerprint for `repo_root`.
pub fn resolve_repo_fingerprint(repo_root: &Path) -> RepoFingerprint {
    let normalized_path = gpui_glint::paths::display_path(repo_root).replace('\\', "/");
    let remote_key = read_origin_remote(repo_root);
    let display_name = remote_key
        .as_deref()
        .and_then(|r| r.rsplit('/').next())
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .or_else(|| {
            repo_root
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
        })
        .unwrap_or_else(|| "repo".to_owned());

    let identity = remote_key
        .as_deref()
        .map(str::to_owned)
        .unwrap_or_else(|| {
            if cfg!(windows) {
                normalized_path.to_ascii_lowercase()
            } else {
                normalized_path.clone()
            }
        });

    let key = format!("{}-{}", slugify(&display_name), short_hash8(&identity));
    RepoFingerprint {
        key,
        display_name,
        remote_key,
        normalized_path,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_ssh_and_https_remotes_to_same_key() {
        let a = normalize_remote_url("git@gitlab.internal:IM/woa-im-logic.git");
        let b = normalize_remote_url("https://gitlab.internal/im/woa-im-logic.git");
        let c = normalize_remote_url("ssh://git@gitlab.internal:2222/im/woa-im-logic/");
        assert_eq!(a.as_deref(), Some("gitlab.internal/im/woa-im-logic"));
        assert_eq!(a, b);
        assert_eq!(b, c);
    }

    #[test]
    fn fingerprint_falls_back_cleanly_for_local_folder() {
        let tmp = tempfile::tempdir().unwrap();
        let fp = resolve_repo_fingerprint(tmp.path());
        assert!(fp.remote_key.is_none());
        assert!(!fp.key.is_empty());
        assert!(!fp.display_name.is_empty());
    }
}
