use super::{Source, checked, git};
use crate::change::Change;
use crate::preview_source::PreviewSource;
use std::{
    io::{BufRead, BufReader, Read, Write},
    path::Path,
    process::Stdio,
    sync::Arc,
};

const MAX_AUTO_DIFF_BYTES: usize = 2 * 1024 * 1024;

/// Decoded result of one entry requested via `git cat-file --batch`.
#[derive(Debug)]
pub(crate) enum BatchBlob {
    Missing,
    Tree,
    Submodule(String),
    Text { oid: String, text: String },
}

impl BatchBlob {
    pub(crate) fn into_text(self) -> String {
        match self {
            Self::Missing | Self::Tree => String::new(),
            Self::Submodule(oid) => format!("Subproject commit {oid}\n"),
            Self::Text { text, .. } => text,
        }
    }

    pub(crate) fn oid(&self) -> Option<&str> {
        match self {
            Self::Submodule(oid) | Self::Text { oid, .. } => Some(oid.as_str()),
            Self::Missing | Self::Tree => None,
        }
    }
}

/// Read one or more Git object specs in a single `git cat-file --batch` process,
/// enforcing the 2 MiB auto-preview limit on the object header before reading the payload.
pub(crate) fn batch_read_blobs(
    root: &Path,
    specs: &[(&str, &Path)],
    manual: bool,
) -> Result<Vec<BatchBlob>, LoadError> {
    if specs.is_empty() {
        return Ok(Vec::new());
    }
    if specs
        .iter()
        .any(|(spec, _)| spec.contains('\n') || spec.contains('\r'))
    {
        return specs
            .iter()
            .map(|(spec, path)| single_blob_fallback(root, path, spec, manual))
            .collect();
    }
    #[cfg(test)]
    super::GIT_CALLS.with(|count| count.set(count.get() + 1));
    let mut child = crate::child_process::command("git")
        .current_dir(root)
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("GIT_TERMINAL_PROMPT", "0")
        .args(["cat-file", "--batch"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| e.to_string())?;
    if let Some(mut stdin) = child.stdin.take() {
        let mut input = String::new();
        for (spec, _) in specs {
            input.push_str(spec);
            input.push('\n');
        }
        stdin.write_all(input.as_bytes()).map_err(|e| e.to_string())?;
    }
    let Some(stdout) = child.stdout.take() else {
        let _ = child.kill();
        let _ = child.wait();
        return Err("无法读取 Git 对象输出".into());
    };
    let mut reader = BufReader::new(stdout);
    let mut results = Vec::with_capacity(specs.len());
    let mut header_buf = Vec::with_capacity(128);
    for (spec, path) in specs {
        header_buf.clear();
        let read = reader
            .read_until(b'\n', &mut header_buf)
            .map_err(|e| e.to_string())?;
        if read == 0 {
            let _ = child.kill();
            let _ = child.wait();
            return Err("Git 对象流意外结束".into());
        }
        while matches!(header_buf.last(), Some(b'\n' | b'\r')) {
            header_buf.pop();
        }
        let header = std::str::from_utf8(&header_buf).map_err(|_| "Git 对象头不是 UTF-8")?;
        if header.ends_with(" missing") || header.ends_with(" ambiguous") {
            results.push(BatchBlob::Missing);
            continue;
        }
        let mut parts = header.split_whitespace();
        let (Some(oid), Some(kind), Some(size_str)) =
            (parts.next(), parts.next(), parts.next())
        else {
            let _ = child.kill();
            let _ = child.wait();
            return Err("Git 文件对象格式无效".into());
        };
        let size: usize = size_str.parse().map_err(|_| "Git 文件大小无效")?;
        let origin = |len| PreviewSource::blob(root, path, spec, len);
        match kind {
            "blob" => {
                if !manual && size > MAX_AUTO_DIFF_BYTES {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(LoadError::LargeFile(origin(size as u64)));
                }
                let mut bytes = vec![0u8; size];
                reader.read_exact(&mut bytes).map_err(|e| e.to_string())?;
                let mut nl = [0u8; 1];
                let _ = reader.read_exact(&mut nl);
                match decode_text(bytes, manual, origin) {
                    Ok(text) => results.push(BatchBlob::Text {
                        oid: oid.to_owned(),
                        text,
                    }),
                    Err(err) => {
                        let _ = child.kill();
                        let _ = child.wait();
                        return Err(err);
                    }
                }
            }
            "commit" => {
                skip_exact(&mut reader, size + 1)?;
                results.push(BatchBlob::Submodule(oid.to_owned()));
            }
            "tree" => {
                skip_exact(&mut reader, size + 1)?;
                results.push(BatchBlob::Tree);
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("所选改动不是文件".into());
            }
        }
    }
    let _ = child.wait();
    Ok(results)
}

fn skip_exact<R: Read>(reader: &mut R, mut remaining: usize) -> Result<(), LoadError> {
    let mut buf = [0u8; 4096];
    while remaining > 0 {
        let chunk = remaining.min(buf.len());
        reader
            .read_exact(&mut buf[..chunk])
            .map_err(|e| e.to_string())?;
        remaining -= chunk;
    }
    Ok(())
}

fn single_blob_fallback(
    root: &Path,
    path: &Path,
    spec: &str,
    manual: bool,
) -> Result<BatchBlob, LoadError> {
    let size = git(root, &["cat-file", "-s", spec])?;
    if !size.status.success() {
        return Ok(BatchBlob::Missing);
    }
    let size: usize = String::from_utf8_lossy(&size.stdout)
        .trim()
        .parse()
        .map_err(|_| "Git 文件大小无效")?;
    let origin = |len| PreviewSource::blob(root, path, spec, len);
    if !manual && size > MAX_AUTO_DIFF_BYTES {
        return Err(LoadError::LargeFile(origin(size as u64)));
    }
    let bytes = checked(root, &["cat-file", "blob", spec])?;
    let text = decode_text(bytes, manual, origin)?;
    Ok(BatchBlob::Text {
        oid: String::new(),
        text,
    })
}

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
            let (before, after) = if staged {
                let after_spec = format!(":0:{}", source.label);
                if let Some(head) = source.head.as_deref() {
                    let before_spec = format!("{head}:{}", source.old_path);
                    let mut blobs = batch_read_blobs(
                        &source.root,
                        &[
                            (before_spec.as_str(), source.path.as_path()),
                            (after_spec.as_str(), source.path.as_path()),
                        ],
                        manual,
                    )?;
                    let after = blobs.pop().map_or_else(String::new, BatchBlob::into_text);
                    let before = blobs.pop().map_or_else(String::new, BatchBlob::into_text);
                    (before, after)
                } else {
                    let mut blobs = batch_read_blobs(
                        &source.root,
                        &[(after_spec.as_str(), source.path.as_path())],
                        manual,
                    )?;
                    let after = blobs.pop().map_or_else(String::new, BatchBlob::into_text);
                    (String::new(), after)
                }
            } else {
                // Check worktree size first so >2 MiB files skip reading the index blob too.
                let after = worktree_text(&source.root, &source.path, manual)?;
                let before = if source.untracked {
                    String::new()
                } else {
                    let before_spec = format!(":0:{}", source.label);
                    let mut blobs = batch_read_blobs(
                        &source.root,
                        &[(before_spec.as_str(), source.path.as_path())],
                        manual,
                    )?;
                    blobs.pop().map_or_else(String::new, BatchBlob::into_text)
                };
                (before, after)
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
        } else if let Some(head) = source.head.as_deref() {
            let spec = format!("{head}:{}", source.old_path);
            let mut blobs = batch_read_blobs(
                &source.root,
                &[(spec.as_str(), source.path.as_path())],
                manual,
            )?;
            Some(blobs.pop().map_or_else(String::new, BatchBlob::into_text))
        } else {
            None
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

