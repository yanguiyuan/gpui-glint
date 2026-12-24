//! Filesystem path labels. Formatting must never replace stored paths or I/O targets.
use std::borrow::Cow;
use std::ffi::OsStr;
use std::path::{Component, Path, PathBuf};

/// Normalizes a filesystem path string into its standard platform form
/// (stripping Windows verbatim prefixes like `\\?\`, `\?\`, `//?/`, `/?/`,
/// and `UNC` variants without altering device paths, relative paths, POSIX
/// paths, or remote URIs).
pub fn normalize_path_str(path: &str) -> Cow<'_, str> {
    if let Some((rest, slash)) = strip_verbatim_prefix(path) {
        if rest.len() >= 4
            && rest[..3].eq_ignore_ascii_case("UNC")
            && matches!(rest.as_bytes()[3], b'\\' | b'/')
        {
            let prefix = if slash == '/' { "//" } else { r"\\" };
            return Cow::Owned(format!("{prefix}{}", &rest[4..]));
        }
        let bytes = rest.as_bytes();
        if bytes.len() >= 3
            && bytes[0].is_ascii_alphabetic()
            && bytes[1] == b':'
            && matches!(bytes[2], b'\\' | b'/')
        {
            return Cow::Borrowed(rest);
        }
    }
    Cow::Borrowed(path)
}

/// Alias for [`normalize_path_str`].
pub fn normalize_windows_verbatim_path(path: &str) -> Cow<'_, str> {
    normalize_path_str(path)
}

fn strip_verbatim_prefix(path: &str) -> Option<(&str, char)> {
    if let Some(rest) = path
        .strip_prefix(r"\\?\")
        .or_else(|| path.strip_prefix(r"\?\"))
    {
        return Some((rest, '\\'));
    }
    if let Some(rest) = path
        .strip_prefix("//?/")
        .or_else(|| path.strip_prefix("/?/"))
    {
        return Some((rest, '/'));
    }
    None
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

/// Returns a `PathBuf` with any Windows verbatim prefix (`\\?\`, `\\?\UNC\`)
/// stripped on Windows, and the original `PathBuf` untouched on other platforms.
pub fn normalize_path_buf(path: impl AsRef<Path>) -> PathBuf {
    #[cfg(windows)]
    {
        PathBuf::from(display_path(path))
    }
    #[cfg(not(windows))]
    {
        path.as_ref().to_path_buf()
    }
}

/// Formats a full path for UI display (such as tab tooltips), joining relative
/// paths against `root`, stripping Windows verbatim prefixes (`\\?\`, `//?/`),
/// and unifying local path separators on Windows without altering remote URIs.
pub fn display_full_path(path: impl AsRef<Path>, root: Option<&Path>) -> String {
    let raw = path.as_ref();
    let combined = if raw.is_absolute() {
        raw.to_path_buf()
    } else if let Some(root) = root {
        root.join(raw)
    } else {
        raw.to_path_buf()
    };
    let clean = display_path(&combined);
    #[cfg(windows)]
    if !clean.contains("://") {
        return clean.replace('/', "\\");
    }
    clean
}

/// Converts a local path to forward-slash (`/`) form for platform-agnostic
/// indexing and display.
pub fn to_slash_path(path: impl AsRef<Path>) -> String {
    let clean = display_path(path);
    if cfg!(windows) && !clean.contains("://") {
        clean.replace('\\', "/")
    } else {
        clean
    }
}

/// Resolves the current user's home directory across platforms.
pub fn home_dir() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        std::env::var_os("USERPROFILE")
            .or_else(|| std::env::var_os("HOME"))
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
    }
    #[cfg(not(windows))]
    {
        std::env::var_os("HOME")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
    }
}

/// Normalizes a path into a canonical key for equality / grouping comparisons
/// (strips Windows verbatim prefixes, unifies slashes to `/`, trims trailing `/`,
/// and folds ASCII case on Windows).
pub fn comparable_path_key(path: impl AsRef<Path>) -> String {
    let raw = path.as_ref().to_string_lossy();
    let normalized = normalize_windows_verbatim_path(raw.trim());
    let unified = normalized.replace('\\', "/");
    let trimmed = if unified.len() > 1 {
        unified.trim_end_matches('/')
    } else {
        unified.as_str()
    };
    if cfg!(windows) {
        trimmed.to_ascii_lowercase()
    } else {
        trimmed.to_owned()
    }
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
            ("//?/D:/项目/a.md", "D:/项目/a.md"),
            ("/?/D:/项目/a.md", "D:/项目/a.md"),
            (r"\\?\UNC\server\share\a.md", r"\\server\share\a.md"),
            ("//?/UNC/server/share/a.md", "//server/share/a.md"),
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
