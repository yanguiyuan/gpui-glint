//! Headless Code Review runner invoked by external workflow engines (such as
//! `glint-agent` via host composition-root injection), keeping `glint-agent`
//! free of any compile-time dependency on `glint-review`.

use crate::{ReviewFinding, ReviewReport, ReviewRule, ReviewTarget, Severity};
use std::collections::HashSet;
use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;
use uuid::Uuid;

pub type WorkflowLlmCompleteFn = Arc<
    dyn Fn(String, String) -> Pin<Box<dyn Future<Output = Result<String, String>> + Send>>
        + Send
        + Sync,
>;

pub struct WorkflowReviewRequest {
    pub repo_root: PathBuf,
    pub target: String,
    pub include_ai: bool,
    pub fail_on_error: bool,
    pub extra_focus: String,
    pub timeout_seconds: u64,
    pub stage_name: String,
    pub ai_model_label: Option<String>,
    pub ai_cache_identity: Option<(String, String)>,
    pub ai_unavailable_reason: Option<String>,
    pub ai_complete: Option<WorkflowLlmCompleteFn>,
}

fn parse_review_target(raw: &str) -> ReviewTarget {
    let trimmed = raw.trim();
    if trimmed.eq_ignore_ascii_case("staged") {
        ReviewTarget::Staged
    } else if let Some(base) = trimmed
        .strip_prefix("branch:")
        .or_else(|| trimmed.strip_prefix("diff:"))
    {
        let base = base.trim();
        ReviewTarget::BranchDiff {
            base: if base.is_empty() {
                "main".to_owned()
            } else {
                base.to_owned()
            },
        }
    } else if trimmed.eq_ignore_ascii_case("main") || trimmed.eq_ignore_ascii_case("master") {
        ReviewTarget::BranchDiff {
            base: trimmed.to_owned(),
        }
    } else {
        ReviewTarget::WorkingTree
    }
}

pub async fn run_workflow_review(req: WorkflowReviewRequest) -> Result<String, String> {
    if !req.repo_root.is_dir() {
        return Err(format!("项目目录不存在：{}", req.repo_root.display()));
    }
    let review_target = parse_review_target(&req.target);
    let target_label = review_target.label();
    let store = crate::rule_store::RuleStore::new(crate::rule_store::default_review_root());
    let fp = crate::fingerprint::resolve_repo_fingerprint(&req.repo_root);
    let binding = store.load_binding(&fp).unwrap_or_default();
    let rules = store.resolve_rules(&fp, &binding, &[]);
    let filter_mode = binding.rules.diff_filter_mode;
    let extra_ignores = binding.ignore.paths.clone();
    let read_agent_docs = binding.rules.read_repo_agent_docs;
    let db_path = store.db_path();
    let repo_key = fp.key.clone();

    let files = tokio::task::spawn_blocking({
        let root = req.repo_root.clone();
        let target = review_target.clone();
        move || crate::diff_collector::collect_diffs(&root, &target, &extra_ignores)
    })
    .await
    .map_err(|e| format!("代码审查 diff 采集线程异常：{e}"))??;

    let scanned_files = files.len();
    let suppressed: HashSet<String> = crate::storage::ReviewStorage::open(&db_path)
        .map(|db| db.suppressed_fingerprints(&repo_key))
        .unwrap_or_default();

    let mut applied_pattern = 0usize;
    let mut applied_ast = 0usize;
    let mut applied_ai = 0usize;
    let mut findings = Vec::new();
    let mut all_ast_rules = Vec::new();
    let mut seen_ast_ids = HashSet::new();
    let mut ai_jobs: Vec<(crate::diff_collector::FileDiffContext, Vec<ReviewRule>)> = Vec::new();

    let compiled_rules = crate::engine::CompiledRuleSet::new(&rules);
    for file in &files {
        let dispatched = compiled_rules.dispatch_for_file(file);
        applied_pattern = applied_pattern.max(dispatched.pattern_rules.len());
        if !dispatched.pattern_rules.is_empty() {
            findings.extend(compiled_rules.run_pattern_rules(
                file,
                &dispatched.pattern_rules,
                filter_mode,
            ));
        }
        for r in dispatched.ast_rules {
            if seen_ast_ids.insert(r.id.clone()) {
                all_ast_rules.push(r.clone());
            }
        }
        if !dispatched.ai_rules.is_empty() {
            applied_ai = applied_ai.max(dispatched.ai_rules.len());
            ai_jobs.push((
                file.clone(),
                dispatched.ai_rules.into_iter().cloned().collect(),
            ));
        }
    }

    let ast_notice = if !all_ast_rules.is_empty() {
        applied_ast = all_ast_rules.len();
        let ast_root = req.repo_root.clone();
        let ast_files = files.clone();
        let ast_rules_owned = all_ast_rules;
        let (ast_findings, notice) = tokio::task::spawn_blocking(move || {
            let refs: Vec<&ReviewRule> = ast_rules_owned.iter().collect();
            crate::ast_engine::run_ast_grep_rules(&ast_root, &ast_files, &refs, filter_mode)
        })
        .await
        .map_err(|e| format!("AST 审查线程异常：{e}"))?;
        findings.extend(ast_findings);
        notice
    } else {
        None
    };

    let mut ai_model_used = None;
    let mut ai_error = None;
    if req.include_ai && !ai_jobs.is_empty() {
        if let Some(reason) = req.ai_unavailable_reason {
            ai_error = Some(reason);
        } else if let Some(ai_complete) = req.ai_complete {
            let mut extra_guidelines = if read_agent_docs {
                std::fs::read_to_string(req.repo_root.join("AGENTS.md"))
                    .or_else(|_| std::fs::read_to_string(req.repo_root.join("CLAUDE.md")))
                    .ok()
            } else {
                None
            };
            if !req.extra_focus.trim().is_empty() {
                let mut merged = extra_guidelines.unwrap_or_default();
                if !merged.is_empty() {
                    merged.push_str("\n\n");
                }
                merged.push_str("工作流额外关注点：\n");
                merged.push_str(req.extra_focus.trim());
                extra_guidelines = Some(merged);
            }

            let model_label = req
                .ai_model_label
                .clone()
                .unwrap_or_else(|| "default".to_owned());
            ai_model_used = Some(model_label.clone());
            let per_file_timeout = Duration::from_secs((req.timeout_seconds / 2).clamp(30, 120));
            let (model_cache_key, thinking_cache_key) = req
                .ai_cache_identity
                .unwrap_or_else(|| (model_label.clone(), "default".to_owned()));

            let storage = crate::storage::ReviewStorage::open(&db_path).ok();
            let mut uncached = Vec::new();
            for (file, file_rules) in ai_jobs {
                let rule_refs: Vec<&ReviewRule> = file_rules.iter().collect();
                let (sys_prompt, user_prompt) = crate::engine::build_ai_review_prompt(
                    &file,
                    &rule_refs,
                    extra_guidelines.as_deref(),
                );
                let cache_key = crate::engine::ai_hunk_cache_key(
                    &repo_key,
                    &file,
                    filter_mode,
                    &sys_prompt,
                    &user_prompt,
                    Some(&model_cache_key),
                    Some(&thinking_cache_key),
                );
                if let Some((cached_model, cached_items)) = storage
                    .as_ref()
                    .and_then(|db| db.get_ai_hunk_cache(&cache_key))
                {
                    ai_model_used = Some(cached_model);
                    findings.extend(cached_items);
                } else {
                    uncached.push((file, file_rules, sys_prompt, user_prompt, cache_key));
                }
            }
            drop(storage);

            if !uncached.is_empty() {
                let sem = Arc::new(tokio::sync::Semaphore::new(4));
                let mut set = tokio::task::JoinSet::new();
                for (file, file_rules, sys_prompt, user_prompt, cache_key) in uncached {
                    let sem = sem.clone();
                    let ai_complete = ai_complete.clone();
                    let stage_name = req.stage_name.clone();
                    let model_label = model_label.clone();
                    set.spawn(async move {
                        let _permit = sem
                            .acquire_owned()
                            .await
                            .map_err(|_| "并行调度信号量已关闭".to_owned())?;
                        let text = tokio::time::timeout(
                            per_file_timeout,
                            ai_complete(sys_prompt, user_prompt),
                        )
                        .await
                        .map_err(|_| {
                            format!(
                                "AI 审查阶段 `{stage_name}` 文件 `{}` 超时",
                                file.rel_path
                            )
                        })??;
                        let rule_refs: Vec<&ReviewRule> = file_rules.iter().collect();
                        let verified = crate::engine::parse_and_verify_ai_findings(
                            &text,
                            &file,
                            &rule_refs,
                            filter_mode,
                        );
                        Ok::<_, String>((file.rel_path, cache_key, model_label, verified))
                    });
                }

                let cache_db = crate::storage::ReviewStorage::open(&db_path).ok();
                while let Some(joined) = set.join_next().await {
                    match joined {
                        Ok(Ok((rel_path, cache_key, model_used, verified))) => {
                            if let Some(db) = cache_db.as_ref() {
                                let _ = db.put_ai_hunk_cache(
                                    &cache_key,
                                    &repo_key,
                                    &rel_path,
                                    &model_used,
                                    &verified,
                                );
                            }
                            findings.extend(verified);
                        }
                        Ok(Err(err)) => {
                            ai_error = Some(err);
                            set.abort_all();
                            break;
                        }
                        Err(err) => {
                            ai_error = Some(format!("AI 并行审查任务异常：{err}"));
                            set.abort_all();
                            break;
                        }
                    }
                }
            }
        }
    }

    findings.retain(|f| !suppressed.contains(&f.fingerprint));
    findings.sort_by(|a, b| {
        a.severity
            .cmp(&b.severity)
            .then_with(|| a.file_path.cmp(&b.file_path))
            .then_with(|| a.line.cmp(&b.line))
    });

    let report = ReviewReport {
        run_id: Uuid::new_v4().to_string(),
        repo_key,
        target_label: format!("{target_label} · Workflow"),
        scanned_files,
        applied_pattern_rules: applied_pattern,
        applied_ast_rules: applied_ast,
        applied_ai_rules: if req.include_ai { applied_ai } else { 0 },
        findings,
        ai_model_used,
        ai_error: ai_error.clone(),
        ast_notice,
        created_at: chrono::Utc::now().to_rfc3339(),
    };

    if let Ok(db) = crate::storage::ReviewStorage::open(&db_path) {
        let _ = db.record_report(&report);
    }

    let finding_refs: Vec<&ReviewFinding> = report.findings.iter().collect();
    let mut output = crate::model::format_findings_markdown(
        Some(&fp.display_name),
        &report.target_label,
        &finding_refs,
    );
    if let Some(err) = &ai_error {
        output.push_str(&format!("\n> 注意：AI 语义审查提示：{err}\n"));
    }

    let err_count = report.count_by_severity(Severity::Error);
    if req.fail_on_error && err_count > 0 {
        return Err(format!(
            "代码审查发现 {err_count} 处 Error 级问题，已触发质量门禁阻断：\n\n{output}"
        ));
    }

    Ok(output)
}
