//! Registry and execution engine for declarative and script-based text transform (map) plugins.

use std::io::Write;
use std::process::{Command, Stdio};
use std::sync::{OnceLock, RwLock};

use regex::Regex;

fn default_replace_all() -> bool {
    true
}

/// One regex replacement step in a text transform pipeline.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TextTransformRule {
    pub pattern: String,
    pub replacement: String,
    #[serde(default = "default_replace_all")]
    pub replace_all: bool,
}

/// Declarative or command-backed text transform contributed by a plugin.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TextTransformSpec {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub description: String,
    /// Optional single-step regex pattern (shorthand for one rule).
    #[serde(default)]
    pub pattern: Option<String>,
    /// Optional single-step replacement template.
    #[serde(default)]
    pub replacement: Option<String>,
    /// Optional sequential regex rules applied in order.
    #[serde(default)]
    pub rules: Vec<TextTransformRule>,
    /// Optional external command (reads input from stdin, writes formatted output to stdout).
    #[serde(default)]
    pub command: Vec<String>,
    /// Trim leading/trailing whitespace after transformation.
    #[serde(default)]
    pub trim: bool,
    /// Optional guard regex: if set, this transform only appears/applies when input matches.
    #[serde(default)]
    pub match_pattern: Option<String>,
}

/// Lightweight menu descriptor for a registered text transform.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextTransformInfo {
    pub id: String,
    pub title: String,
    pub description: String,
}

struct CompiledRule {
    regex: Regex,
    replacement: String,
    replace_all: bool,
}

struct CompiledTransform {
    spec: TextTransformSpec,
    guard: Option<Regex>,
    rules: Vec<CompiledRule>,
}

impl CompiledTransform {
    fn compile(spec: TextTransformSpec) -> Result<Self, String> {
        let guard = match &spec.match_pattern {
            Some(pattern) if !pattern.is_empty() => {
                Some(Regex::new(pattern).map_err(|e| format!("Invalid match_pattern: {e}"))?)
            }
            _ => None,
        };
        let mut rules = Vec::new();
        if let (Some(pattern), Some(replacement)) = (&spec.pattern, &spec.replacement) {
            let regex = Regex::new(pattern).map_err(|e| format!("Invalid pattern: {e}"))?;
            rules.push(CompiledRule {
                regex,
                replacement: replacement.clone(),
                replace_all: false,
            });
        }
        for rule in &spec.rules {
            let regex = Regex::new(&rule.pattern).map_err(|e| format!("Invalid rule pattern: {e}"))?;
            rules.push(CompiledRule {
                regex,
                replacement: rule.replacement.clone(),
                replace_all: rule.replace_all,
            });
        }
        if rules.is_empty() && spec.command.is_empty() {
            return Err("Text transform must specify pattern/replacement, rules, or command".into());
        }
        Ok(Self { spec, guard, rules })
    }

    fn matches(&self, input: &str) -> bool {
        self.guard
            .as_ref()
            .is_none_or(|regex| regex.is_match(input))
    }

    fn run(&self, input: &str) -> Result<String, String> {
        if !self.matches(input) {
            return Ok(input.to_owned());
        }
        let mut current = input.to_owned();
        for rule in &self.rules {
            current = if rule.replace_all {
                rule.regex
                    .replace_all(&current, rule.replacement.as_str())
                    .into_owned()
            } else {
                rule.regex
                    .replace(&current, rule.replacement.as_str())
                    .into_owned()
            };
        }
        if let Some((program, args)) = self.spec.command.split_first() {
            current = run_command_transform(program, args, &current)?;
        }
        if self.spec.trim {
            current = current.trim().to_owned();
        }
        Ok(current)
    }
}

fn run_command_transform(program: &str, args: &[String], input: &str) -> Result<String, String> {
    let mut cmd = Command::new(program);
    cmd.args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("Failed to launch text transform command `{program}`: {e}"))?;
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(input.as_bytes());
    }
    let output = child
        .wait_with_output()
        .map_err(|e| format!("Text transform command failed: {e}"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!(
            "Text transform exited with {}: {}",
            output.status,
            stderr.trim()
        ));
    }
    String::from_utf8(output.stdout)
        .map_err(|e| format!("Text transform output is not valid UTF-8: {e}"))
}

fn registry() -> &'static RwLock<Vec<CompiledTransform>> {
    static REGISTRY: OnceLock<RwLock<Vec<CompiledTransform>>> = OnceLock::new();
    REGISTRY.get_or_init(|| RwLock::new(Vec::new()))
}

/// Validate a [`TextTransformSpec`] without mutating the global registry.
pub fn validate(spec: &TextTransformSpec) -> Result<(), String> {
    if spec.id.trim().is_empty() || spec.title.trim().is_empty() {
        return Err("Text transform requires non-empty id and title".into());
    }
    CompiledTransform::compile(spec.clone()).map(|_| ())
}

/// Replace all registered plugin text transforms.
pub fn set_plugin_transforms(specs: &[TextTransformSpec]) {
    let compiled: Vec<CompiledTransform> = specs
        .iter()
        .cloned()
        .filter_map(|spec| CompiledTransform::compile(spec).ok())
        .collect();
    if let Ok(mut guard) = registry().write() {
        *guard = compiled;
    }
}

/// Return all registered transforms whose optional `match_pattern` matches `input`.
pub fn list_for_text(input: &str) -> Vec<TextTransformInfo> {
    let Ok(guard) = registry().read() else {
        return Vec::new();
    };
    guard
        .iter()
        .filter(|entry| entry.matches(input))
        .map(|entry| TextTransformInfo {
            id: entry.spec.id.clone(),
            title: entry.spec.title.clone(),
            description: entry.spec.description.clone(),
        })
        .collect()
}

/// Apply a registered transform by ID to `input`.
pub fn apply(id: &str, input: &str) -> Result<String, String> {
    let Ok(guard) = registry().read() else {
        return Err("Text transform registry unavailable".into());
    };
    let Some(entry) = guard.iter().find(|entry| entry.spec.id == id) else {
        return Err(format!("Text transform not found: {id}"));
    };
    entry.run(input)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_text_with_multi_step_rules_and_guard() {
        let spec = TextTransformSpec {
            id: "demo:ticket".into(),
            title: "Format as Commit".into(),
            description: String::new(),
            pattern: None,
            replacement: None,
            rules: vec![
                TextTransformRule {
                    pattern: r"(?s)^\s*\[(\d+)\]\s+(.+?)(?:\s+https?://\S+)?\s*$".into(),
                    replacement: "feat: $2 (ref #$1)".into(),
                    replace_all: false,
                },
                TextTransformRule {
                    pattern: r"[\r\n]+".into(),
                    replacement: " ".into(),
                    replace_all: true,
                },
                TextTransformRule {
                    pattern: r"\s{2,}".into(),
                    replacement: " ".into(),
                    replace_all: true,
                },
            ],
            command: Vec::new(),
            trim: true,
            match_pattern: Some(r"(?s)^\s*\[\d+\]\s+\S+".into()),
        };
        let compiled = CompiledTransform::compile(spec).unwrap();
        let input = "[42]  add  search\nfilter\nhttps://example.com/items/42";
        assert!(compiled.matches(input));
        assert_eq!(
            compiled.run(input).unwrap(),
            "feat: add search filter (ref #42)"
        );
        assert!(!compiled.matches("plain commit message"));
    }

    #[test]
    fn formats_date_with_single_pattern_shorthand() {
        let spec = TextTransformSpec {
            id: "date:iso".into(),
            title: "日期 -> YYYY-MM-DD".into(),
            description: String::new(),
            pattern: Some(r"^\s*(\d{4})[/.](\d{1,2})[/.](\d{1,2})\s*$".into()),
            replacement: Some("$1-$2-$3".into()),
            rules: Vec::new(),
            command: Vec::new(),
            trim: true,
            match_pattern: None,
        };
        let compiled = CompiledTransform::compile(spec).unwrap();
        assert_eq!(compiled.run("2026/12/21").unwrap(), "2026-12-21");
    }
}
