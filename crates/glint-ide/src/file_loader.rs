//! Background file loading and target resolution for local and remote preview panes.
use crate::{preview_source, ssh_project};
use base64::Engine as _;
use gpui_glint::components::FilePreviewEntry;
use std::path::{Path, PathBuf};

const IMAGE_LIMIT: u64 = 20 * 1024 * 1024;
#[cfg(target_os = "macos")]
const PDF_LIMIT: u64 = 64 * 1024 * 1024;

#[derive(Clone, Copy)]
enum MediaKind {
    Png,
    #[cfg(target_os = "macos")]
    Photo,
    #[cfg(target_os = "macos")]
    Pdf,
}

fn media_kind(path: &Path) -> Option<MediaKind> {
    match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
        "png" => Some(MediaKind::Png),
        #[cfg(target_os = "macos")]
        "jpg" | "jpeg" => Some(MediaKind::Photo),
        #[cfg(target_os = "macos")]
        "pdf" => Some(MediaKind::Pdf),
        _ => None,
    }
}

impl MediaKind {
    fn limit(self) -> u64 {
        match self {
            #[cfg(target_os = "macos")]
            Self::Pdf => PDF_LIMIT,
            _ => IMAGE_LIMIT,
        }
    }

    fn load(self, bytes: Vec<u8>) -> Result<Loaded, String> {
        match self {
            Self::Png if bytes.starts_with(b"\x89PNG\r\n\x1a\n") => Ok(Loaded::Image(bytes)),
            #[cfg(target_os = "macos")]
            Self::Photo if bytes.starts_with(b"\xff\xd8") => Ok(Loaded::Photo(bytes)),
            #[cfg(target_os = "macos")]
            Self::Pdf
                if bytes[..bytes.len().min(1024)]
                    .windows(5)
                    .any(|head| head == b"%PDF-") =>
            {
                Ok(Loaded::Pdf(bytes))
            }
            _ => Err("文件内容与预览格式不符".into()),
        }
    }
}

pub const LIMIT: u64 = 2 * 1024 * 1024;

pub fn reference_path(root: Option<&Path>, path: &str) -> String {
    if let Some(root) = root.filter(|root| ssh_project::is_remote(root))
        && let Ok(mut remote) = ssh_project::Remote::from_path(root)
    {
        remote.directory = path.to_owned();
        return remote.uri().to_string_lossy().into_owned();
    }
    path.to_owned()
}

#[derive(Clone, Debug, PartialEq)]
pub struct Target {
    pub root: Option<PathBuf>,
    pub path: String,
    pub line: Option<usize>,
    pub end_line: Option<usize>,
}

fn parse_line_span(anchor: &str) -> Option<(usize, Option<usize>)> {
    let mut parts = anchor.split('-');
    let start = parts.next()?.parse::<usize>().ok()?;
    let end = parts
        .next()
        .and_then(|part| part.strip_prefix('L').unwrap_or(part).parse::<usize>().ok());
    Some((start, end))
}

pub fn target(value: &str, root: &Option<PathBuf>) -> Option<Target> {
    target_with_fallbacks(value, root, &[])
}

fn target_with_fallbacks(
    value: &str,
    root: &Option<PathBuf>,
    fallback_roots: &[PathBuf],
) -> Option<Target> {
    let mut value = value
        .trim()
        .strip_prefix('@')
        .unwrap_or(value.trim())
        .to_owned();
    if value.is_empty()
        || value.len() > 2048
        || value.contains(['\n', '\r', '\0'])
        || matches!(value.as_str(), "." | "..")
    {
        return None;
    }
    let mut line = None;
    let mut end_line = None;
    if let Some((path, anchor)) = value.rsplit_once("#L")
        && let Some((start, end)) = parse_line_span(anchor)
    {
        line = Some(start);
        end_line = end;
        value = path.to_owned();
    }
    for _ in 0..2 {
        if let Some((path, number)) = value.rsplit_once(':') {
            if let Some((start, end)) = parse_line_span(number) {
                line = Some(start);
                end_line = end;
                value = path.to_owned();
            } else {
                break;
            }
        }
    }
    let remote = root.as_deref().is_some_and(ssh_project::is_remote);
    if value.starts_with("file://") {
        if remote {
            return None;
        }
        value = reqwest::Url::parse(&value)
            .ok()
            .and_then(|url| url.to_file_path().ok())
            .map(|path| path.to_string_lossy().into_owned())
            .or_else(|| gpui_glint::paths::strip_file_uri(&value).map(|p| p.into_owned()))?;
    } else if value.starts_with("ssh://") {
        let active = ssh_project::Remote::from_path(root.as_deref()?).ok()?;
        let cited = ssh_project::Remote::parse(&value, "~").ok()?;
        if active.target != cited.target || active.port != cited.port {
            return None;
        }
        value = cited.directory;
    } else if value.contains("://") || value.contains(['=', '|', '`']) {
        return None;
    }
    if value.is_empty() || value.starts_with('#') {
        return None;
    }
    if remote {
        return Some(Target {
            root: root.clone(),
            path: value,
            line,
            end_line,
        });
    }
    let path = if let Some(suffix) = value.strip_prefix("~/") {
        PathBuf::from(std::env::var_os("HOME")?).join(suffix)
    } else {
        let normalized = gpui_glint::paths::normalize_windows_verbatim_path(&value);
        let path = PathBuf::from(normalized.as_ref());
        if path.is_absolute() {
            path
        } else {
            gpui_glint::paths::resolve_relative_link(&path, root.as_ref()?, fallback_roots)
        }
    };
    Some(Target {
        root: root.clone(),
        path: path.to_string_lossy().into_owned(),
        line,
        end_line,
    })
}

#[cfg(any(test, feature = "test-utils"))]
pub fn markdown_target(link: &str, root: &Option<PathBuf>) -> Option<Target> {
    markdown_target_with_fallbacks(link, root, &[])
}

pub fn markdown_target_with_fallbacks(
    link: &str,
    root: &Option<PathBuf>,
    fallback_roots: &[PathBuf],
) -> Option<Target> {
    // Leave web schemes and fragment-only links to their own handlers.
    // A colon can also be part of a Windows drive or a path:line destination.
    if link.starts_with('#') || link.starts_with("//") {
        return None;
    }
    if let Some((prefix, rest)) = link.split_once(':')
        && prefix.starts_with(|c: char| c.is_ascii_alphabetic())
        && prefix
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"+-.".contains(&c))
        && !matches!(prefix, "file" | "ssh")
        && !rest.starts_with(|c: char| c.is_ascii_digit())
        && !(cfg!(windows) && prefix.len() == 1 && rest.starts_with(['/', '\\']))
    {
        return None;
    }
    target_with_fallbacks(link, root, fallback_roots)
}

pub fn previewable(path: &Path) -> bool {
    use std::io::Read;
    let Ok(meta) = std::fs::metadata(path) else {
        return false;
    };
    if meta.is_file()
        && let Some(kind) = media_kind(path)
    {
        return match kind {
            MediaKind::Png => meta.len() <= kind.limit(),
            #[cfg(target_os = "macos")]
            _ => true,
        };
    }
    if !meta.is_file() || meta.len() > LIMIT {
        return false;
    }
    let Ok(file) = std::fs::File::open(path) else {
        return false;
    };
    let mut bytes = Vec::new();
    if file.take(8192).read_to_end(&mut bytes).is_err() || bytes.contains(&0) {
        return false;
    }
    // A sample can end in the middle of a UTF-8 codepoint.
    match std::str::from_utf8(&bytes) {
        Ok(_) => true,
        Err(e) => e.error_len().is_none(),
    }
}
pub fn path_key(root: &Option<PathBuf>, path: &str) -> String {
    let mut path = PathBuf::from(path);
    // Relative keys resolve against the same root the lookups use, so a path
    // and its absolute form invalidate the same entry.
    if !path.is_absolute()
        && let Some(root) = root.as_deref()
    {
        path = match ssh_project::Remote::from_path(root) {
            Ok(remote) => Path::new(&remote.directory).join(path),
            Err(_) => root.join(path),
        };
    }
    let mut normalized = PathBuf::new();
    for part in path.components() {
        match part {
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                normalized.pop();
            }
            part => normalized.push(part.as_os_str()),
        }
    }
    normalized.to_string_lossy().into_owned()
}
pub enum Loaded {
    File(String),
    Fallback(preview_source::PreviewSource, bool),
    Image(Vec<u8>),
    #[cfg(target_os = "macos")]
    Photo(Vec<u8>),
    #[cfg(target_os = "macos")]
    Pdf(Vec<u8>),
    #[cfg(target_os = "macos")]
    LocalPhoto(PathBuf),
    #[cfg(target_os = "macos")]
    LocalPdf(PathBuf),
    Directory(Vec<FilePreviewEntry>, bool),
}
pub async fn load_preview(target: Target) -> Result<(String, Option<String>, Loaded), String> {
    if target.root.as_deref().is_some_and(ssh_project::is_remote) {
        crate::async_job::Job::start(load(target))?.result().await
    } else {
        load(target).await
    }
}

pub async fn load(target: Target) -> Result<(String, Option<String>, Loaded), String> {
    if let Some(root) = target.root.as_deref().filter(|p| ssh_project::is_remote(p)) {
        let remote = ssh_project::Remote::from_path(root)?;
        let value = remote
            .action(
                "preview",
                serde_json::json!({"path":target.path, "apple_media": cfg!(target_os = "macos")}),
                true,
            )
            .await?;
        let path = value["path"].as_str().ok_or("远程预览路径无效")?.to_owned();
        let parent = value["parent"].as_str().map(str::to_owned);
        if value["kind"] == "image" || value["kind"] == "media" {
            let kind = media_kind(Path::new(&path)).ok_or("远程文件格式不支持预览")?;
            let content = value["content"].as_str().ok_or("远程预览数据无效")?;
            if content.len() as u64 > kind.limit().div_ceil(3) * 4 {
                return Err("远程文件超过预览大小上限".into());
            }
            let bytes = base64::engine::general_purpose::STANDARD
                .decode(content)
                .map_err(|_| "远程预览数据无效")?;
            if bytes.len() as u64 > kind.limit() {
                return Err("远程文件超过预览大小上限".into());
            }
            return Ok((path, parent, kind.load(bytes)?));
        }
        if value["kind"] == "text" {
            return Ok((
                path,
                parent,
                Loaded::File(
                    value["content"]
                        .as_str()
                        .ok_or("远程文本响应无效")?
                        .to_owned(),
                ),
            ));
        }
        let entries = value["entries"]
            .as_array()
            .ok_or("远程目录响应无效")?
            .iter()
            .filter_map(|v| {
                Some(FilePreviewEntry {
                    name: v["name"].as_str()?.into(),
                    path: v["path"].as_str()?.into(),
                    directory: v["directory"].as_bool()?,
                    previewable: v["previewable"].as_bool()?,
                })
            })
            .collect();
        return Ok((
            path,
            parent,
            Loaded::Directory(entries, value["truncated"].as_bool().unwrap_or(false)),
        ));
    }
    let path = Path::new(&target.path)
        .canonicalize()
        .map_err(|_| "文件或目录不存在，可能已经移动或删除")?;
    let parent = path.parent().map(|p| p.to_string_lossy().into_owned());
    if path.is_dir() {
        let mut entries = Vec::new();
        for item in std::fs::read_dir(&path)
            .map_err(|_| "无法读取目录")?
            .take(1001)
        {
            let item = item.map_err(|_| "无法读取目录条目")?;
            let path = item.path();
            entries.push(FilePreviewEntry {
                name: item.file_name().to_string_lossy().into_owned(),
                path: path.to_string_lossy().into_owned(),
                directory: path.is_dir(),
                previewable: path.is_file(),
            });
        }
        entries.sort_by(|a, b| b.directory.cmp(&a.directory).then(a.name.cmp(&b.name)));
        let truncated = entries.len() > 1000;
        entries.truncate(1000);
        return Ok((
            path.to_string_lossy().into_owned(),
            parent,
            Loaded::Directory(entries, truncated),
        ));
    }
    let metadata = std::fs::metadata(&path).map_err(|_| "无法读取文件属性")?;
    if metadata.is_file()
        && let Some(kind) = media_kind(&path)
    {
        #[cfg(target_os = "macos")]
        match kind {
            MediaKind::Photo => {
                return Ok((
                    path.to_string_lossy().into_owned(),
                    parent,
                    Loaded::LocalPhoto(path),
                ));
            }
            MediaKind::Pdf => {
                return Ok((
                    path.to_string_lossy().into_owned(),
                    parent,
                    Loaded::LocalPdf(path),
                ));
            }
            MediaKind::Png => (),
        }
        use std::io::Read;
        if metadata.len() > kind.limit() {
            return Err(format!(
                "文件超过 {} MB 预览上限",
                kind.limit() / 1024 / 1024
            ));
        }
        let mut bytes = Vec::new();
        std::fs::File::open(&path)
            .map_err(|_| "无法读取文件")?
            .take(kind.limit() + 1)
            .read_to_end(&mut bytes)
            .map_err(|_| "无法读取文件")?;
        if bytes.len() as u64 > kind.limit() {
            return Err("文件超过预览大小上限".into());
        }
        return Ok((
            path.to_string_lossy().into_owned(),
            parent,
            kind.load(bytes)?,
        ));
    }
    if !metadata.is_file() {
        return Err("不支持预览此文件".into());
    }
    let content = if metadata.len() > LIMIT {
        Loaded::Fallback(
            preview_source::PreviewSource::local(&path, metadata.len()),
            false,
        )
    } else {
        use std::io::Read;
        let mut bytes = Vec::new();
        std::fs::File::open(&path)
            .and_then(|file| file.take(LIMIT + 1).read_to_end(&mut bytes))
            .map_err(|e| e.to_string())?;
        let size = bytes.len() as u64;
        match String::from_utf8(bytes) {
            Ok(text) if size <= LIMIT && !text.contains('\0') => Loaded::File(text),
            _ => Loaded::Fallback(
                preview_source::PreviewSource::local(&path, size),
                size <= LIMIT,
            ),
        }
    };
    Ok((path.to_string_lossy().into_owned(), parent, content))
}

// Hover previews read only a small prefix after the requested source line.
// The extra byte lets the display layer detect clipping without a full-file read.
pub async fn load_excerpt(
    target: Target,
    reference: gpui_glint::components::ComposerReference,
) -> Result<String, String> {
    let start = reference.start_line.unwrap_or(1).max(1);
    let lines = reference
        .end_line
        .map(|end| end.saturating_sub(start) + 1)
        .unwrap_or(25)
        .clamp(1, 25);
    if let Some(root) = target.root.as_deref().filter(|p| ssh_project::is_remote(p)) {
        let remote = ssh_project::Remote::from_path(root)?;
        return remote
            .action(
                "preview_excerpt",
                serde_json::json!({"path":target.path,"start_line":start,"lines":lines}),
                true,
            )
            .await?
            .as_str()
            .map(str::to_owned)
            .ok_or("远程预览响应无效".into());
    }
    use std::io::{BufRead, Read};
    let path = Path::new(&target.path);
    if !previewable(path) {
        return Err("不支持预览此文件".into());
    }
    let mut reader = std::io::BufReader::new(std::fs::File::open(path).map_err(|e| e.to_string())?);
    for _ in 1..start {
        if reader.skip_until(b'\n').map_err(|e| e.to_string())? == 0 {
            return Ok(String::new());
        }
    }
    let mut bytes = Vec::new();
    reader
        .take(4097)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.contains(&0) {
        return Err("二进制文件不支持预览".into());
    }
    let text = match std::str::from_utf8(&bytes) {
        Ok(text) => text,
        Err(error) if error.error_len().is_none() && bytes.len() == 4097 => {
            std::str::from_utf8(&bytes[..error.valid_up_to()]).unwrap()
        }
        Err(_) => return Err("文件不是 UTF-8 文本".into()),
    };
    Ok(text.split_inclusive('\n').take(lines).collect())
}
