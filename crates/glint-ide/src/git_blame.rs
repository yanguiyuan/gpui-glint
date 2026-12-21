//! Inline Git Blame (`git blame --line-porcelain`) parser and formatter.

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlameLine {
    pub commit: String,
    pub short_commit: String,
    pub author: String,
    pub timestamp: i64,
    pub summary: String,
}

impl BlameLine {
    pub fn is_uncommitted(&self) -> bool {
        self.commit.bytes().all(|b| b == b'0')
    }
}

/// Parse `git blame --line-porcelain` output into one `BlameLine` per source line.
pub fn parse_blame_porcelain(output: &str) -> Vec<BlameLine> {
    let mut lines = Vec::new();
    let mut commit = String::new();
    let mut author = String::new();
    let mut timestamp = 0i64;
    let mut summary = String::new();

    for raw in output.lines() {
        if raw.starts_with('\t') {
            let short_commit = if commit.len() >= 7 {
                commit[..7].to_owned()
            } else {
                commit.clone()
            };
            lines.push(BlameLine {
                commit: commit.clone(),
                short_commit,
                author: author.clone(),
                timestamp,
                summary: summary.clone(),
            });
            continue;
        }
        if let Some(val) = raw.strip_prefix("author ") {
            author = val.trim().to_owned();
        } else if let Some(val) = raw.strip_prefix("author-time ") {
            timestamp = val.trim().parse::<i64>().unwrap_or(0);
        } else if let Some(val) = raw.strip_prefix("summary ") {
            summary = val.trim().to_owned();
        } else {
            let mut parts = raw.split_whitespace();
            if let Some(hash) = parts.next()
                && hash.len() == 40
                && hash.bytes().all(|b| b.is_ascii_hexdigit())
            {
                commit = hash.to_owned();
            }
        }
    }
    lines
}

/// Format a concise inline blame note for `CodeCard::set_line_annotations`.
pub fn format_blame_annotation(line: &BlameLine) -> String {
    if line.is_uncommitted() {
        return "未提交修改".to_owned();
    }
    let summary = if line.summary.chars().count() > 48 {
        let truncated: String = line.summary.chars().take(47).collect();
        format!("{truncated}…")
    } else {
        line.summary.clone()
    };
    format!("{} · {} · {}", line.short_commit, line.author, summary)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_git_blame_line_porcelain() {
        let sample = "\
0123456789abcdef0123456789abcdef01234567 1 1 1
author Alice
author-time 1700000000
summary feat: add parser
filename src/main.rs
\tfn main() {}
0000000000000000000000000000000000000000 2 2 1
author Not Committed Yet
author-time 1700000100
summary Version of src/main.rs from worktree
filename src/main.rs
\t// draft
";
        let parsed = parse_blame_porcelain(sample);
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].short_commit, "0123456");
        assert_eq!(parsed[0].author, "Alice");
        assert_eq!(
            format_blame_annotation(&parsed[0]),
            "0123456 · Alice · feat: add parser"
        );
        assert!(parsed[1].is_uncommitted());
        assert_eq!(format_blame_annotation(&parsed[1]), "未提交修改");
    }
}
