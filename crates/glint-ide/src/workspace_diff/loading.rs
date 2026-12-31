use super::{Source, checked, git};
use crate::change::Change;
use crate::preview_source::PreviewSource;
use std::{path::Path, sync::Arc};

#[derive(Debug)]
pub enum LoadError {
    LargeFile(PreviewSource),
    Binary(PreviewSource),
    Other(String),
}
impl std::fmt::Display for LoadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::LargeFile(_) => f.write_str("大文件超过 2 MiB，已跳过自动加载"),
            Self::Binary(_) => f.write_str("二进制文件或非 UTF-8 文本不支持文本 Diff"),
            Self::Other(message) => f.write_str(message),
        }
    }
}
impl From<String> for LoadError {
    fn from(message: String) -> Self {
        Self::Other(message)
    }
}
impl From<&str> for LoadError {
    fn from(message: &str) -> Self {
        Self::Other(message.to_owned())
    }
}

fn blob(source: &Source, spec: &str, manual: bool) -> Result<String, LoadError> {
    let size = git(&source.root, &["cat-file", "-s", spec])?;
    if !size.status.success() {
        return Ok(String::new());
    }
    let size: usize = String::from_utf8_lossy(&size.stdout)
        .trim()
        .parse()
        .map_err(|_| "Git 文件大小无效")?;
    let origin = |len| PreviewSource::blob(&source.root, &source.path, spec, len);
    if !manual && size > 2 * 1024 * 1024 {
        return Err(LoadError::LargeFile(origin(size as u64)));
    }
    let bytes = checked(&source.root, &["cat-file", "blob", spec])?;
    decode_text(bytes, manual, origin)
}

fn decode_text(
    bytes: Vec<u8>,
    manual: bool,
    origin: impl FnOnce(u64) -> PreviewSource,
) -> Result<String, LoadError> {
    let size = bytes.len() as u64;
    if !manual && size > 2 * 1024 * 1024 {
        return Err(LoadError::LargeFile(origin(size)));
    }
    match String::from_utf8(bytes) {
        Ok(text) if !text.contains('\0') => Ok(text),
        _ => Err(LoadError::Binary(origin(size))),
    }
}



pub fn worktree_text(root: &Path, path: &Path, manual: bool) -> Result<String, LoadError> {
    let origin = |len| PreviewSource::worktree(root, path, len);
    match std::fs::symlink_metadata(path) {
        Ok(meta) if !meta.is_file() || meta.file_type().is_symlink() => {
            Err("链接和子模块不支持文本预览".into())
        }
        Ok(meta) => {
            let path = path.canonicalize().map_err(|e| e.to_string())?;
            if !path.starts_with(root) {
                return Err("文件位于仓库外，未读取".into());
            }
            if !manual && meta.len() > 2 * 1024 * 1024 {
                return Err(LoadError::LargeFile(origin(meta.len())));
            }
            decode_text(
                std::fs::read(path).map_err(|e| e.to_string())?,
                manual,
                origin,
            )
        }
        Err(e)
            if matches!(
                e.kind(),
                std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory
            ) =>
        {
            Ok(String::new())
        }
        Err(e) => Err(e.to_string().into()),
    }
}

#[cfg(test)]
pub fn load(source: &Source) -> Result<Change, String> {
    load_with_options(source, false).map_err(|error| error.to_string())
}

/// Fetch only changed hunks via `git diff -U3` for large tracked files so the UI
/// renders instantly without reading both full blobs into memory.
fn load_hunk_diff(source: &Source) -> Option<Change> {
    if source.untracked {
        return None;
    }
    let mut args = vec![
        "--literal-pathspecs",
        "diff",
        "--diff-algorithm=histogram",
        "--no-ext-diff",
        "--no-textconv",
        "--no-color",
        "-U3",
    ];
    match source.layer {
        Some(true) => {
            args.push("--cached");
            if let Some(head) = source.head.as_deref() {
                args.push(head);
            }
        }
        Some(false) => {}
        None => {
            if let Some(head) = source.head.as_deref() {
                args.push(head);
            }
        }
    }
    args.push("--");
    args.push(&source.label);
    if source.old_path != source.label {
        args.push(&source.old_path);
    }
    let out = checked(&source.root, &args).ok()?;
    let text = String::from_utf8(out).ok()?;
    if text.contains('\0') {
        return None;
    }
    let lines = crate::diff_hunk::unified_diff_lines(&text);
    if lines.is_empty() {
        return None;
    }
    Some(Change::from_diff_lines(
        source.path.clone(),
        source.label.clone(),
        lines,
    ))
}

/// Manual loading relaxes the preview-size limit only for this request.
pub fn load_with_options(source: &Source, manual: bool) -> Result<Change, LoadError> {
    let result: Result<Change, LoadError> = (|| {
        if let Some(staged) = source.layer {
            let before = if staged {
                match &source.head {
                    Some(head) => blob(source, &format!("{head}:{}", source.old_path), manual)?,
                    None => String::new(),
                }
            } else if source.untracked {
                String::new()
            } else {
                blob(source, &format!(":0:{}", source.label), manual)?
            };
            let after = if staged {
                blob(source, &format!(":0:{}", source.label), manual)?
            } else {
                worktree_text(&source.root, &source.path, manual)?
            };
            return Ok(Change::preview(
                source.path.clone(),
                source.label.clone(),
                Some(before.into()),
                after.into(),
                None,
            ));
        }
        let after = worktree_text(&source.root, &source.path, manual)?;
        let before = if source.untracked || source.head.is_none() {
            None
        } else {
            let spec = format!("{}:{}", source.head.as_deref().unwrap(), source.old_path);
            Some(blob(source, &spec, manual)?)
        };
        Ok(Change::preview(
            source.path.clone(),
            source.label.clone(),
            before.map(Arc::from),
            Arc::from(after),
            None,
        ))
    })();
    match result {
        Err(LoadError::LargeFile(origin)) if !manual && !source.untracked => {
            load_hunk_diff(source).ok_or(LoadError::LargeFile(origin))
        }
        other => other,
    }
}

