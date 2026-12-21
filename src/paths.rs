//! Filesystem path labels. Formatting must never replace stored paths or I/O targets.
use std::borrow::Cow;
use std::ffi::OsStr;
use std::path::{Component, Path, PathBuf};

/// Normalizes a Windows verbatim path (`\\?\...`, `\\?\UNC\...`) or its
/// CommonMark-unescaped single-backslash form (`\?\...`, `\?\UNC\...`) into a
/// standard drive/UNC path so `Path::is_absolute()` and `file://` parsing work.
pub fn normalize_windows_verbatim_path(path: &str) -> Cow<'_, str> {
    if let Some(share) = path
        .strip_prefix(r"\\?\UNC\")
        .or_else(|| path.strip_prefix(r"\?\UNC\"))
    {
        return Cow::Owned(format!(r"\\{share}"));
    }
    if let Some(drive) = path
        .strip_prefix(r"\\?\")
        .or_else(|| path.strip_prefix(r"\?\"))
    {
        let bytes = drive.as_bytes();
        if bytes.len() >= 3 && bytes[0].is_ascii_alphabetic() && bytes[1..3] == *b":\\" {
            return Cow::Borrowed(drive);
        }
    }
    Cow::Borrowed(path)
}

/// Extracts a local filesystem path from a `file://` URI, handling Windows
/// drive letters (`file:///D:/...`, `file://D:\...`) and verbatim prefixes
/// (`\\?\`, `\?\`). Returns `None` if `value` does not start with `file://`.
pub fn strip_file_uri(value: &str) -> Option<Cow<'_, str>> {
    let rest = value.strip_prefix("file://")?;
    let trimmed = rest.trim_start_matches('/');
    let normalized = normalize_windows_verbatim_path(trimmed);
    let bytes = normalized.as_bytes();
    if (bytes.len() >= 3 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':')
        || normalized.starts_with(r"\\")
    {
        return Some(normalized);
    }
    Some(Cow::Borrowed(rest))
}

/// Show familiar Windows drive/UNC syntax without changing device paths,
/// relative paths, POSIX paths, or SSH URIs. No filesystem access is performed.
pub fn display_path(path: impl AsRef<Path>) -> String {
    let path = path.as_ref().to_string_lossy();
    normalize_windows_verbatim_path(&path).into_owned()
}

/// Formats a path for UI display, stripping any Windows verbatim prefix (`\\?\`)
/// and shortening it relative to `root` (with `/` separators) when `path` lies
/// inside `root`.
pub fn display_relative_path(path: impl AsRef<Path>, root: Option<&Path>) -> String {
    let clean_path = display_path(path);
    let Some(root) = root else {
        return clean_path;
    };
    let clean_root = display_path(root);
    let path_norm = clean_path.replace('\\', "/");
    let root_norm = clean_root.replace('\\', "/");
    let root_trimmed = root_norm.trim_end_matches('/');
    if root_trimmed.is_empty() {
        return clean_path;
    }
    let path_parts: Vec<&str> = path_norm.split('/').filter(|s| !s.is_empty()).collect();
    let root_parts: Vec<&str> = root_trimmed.split('/').filter(|s| !s.is_empty()).collect();
    let is_windows_style = clean_root.contains('\\')
        || (clean_root.as_bytes().len() >= 2 && clean_root.as_bytes()[1] == b':');
    let matches_root = path_parts.len() > root_parts.len()
        && path_parts.iter().zip(root_parts.iter()).all(|(a, b)| {
            if cfg!(windows) || is_windows_style {
                a.eq_ignore_ascii_case(b)
            } else {
                a == b
            }
        });
    if matches_root {
        path_parts[root_parts.len()..].join("/")
    } else {
        clean_path
    }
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
    fn strip_file_uri_and_verbatim_handle_commonmark_unescaped_windows_paths() {
        assert_eq!(
            normalize_windows_verbatim_path(r"\?\D:\Workspace\IM\main.go"),
            r"D:\Workspace\IM\main.go"
        );
        assert_eq!(
            normalize_windows_verbatim_path(r"\?\UNC\server\share\main.go"),
            r"\\server\share\main.go"
        );
        assert_eq!(
            strip_file_uri(r"file://\?\D:\Workspace\IM\main.go").as_deref(),
            Some(r"D:\Workspace\IM\main.go")
        );
        assert_eq!(
            strip_file_uri(r"file:///\\?\D:\Workspace\IM\main.go").as_deref(),
            Some(r"D:\Workspace\IM\main.go")
        );
        assert_eq!(
            strip_file_uri("file:///D:/Workspace/IM/main.go").as_deref(),
            Some("D:/Workspace/IM/main.go")
        );
        assert_eq!(
            strip_file_uri("file:///tmp/main.rs").as_deref(),
            Some("/tmp/main.rs")
        );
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

    #[test]
    fn display_relative_path_strips_windows_verbatim_and_shortens_under_root() {
        assert_eq!(
            display_relative_path(
                r"\\?\D:\Workspace\sample\internal\handler.go",
                Some(Path::new(r"D:\Workspace\sample")),
            ),
            "internal/handler.go"
        );
        assert_eq!(
            display_relative_path(
                r"\\?\d:\workspace\sample\internal\handler.go",
                Some(Path::new(r"D:\Workspace\sample")),
            ),
            "internal/handler.go"
        );
        assert_eq!(
            display_relative_path(
                r"\\?\D:\Other\handler.go",
                Some(Path::new(r"D:\Workspace\sample")),
            ),
            r"D:\Other\handler.go"
        );
        assert_eq!(
            display_relative_path(
                "/home/dev/sample/src/main.rs",
                Some(Path::new("/home/dev/sample")),
            ),
            "src/main.rs"
        );
    }
}
