//! Pure L3 validity checker verifying whether a past [`ReviewReport`]'s findings
//! still match the current Git working tree / files (zero `gpui` dependency).

use crate::model::{ReviewReport, ReviewTarget};
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::process::Command;

/// Result of checking a [`ReviewReport`] against the current repository state.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ReportValidityOutcome {
    pub valid_finding_ids: HashSet<String>,
    pub stale_finding_ids: HashSet<String>,
    pub reason: Option<String>,
}

impl ReportValidityOutcome {
    pub fn is_all_valid(&self) -> bool {
        self.stale_finding_ids.is_empty()
    }

    pub fn is_all_stale(&self) -> bool {
        self.valid_finding_ids.is_empty() && !self.stale_finding_ids.is_empty()
    }
}

/// Infer [`ReviewTarget`] from a persisted report's `target_label`.
pub fn infer_target_from_label(label: &str) -> ReviewTarget {
    if label.contains("已暂存") {
        ReviewTarget::Staged
    } else if let Some(base) = label.strip_prefix("对比 ") {
        ReviewTarget::BranchDiff {
            base: base.trim().to_owned(),
        }
    } else {
        ReviewTarget::WorkingTree
    }
}

fn run_git_lines(repo_root: &Path, args: &[&str]) -> Option<Vec<String>> {
    let mut cmd = Command::new("git");
    cmd.args(args).current_dir(repo_root);
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let out = cmd.output().ok()?;
    if !out.status.success() {
        return None;
    }
    Some(
        String::from_utf8_lossy(&out.stdout)
            .lines()
            .map(|l| l.to_owned())
            .collect(),
    )
}

fn current_changed_files(repo_root: &Path, target: &ReviewTarget) -> Option<HashSet<String>> {
    match target {
        ReviewTarget::WorkingTree => {
            let lines = run_git_lines(repo_root, &["status", "--porcelain", "-uall"])?;
            let mut files = HashSet::new();
            for line in lines {
                if line.len() < 4 {
                    continue;
                }
                let raw = line[3..].trim();
                // Handle rename format: `old -> new`
                let path = raw.rsplit(" -> ").next().unwrap_or(raw).trim_matches('"');
                files.insert(path.replace('\\', "/"));
            }
            Some(files)
        }
        ReviewTarget::Staged => {
            let lines = run_git_lines(repo_root, &["diff", "--cached", "--name-only"])?;
            Some(
                lines
                    .into_iter()
                    .filter(|l| !l.trim().is_empty())
                    .map(|l| l.trim().trim_matches('"').replace('\\', "/"))
                    .collect(),
            )
        }
        ReviewTarget::BranchDiff { base } => {
            let range = format!("{base}...HEAD");
            let lines = run_git_lines(repo_root, &["diff", "--name-only", &range])?;
            Some(
                lines
                    .into_iter()
                    .filter(|l| !l.trim().is_empty())
                    .map(|l| l.trim().trim_matches('"').replace('\\', "/"))
                    .collect(),
            )
        }
    }
}

/// Verify each finding in `report` against the current repository state on disk
/// and in Git. Designed to run on a background thread.
pub fn check_report_validity(
    repo_root: &Path,
    report: &ReviewReport,
    target: &ReviewTarget,
) -> ReportValidityOutcome {
    if report.findings.is_empty() {
        return ReportValidityOutcome::default();
    }
    if !repo_root.is_dir() {
        return ReportValidityOutcome {
            valid_finding_ids: HashSet::new(),
            stale_finding_ids: report.findings.iter().map(|f| f.id.clone()).collect(),
            reason: Some("仓库目录不存在".to_owned()),
        };
    }

    let changed_files = current_changed_files(repo_root, target);
    let mut file_lines_cache: HashMap<String, Option<Vec<String>>> = HashMap::new();
    let mut valid_finding_ids = HashSet::new();
    let mut stale_finding_ids = HashSet::new();
    let mut missing_in_diff = 0usize;
    let mut modified_code = 0usize;
    let mut missing_file = 0usize;

    for finding in &report.findings {
        let rel = finding.file_path.replace('\\', "/");
        if let Some(changed) = &changed_files
            && !changed.contains(&rel)
        {
            stale_finding_ids.insert(finding.id.clone());
            missing_in_diff += 1;
            continue;
        }

        let lines_opt = file_lines_cache.entry(rel.clone()).or_insert_with(|| {
            let abs = repo_root.join(&rel);
            std::fs::read_to_string(&abs)
                .ok()
                .map(|content| content.lines().map(|l| l.to_owned()).collect())
        });

        let Some(lines) = lines_opt.as_ref() else {
            stale_finding_ids.insert(finding.id.clone());
            missing_file += 1;
            continue;
        };

        if finding.line == 0 || finding.line > lines.len() {
            stale_finding_ids.insert(finding.id.clone());
            modified_code += 1;
            continue;
        }

        if let Some(snippet) = finding
            .code_snippet
            .as_deref()
            .and_then(|s| s.lines().map(str::trim).find(|l| !l.is_empty()))
        {
            let start = finding.line.saturating_sub(4);
            let end = (finding.line + 3).min(lines.len());
            let found = lines[start..end]
                .iter()
                .any(|l| {
                    let trimmed = l.trim();
                    trimmed.contains(snippet) || snippet.contains(trimmed) && !trimmed.is_empty()
                });
            if !found {
                stale_finding_ids.insert(finding.id.clone());
                modified_code += 1;
                continue;
            }
        }

        valid_finding_ids.insert(finding.id.clone());
    }

    let reason = if stale_finding_ids.is_empty() {
        None
    } else if valid_finding_ids.is_empty() {
        if missing_in_diff >= stale_finding_ids.len() {
            Some("对应工作区变更已提交或还原，上次审查结果已失效".to_owned())
        } else if missing_file > 0 {
            Some("部分目标文件已删除或移动，上次审查结果已失效".to_owned())
        } else {
            Some("对应代码行已被修改，上次审查结果已失效".to_owned())
        }
    } else if modified_code > 0 || missing_in_diff > 0 {
        Some(format!(
            "{} / {} 处问题对应的代码已变更或已解决，建议重新审查",
            stale_finding_ids.len(),
            report.findings.len()
        ))
    } else {
        Some(format!(
            "{} 处问题已过期，建议重新审查",
            stale_finding_ids.len()
        ))
    };

    ReportValidityOutcome {
        valid_finding_ids,
        stale_finding_ids,
        reason,
    }
}
