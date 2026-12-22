//! Disk and SSH text search engine decoupled from `glint-agent`.
pub use crate::search_types::{TextMatch, TextSearchOutput};
use crate::ssh_project;
use gpui::Task;
use std::{
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::Duration,
};

pub struct Job {
    pub _task: Task<()>,
    pub cancelled: Arc<AtomicBool>,
}
impl Drop for Job {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SearchOptions {
    pub case_sensitive: bool,
    pub whole_word: bool,
    pub regex: bool,
}

fn is_word_char(ch: char) -> bool {
    ch.is_alphanumeric() || ch == '_'
}

fn is_word_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}

fn find_match_range_ascii(
    excerpt: &[u8],
    query: &[u8],
    options: SearchOptions,
) -> Option<std::ops::Range<usize>> {
    if query.is_empty() || query.len() > excerpt.len() {
        return None;
    }
    for start in 0..=excerpt.len() - query.len() {
        let end = start + query.len();
        let matched = if options.case_sensitive {
            &excerpt[start..end] == query
        } else {
            excerpt[start..end].eq_ignore_ascii_case(query)
        };
        if !matched {
            continue;
        }
        if options.whole_word {
            let left_ok = start == 0 || !is_word_byte(excerpt[start - 1]);
            let right_ok = end == excerpt.len() || !is_word_byte(excerpt[end]);
            if !left_ok || !right_ok {
                continue;
            }
        }
        return Some(start..end);
    }
    None
}

pub fn find_match_range(
    excerpt: &str,
    query: &str,
    options: SearchOptions,
) -> Option<std::ops::Range<usize>> {
    if query.is_empty() || options.regex {
        return None;
    }
    if query.is_ascii() && excerpt.is_ascii() {
        return find_match_range_ascii(excerpt.as_bytes(), query.as_bytes(), options);
    }
    for (start, _) in excerpt.char_indices() {
        let rest = &excerpt[start..];
        let end = if options.case_sensitive {
            if rest.starts_with(query) {
                Some(start + query.len())
            } else {
                None
            }
        } else {
            let mut rest_chars = rest.char_indices();
            let mut query_chars = query.chars();
            let mut matched = true;
            let mut consumed = 0usize;
            for q in &mut query_chars {
                let mut ok = false;
                if let Some((offset, ch)) = rest_chars.next() {
                    let q_lower = q.to_lowercase();
                    let ch_lower = ch.to_lowercase();
                    if q_lower.eq(ch_lower) {
                        consumed = offset + ch.len_utf8();
                        ok = true;
                    }
                }
                if !ok {
                    matched = false;
                    break;
                }
            }
            matched.then_some(start + consumed)
        };
        if let Some(end) = end {
            if options.whole_word {
                let left_ok = excerpt[..start]
                    .chars()
                    .next_back()
                    .is_none_or(|c| !is_word_char(c));
                let right_ok = excerpt[end..]
                    .chars()
                    .next()
                    .is_none_or(|c| !is_word_char(c));
                if !left_ok || !right_ok {
                    continue;
                }
            }
            return Some(start..end);
        }
    }
    None
}

pub fn search_text(
    root: &std::path::Path,
    query: &str,
    options: SearchOptions,
    limit: usize,
    cancel: &AtomicBool,
) -> Result<TextSearchOutput, String> {
    if ssh_project::is_remote(root) {
        return Err("SSH 项目搜索暂不可用，请选择本地项目".into());
    }
    if query.is_empty() || limit == 0 || cancel.load(Ordering::Relaxed) {
        return Ok(TextSearchOutput::default());
    }
    let matcher = grep_regex::RegexMatcherBuilder::new()
        .case_insensitive(!options.case_sensitive)
        .word(options.whole_word)
        .fixed_strings(!options.regex)
        .build(query)
        .map_err(|e| e.to_string())?;
    let matches = Mutex::new(Vec::<TextMatch>::new());
    let found_count = AtomicUsize::new(0);
    let truncated = AtomicBool::new(false);
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get().clamp(2, 6));
    let mut walker = ignore::WalkBuilder::new(root);
    walker
        .hidden(false)
        .follow_links(false)
        .require_git(false)
        .threads(threads)
        .filter_entry(|entry| {
            entry.depth() == 0
                || !matches!(
                    entry.file_name().to_str(),
                    Some(".git" | "target" | "node_modules" | ".venv" | ".cache")
                )
        });
    walker.build_parallel().run(|| {
        let matches = &matches;
        let found_count = &found_count;
        let matcher = &matcher;
        let truncated = &truncated;
        Box::new(move |entry| {
            if cancel.load(Ordering::Relaxed) || found_count.load(Ordering::Relaxed) >= limit {
                return ignore::WalkState::Quit;
            }
            let Ok(entry) = entry else {
                return ignore::WalkState::Continue;
            };
            if !entry.file_type().is_some_and(|kind| kind.is_file())
                || entry.metadata().map_or(true, |m| m.len() > 2 * 1024 * 1024)
            {
                return ignore::WalkState::Continue;
            }
            let relative = entry
                .path()
                .strip_prefix(root)
                .unwrap_or(entry.path())
                .to_string_lossy()
                .into_owned();
            let mut local_matches = Vec::new();
            let mut searcher = grep_searcher::SearcherBuilder::new()
                .line_number(true)
                .binary_detection(grep_searcher::BinaryDetection::quit(b'\0'))
                .build();
            let _ = searcher.search_path(
                matcher,
                entry.path(),
                grep_searcher::sinks::UTF8(|line_number, line| {
                    if cancel.load(Ordering::Relaxed) {
                        return Ok(false);
                    }
                    if found_count.load(Ordering::Relaxed) + local_matches.len() >= limit {
                        truncated.store(true, Ordering::Relaxed);
                        return Ok(false);
                    }
                    let excerpt: String = line.trim().chars().take(180).collect();
                    let match_range = find_match_range(&excerpt, query, options);
                    local_matches.push(TextMatch {
                        path: relative.clone(),
                        line: line_number as usize,
                        excerpt,
                        match_range,
                    });
                    if found_count.load(Ordering::Relaxed) + local_matches.len() >= limit {
                        truncated.store(true, Ordering::Relaxed);
                        Ok(false)
                    } else {
                        Ok(true)
                    }
                }),
            );
            if !local_matches.is_empty() {
                let mut guard = matches.lock().unwrap();
                let remaining = limit.saturating_sub(guard.len());
                if remaining == 0 {
                    truncated.store(true, Ordering::Relaxed);
                    return ignore::WalkState::Quit;
                }
                if local_matches.len() > remaining {
                    local_matches.truncate(remaining);
                    truncated.store(true, Ordering::Relaxed);
                }
                guard.extend(local_matches);
                found_count.store(guard.len(), Ordering::Relaxed);
            }
            ignore::WalkState::Continue
        })
    });
    let mut matches = matches.into_inner().unwrap();
    matches.sort_by(|a, b| a.path.cmp(&b.path).then(a.line.cmp(&b.line)));
    Ok(TextSearchOutput {
        matches,
        truncated: truncated.load(Ordering::Relaxed),
    })
}

pub async fn search_text_remote(
    root: PathBuf,
    query: String,
    options: SearchOptions,
    limit: usize,
) -> Result<TextSearchOutput, String> {
    use tokio::io::AsyncReadExt;
    tokio::time::timeout(Duration::from_secs(8), async move {
        if query.is_empty() || limit == 0 {
            return Ok(TextSearchOutput::default());
        }
        let remote = ssh_project::Remote::from_path(&root)?;
        let mut args = vec![
            "--json".to_owned(),
            if options.case_sensitive {
                "--case-sensitive"
            } else {
                "--ignore-case"
            }
            .to_owned(),
            "--hidden".to_owned(),
            "--max-filesize".to_owned(),
            "2M".to_owned(),
            "--glob".to_owned(),
            "!.git".to_owned(),
            "--glob".to_owned(),
            "!target".to_owned(),
            "--glob".to_owned(),
            "!node_modules".to_owned(),
        ];
        if options.whole_word {
            args.push("--word-regexp".to_owned());
        }
        if !options.regex {
            args.push("--fixed-strings".to_owned());
        }
        args.push("--".to_owned());
        args.push(query.clone());
        args.push(".".to_owned());
        let mut command = remote.managed_run("rg", &args);
        command
            .stdin(std::process::Stdio::piped())
            .kill_on_drop(true)
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null());
        let mut child = command.spawn().map_err(|e| e.to_string())?;
        let mut bytes = Vec::new();
        child
            .stdout
            .take()
            .unwrap()
            .take(512 * 1024)
            .read_to_end(&mut bytes)
            .await
            .map_err(|e| e.to_string())?;
        let capped = bytes.len() >= 512 * 1024;
        if capped {
            let _ = child.kill().await;
        }
        let status = child.wait().await.map_err(|e| e.to_string())?;
        if !capped && !status.success() && status.code() != Some(1) {
            return Err("远程文本搜索失败，请确认远端已安装 rg 且项目可读".into());
        }
        let mut matches = Vec::new();
        let mut truncated = capped;
        for line in bytes.split(|byte| *byte == b'\n') {
            let Ok(value) = serde_json::from_slice::<serde_json::Value>(line) else {
                continue;
            };
            if value["type"] != "match" {
                continue;
            }
            let Some(path) = value["data"]["path"]["text"].as_str() else {
                continue;
            };
            let line = value["data"]["line_number"].as_u64().unwrap_or(1) as usize;
            let excerpt: String = value["data"]["lines"]["text"]
                .as_str()
                .unwrap_or("")
                .trim()
                .chars()
                .take(180)
                .collect();
            let match_range = find_match_range(&excerpt, &query, options);
            matches.push(TextMatch {
                path: path.to_owned(),
                line,
                excerpt,
                match_range,
            });
            if matches.len() >= limit {
                truncated = true;
                break;
            }
        }
        matches.sort_by(|a, b| a.path.cmp(&b.path).then(a.line.cmp(&b.line)));
        Ok(TextSearchOutput { matches, truncated })
    })
    .await
    .map_err(|_| "远程项目搜索超时，请缩小搜索范围".to_owned())?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_text_supports_case_whole_word_regex_and_match_ranges() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("sample.rs"),
            "let processState = 1;\nlet ProcessState = 2;\nlet subProcessStateExtra = 3;\n",
        )
        .unwrap();
        let cancel = AtomicBool::new(false);

        let ins = search_text(
            dir.path(),
            "ProcessState",
            SearchOptions::default(),
            100,
            &cancel,
        )
        .unwrap();
        assert_eq!(ins.matches.len(), 3);
        let first = &ins.matches[0];
        let range = first.match_range.clone().unwrap();
        assert_eq!(&first.excerpt[range], "processState");

        let sensitive = search_text(
            dir.path(),
            "ProcessState",
            SearchOptions {
                case_sensitive: true,
                whole_word: true,
                regex: false,
            },
            100,
            &cancel,
        )
        .unwrap();
        assert_eq!(sensitive.matches.len(), 1);
        assert_eq!(sensitive.matches[0].line, 2);

        let regex = search_text(
            dir.path(),
            r"Process\w+Extra",
            SearchOptions {
                case_sensitive: false,
                whole_word: false,
                regex: true,
            },
            100,
            &cancel,
        )
        .unwrap();
        assert_eq!(regex.matches.len(), 1);
        assert_eq!(regex.matches[0].line, 3);
    }
}
