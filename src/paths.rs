//! Filesystem path labels. Formatting must never replace stored paths or I/O targets.
use std::ffi::OsStr;
use std::path::{Component, Path, PathBuf};

/// Show familiar Windows drive/UNC syntax without changing device paths,
/// relative paths, POSIX paths, or SSH URIs. No filesystem access is performed.
pub fn display_path(path: impl AsRef<Path>) -> String {
    let path = path.as_ref().to_string_lossy();
    if let Some(share) = path.strip_prefix(r"\\?\UNC\") {
        return format!(r"\\{share}");
    }
    if let Some(drive) = path.strip_prefix(r"\\?\") {
        let bytes = drive.as_bytes();
        if bytes.len() >= 3 && bytes[0].is_ascii_alphabetic() && bytes[1..3] == *b":\\" {
            return drive.to_owned();
        }
    }
    path.into_owned()
}

fn same_path_component(a: &OsStr, b: &OsStr) -> bool {
    if cfg!(windows) {
        a.to_string_lossy()
            .eq_ignore_ascii_case(&b.to_string_lossy())
    } else {
        a == b
    }
}

/// Resolves a relative link against `root`, falling back to `fallback_roots`
/// (including stripping a leading repository-name component) when `root.join(path)`
/// does not exist on disk.
pub fn resolve_relative_link(path: &Path, root: &Path, fallback_roots: &[PathBuf]) -> PathBuf {
    let primary = root.join(path);
    if fallback_roots.is_empty() || primary.exists() {
        return primary;
    }

    let mut components = path.components();
    let (first, rest) = match components.next() {
        Some(Component::Normal(first)) => (Some(first), components.as_path()),
        _ => (None, Path::new("")),
    };

    for candidate_root in fallback_roots {
        let direct = candidate_root.join(path);
        if direct.exists() {
            return direct;
        }
        if let Some(first) = first
            && !rest.as_os_str().is_empty()
            && candidate_root
                .file_name()
                .is_some_and(|name| same_path_component(name, first))
        {
            let stripped = candidate_root.join(rest);
            if stripped.exists() {
                return stripped;
            }
        }
    }

    primary
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_windows_filesystem_prefixes_are_converted_for_display() {
        for (path, expected) in [
            (r"\\?\D:\项目\a.md", r"D:\项目\a.md"),
            (r"\\?\D:\", r"D:\"),
            (r"\\?\UNC\server\share\a.md", r"\\server\share\a.md"),
            (r"\\server\share\a.md", r"\\server\share\a.md"),
            (r"\\?\Volume{1234}\a.md", r"\\?\Volume{1234}\a.md"),
            (r"\\.\pipe\service", r"\\.\pipe\service"),
            (
                "ssh://user@host/project/a.md",
                "ssh://user@host/project/a.md",
            ),
            ("/home/user/a.md", "/home/user/a.md"),
            ("docs/components.md", "docs/components.md"),
        ] {
            assert_eq!(display_path(path), expected);
        }
    }

    #[test]
    fn resolve_relative_link_prefers_primary_and_falls_back_to_sibling_roots() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("agentspace");
        let sibling = dir.path().join("qn-auto");
        std::fs::create_dir_all(home.join("docs")).unwrap();
        std::fs::create_dir_all(sibling.join("docs")).unwrap();
        std::fs::write(home.join("docs/shared.md"), "home").unwrap();
        std::fs::write(sibling.join("docs/shared.md"), "sibling").unwrap();
        std::fs::write(sibling.join("docs/todo.md"), "todo").unwrap();

        let fallbacks = vec![sibling.clone()];
        assert_eq!(
            resolve_relative_link(Path::new("docs/shared.md"), &home, &fallbacks),
            home.join("docs/shared.md")
        );
        assert_eq!(
            resolve_relative_link(Path::new("docs/todo.md"), &home, &fallbacks),
            sibling.join("docs/todo.md")
        );
        assert_eq!(
            resolve_relative_link(Path::new("qn-auto/docs/todo.md"), &home, &fallbacks),
            sibling.join("docs/todo.md")
        );
        assert_eq!(
            resolve_relative_link(Path::new("docs/missing.md"), &home, &fallbacks),
            home.join("docs/missing.md")
        );
    }
}
