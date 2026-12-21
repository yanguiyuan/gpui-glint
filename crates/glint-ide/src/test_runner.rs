//! Unit test discovery (Go `Test*`, Rust `#[test]`/`#[gpui::test]`), command builder,
//! and structured output parsers for the P2 Test Runner panel.

use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TestFramework {
    Go,
    Rust,
}

impl TestFramework {
    pub fn label(self) -> &'static str {
        match self {
            Self::Go => "Go Test",
            Self::Rust => "Cargo Test",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiscoveredTest {
    pub name: String,
    /// 1-based line number in source file.
    pub line: usize,
    pub framework: TestFramework,
}

/// Detect Go (`func TestXxx`) and Rust (`#[test]` / `#[tokio::test]` / `#[gpui::test]`) test functions.
pub fn discover_tests(path: &Path, source: &str) -> Vec<DiscoveredTest> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("");
    let mut out = Vec::new();
    match ext.as_str() {
        "go" if file_name.ends_with("_test.go") => {
            for (idx, line) in source.lines().enumerate() {
                let trimmed = line.trim_start();
                if let Some(rest) = trimmed.strip_prefix("func ")
                    && let Some((name, after)) = rest.split_once('(')
                {
                    let name = name.trim();
                    if (name.starts_with("Test") || name.starts_with("Benchmark"))
                        && !name.contains(' ')
                        && after.contains("testing.")
                    {
                        out.push(DiscoveredTest {
                            name: name.to_owned(),
                            line: idx + 1,
                            framework: TestFramework::Go,
                        });
                    }
                }
            }
        }
        "rs" => {
            let mut pending_test_attr = false;
            for (idx, line) in source.lines().enumerate() {
                let trimmed = line.trim();
                if trimmed.is_empty() || trimmed.starts_with("//") {
                    continue;
                }
                if trimmed.starts_with("#[") {
                    if trimmed.contains("test")
                        && !trimmed.starts_with("#[cfg(")
                        && !trimmed.starts_with("#[allow(")
                    {
                        pending_test_attr = true;
                    }
                    continue;
                }
                if pending_test_attr {
                    let rest = trimmed
                        .strip_prefix("pub(crate) ")
                        .or_else(|| trimmed.strip_prefix("pub "))
                        .unwrap_or(trimmed);
                    let rest = rest.strip_prefix("async ").unwrap_or(rest);
                    if let Some(after) = rest.strip_prefix("fn ") {
                        let name: String = after
                            .chars()
                            .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
                            .collect();
                        if !name.is_empty() {
                            out.push(DiscoveredTest {
                                name,
                                line: idx + 1,
                                framework: TestFramework::Rust,
                            });
                        }
                    }
                    pending_test_attr = false;
                }
            }
        }
        _ => {}
    }
    out
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TestCaseStatus {
    Passed,
    Failed,
    Skipped,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TestCaseResult {
    pub name: String,
    pub status: TestCaseStatus,
    pub duration_ms: Option<u64>,
    pub file: Option<String>,
    pub line: Option<usize>,
    pub output: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TestRunSummary {
    pub passed: usize,
    pub failed: usize,
    pub skipped: usize,
    pub cases: Vec<TestCaseResult>,
    pub raw_output: String,
}

impl TestRunSummary {
    pub fn failed_names(&self) -> Vec<String> {
        self.cases
            .iter()
            .filter(|c| c.status == TestCaseStatus::Failed)
            .map(|c| c.name.clone())
            .collect()
    }
}

fn parse_seconds_ms(text: &str) -> Option<u64> {
    let trimmed = text.trim().trim_start_matches('(').trim_end_matches(')');
    let secs_str = trimmed.strip_suffix('s')?;
    let secs: f64 = secs_str.parse().ok()?;
    Some((secs * 1000.0).round() as u64)
}

fn extract_file_line(text: &str, ext: &str) -> Option<(String, usize)> {
    for token in text.split_whitespace() {
        let cleaned = token.trim_matches(|c: char| matches!(c, '(' | ')' | ',' | '\'' | '"'));
        let parts: Vec<&str> = cleaned.split(':').collect();
        if parts.len() >= 2 {
            // Handle Windows paths like C:\foo\bar.rs:42
            for i in 0..parts.len() - 1 {
                if parts[i].ends_with(ext)
                    && let Ok(line) = parts[i + 1].parse::<usize>()
                {
                    let file = parts[..=i].join(":");
                    return Some((file, line));
                }
            }
        }
    }
    None
}

/// Parse verbose `go test -v` output into structured test cases.
pub fn parse_go_test_output(output: &str) -> TestRunSummary {
    let mut summary = TestRunSummary {
        raw_output: output.to_owned(),
        ..Default::default()
    };
    let mut current_buf = String::new();
    let mut current_loc: Option<(String, usize)> = None;
    for line in output.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("=== RUN") {
            current_buf.clear();
            current_loc = None;
            continue;
        }
        if let Some(rest) = trimmed
            .strip_prefix("--- PASS: ")
            .or_else(|| trimmed.strip_prefix("--- FAIL: "))
            .or_else(|| trimmed.strip_prefix("--- SKIP: "))
        {
            let status = if trimmed.starts_with("--- PASS:") {
                summary.passed += 1;
                TestCaseStatus::Passed
            } else if trimmed.starts_with("--- FAIL:") {
                summary.failed += 1;
                TestCaseStatus::Failed
            } else {
                summary.skipped += 1;
                TestCaseStatus::Skipped
            };
            let mut parts = rest.split_whitespace();
            let name = parts.next().unwrap_or("unknown").to_owned();
            let duration_ms = parts.next().and_then(parse_seconds_ms);
            let (file, line_no) = current_loc.take().map_or((None, None), |(f, l)| (Some(f), Some(l)));
            summary.cases.push(TestCaseResult {
                name,
                status,
                duration_ms,
                file,
                line: line_no,
                output: current_buf.trim().to_owned(),
            });
            current_buf.clear();
        } else {
            if current_loc.is_none() {
                current_loc = extract_file_line(trimmed, ".go");
            }
            if !trimmed.is_empty() {
                if !current_buf.is_empty() {
                    current_buf.push('\n');
                }
                current_buf.push_str(trimmed);
            }
        }
    }
    summary
}

/// Parse `cargo test` output into structured test cases.
pub fn parse_cargo_test_output(output: &str) -> TestRunSummary {
    let mut summary = TestRunSummary {
        raw_output: output.to_owned(),
        ..Default::default()
    };
    let mut panic_locs: std::collections::HashMap<String, (String, usize, String)> =
        std::collections::HashMap::new();
    let mut active_failure: Option<String> = None;
    for line in output.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("---- ")
            && let Some(name) = rest.strip_suffix(" stdout ----")
        {
            active_failure = Some(name.trim().to_owned());
            continue;
        }
        if let Some(ref name) = active_failure {
            if trimmed == "failures:" {
                active_failure = None;
                continue;
            }
            if let Some((file, line_no)) = extract_file_line(trimmed, ".rs") {
                panic_locs
                    .entry(name.clone())
                    .or_insert_with(|| (file, line_no, trimmed.to_owned()));
            }
        }
    }
    for line in output.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("test ")
            && let Some((name, result)) = rest.rsplit_once(" ... ")
        {
            let name = name.trim().to_owned();
            let result = result.trim();
            let status = if result.starts_with("ok") {
                summary.passed += 1;
                TestCaseStatus::Passed
            } else if result.starts_with("FAILED") {
                summary.failed += 1;
                TestCaseStatus::Failed
            } else if result.starts_with("ignored") {
                summary.skipped += 1;
                TestCaseStatus::Skipped
            } else {
                continue;
            };
            let (file, line_no, detail) = panic_locs
                .get(&name)
                .cloned()
                .map_or((None, None, String::new()), |(f, l, d)| (Some(f), Some(l), d));
            summary.cases.push(TestCaseResult {
                name,
                status,
                duration_ms: None,
                file,
                line: line_no,
                output: detail,
            });
        }
    }
    summary
}

/// Build the command `(program, args, working_dir)` to run tests for a file or specific test filter.
pub fn build_test_command(
    root: &Path,
    file_path: &Path,
    framework: TestFramework,
    filter: Option<&str>,
) -> (String, Vec<String>, PathBuf) {
    match framework {
        TestFramework::Go => {
            let dir = file_path
                .parent()
                .map(Path::to_path_buf)
                .unwrap_or_else(|| root.to_path_buf());
            let mut args = vec!["test".to_owned(), "-v".to_owned()];
            if let Some(name) = filter
                && !name.is_empty()
            {
                args.push("-run".to_owned());
                args.push(format!("^{name}$"));
            }
            args.push(".".to_owned());
            ("go".to_owned(), args, dir)
        }
        TestFramework::Rust => {
            // Find nearest Cargo.toml package name if inside a workspace crate.
            let mut pkg_name = None;
            let mut cursor = file_path.parent();
            while let Some(dir) = cursor {
                let manifest = dir.join("Cargo.toml");
                if manifest.is_file()
                    && let Ok(text) = std::fs::read_to_string(&manifest)
                {
                    for line in text.lines() {
                        if let Some(rest) = line.trim().strip_prefix("name")
                            && let Some(val) = rest.trim().strip_prefix('=')
                        {
                            let cleaned = val.trim().trim_matches('"');
                            if !cleaned.is_empty() {
                                pkg_name = Some(cleaned.to_owned());
                            }
                            break;
                        }
                    }
                    break;
                }
                if dir == root {
                    break;
                }
                cursor = dir.parent();
            }
            let mut args = vec!["test".to_owned()];
            if let Some(pkg) = pkg_name {
                args.push("-p".to_owned());
                args.push(pkg);
            }
            args.push("--lib".to_owned());
            if let Some(name) = filter
                && !name.is_empty()
            {
                args.push(name.to_owned());
            }
            args.push("--".to_owned());
            args.push("--nocapture".to_owned());
            ("cargo".to_owned(), args, root.to_path_buf())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn discovers_go_and_rust_tests() {
        let go_src = "package demo\nimport \"testing\"\nfunc helper() {}\nfunc TestAlpha(t *testing.T) {}\nfunc BenchmarkBeta(b *testing.B) {}\n";
        let go_tests = discover_tests(Path::new("demo_test.go"), go_src);
        assert_eq!(go_tests.len(), 2);
        assert_eq!(go_tests[0].name, "TestAlpha");
        assert_eq!(go_tests[0].line, 4);

        let rs_src = "#[test]\nfn parses_ok() {}\n#[gpui::test]\nasync fn renders_card() {}\n";
        let rs_tests = discover_tests(Path::new("lib.rs"), rs_src);
        assert_eq!(rs_tests.len(), 2);
        assert_eq!(rs_tests[0].name, "parses_ok");
        assert_eq!(rs_tests[1].name, "renders_card");
    }

    #[test]
    fn parses_go_and_cargo_test_outputs() {
        let go_out = "=== RUN   TestAlpha\n--- PASS: TestAlpha (0.01s)\n=== RUN   TestFail\n    demo_test.go:18: expected 2, got 3\n--- FAIL: TestFail (0.02s)\n";
        let go_summary = parse_go_test_output(go_out);
        assert_eq!(go_summary.passed, 1);
        assert_eq!(go_summary.failed, 1);
        assert_eq!(go_summary.cases[1].file.as_deref(), Some("demo_test.go"));
        assert_eq!(go_summary.cases[1].line, Some(18));

        let rs_out = "running 2 tests\ntest mod_a::works ... ok\ntest mod_a::breaks ... FAILED\n\n---- mod_a::breaks stdout ----\nthread 'mod_a::breaks' panicked at src/mod_a.rs:42:5:\nassertion failed\n";
        let rs_summary = parse_cargo_test_output(rs_out);
        assert_eq!(rs_summary.passed, 1);
        assert_eq!(rs_summary.failed, 1);
        assert_eq!(rs_summary.cases[1].file.as_deref(), Some("src/mod_a.rs"));
        assert_eq!(rs_summary.cases[1].line, Some(42));
    }
}
