//! L2 Feature View for `glint-review`: standalone GPUI workspace with
//! findings triage, zero-intrusion rule management, and inline rule creation.

mod render;

use crate::ast_engine;
use crate::binding::ProjectBinding;
use crate::bridge::{NoopReviewBridge, ReviewAgentBridgeHandle, ReviewLlmRequest};
use crate::diff_collector::{self, FileDiffContext};
use crate::engine;
use crate::fingerprint::{RepoFingerprint, resolve_repo_fingerprint};
use crate::model::{
    ReviewFinding, ReviewReport, ReviewRule, ReviewTarget, RuleEngine, RuleMetrics, RuleScope,
    Severity,
};
use crate::pack_sync;
use crate::rule_store::RuleStore;
use crate::rule_wizard;
use crate::sarif::{self, ExternalScannerPreset};
use crate::storage::ReviewStorage;
use gpui::{
    AppContext, Context, Entity, EventEmitter, ScrollHandle, SharedString, Subscription, Task,
    Window,
};
use gpui_glint::components::{
    ShellRenderer, TextEntry, Toast, ToastHost, ToastKind,
};
use gpui_glint::theme::ThemePreset;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;

const SIDEBAR_MIN_WIDTH: f32 = 240.;
const SIDEBAR_MAX_WIDTH: f32 = 400.;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ActiveTab {
    Findings,
    Rules,
}

#[derive(Clone, Debug)]
pub enum ReviewEvent {
    OpenFileAtLine {
        repo_root: PathBuf,
        rel_path: String,
        line: usize,
    },
}

struct NewRuleDraft {
    ai_prompt: Entity<TextEntry>,
    ai_generating: bool,
    id: Entity<TextEntry>,
    title: Entity<TextEntry>,
    paths: Entity<TextEntry>,
    content: Entity<TextEntry>,
    engine: RuleEngine,
    severity: Severity,
    scope_project: bool,
    editing_source_path: Option<PathBuf>,
    error: Option<String>,
}

pub struct ReviewWorkspace {
    shell: Option<ShellRenderer>,
    theme: ThemePreset,
    store: RuleStore,
    bridge: ReviewAgentBridgeHandle,
    repo_root: Option<PathBuf>,
    repo_input: Entity<TextEntry>,
    sarif_input: Entity<TextEntry>,
    pack_url_input: Entity<TextEntry>,
    rule_search_input: Entity<TextEntry>,
    pack_syncing: bool,
    fingerprint: Option<RepoFingerprint>,
    binding: Option<ProjectBinding>,
    rules: Vec<ReviewRule>,
    metrics: HashMap<String, RuleMetrics>,
    recent_runs: Vec<ReviewReport>,
    target: ReviewTarget,
    include_ai: bool,
    active_tab: ActiveTab,
    severity_filter: Option<Severity>,
    finding_engine_filter: Option<RuleEngine>,
    rule_engine_filter: Option<RuleEngine>,
    report: Option<ReviewReport>,
    running: bool,
    status_message: Option<String>,
    new_rule_draft: Option<NewRuleDraft>,
    sidebar_width: f32,
    sidebar_resize: Option<(gpui::Pixels, f32)>,
    sidebar_scroll: ScrollHandle,
    main_scroll: ScrollHandle,
    toasts: Entity<ToastHost>,
    _review_task: Option<Task<()>>,
    _aux_task: Option<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<ReviewEvent> for ReviewWorkspace {}

impl ReviewWorkspace {
    pub fn hosted(shell: ShellRenderer, cx: &mut Context<Self>) -> Self {
        Self::new_with_store(RuleStore::default(), Some(shell), cx)
    }

    pub fn new_with_store(
        store: RuleStore,
        shell: Option<ShellRenderer>,
        cx: &mut Context<Self>,
    ) -> Self {
        let theme = ThemePreset::Moonstone;
        let repo_input = cx.new(|cx| {
            let mut e = TextEntry::new(cx, "本地 Git 仓库路径，例如 D:\\Workspace\\...", "");
            e.set_theme(theme, cx);
            e
        });
        let sarif_input = cx.new(|cx| {
            let mut e = TextEntry::new(cx, "SARIF / Clippy JSON 路径，例如 report.sarif", "");
            e.set_theme(theme, cx);
            e
        });
        let pack_url_input = cx.new(|cx| {
            let mut e = TextEntry::new(cx, "团队规则包 Git URL 或本地仓库路径...", "");
            e.set_theme(theme, cx);
            e
        });
        let rule_search_input = cx.new(|cx| {
            let mut e = TextEntry::new(cx, "搜索规则 ID、标题、路径 glob...", "");
            e.set_theme(theme, cx);
            e
        });
        let search_sub = cx.observe(&rule_search_input, |_, _, cx| cx.notify());
        let toasts = cx.new(|_| ToastHost::new().theme(theme));
        let metrics = ReviewStorage::open(&store.db_path())
            .map(|db| db.all_metrics())
            .unwrap_or_default();
        let rules = crate::rule_parser::builtin_rules();
        Self {
            shell,
            theme,
            store,
            bridge: Rc::new(NoopReviewBridge),
            repo_root: None,
            repo_input,
            sarif_input,
            pack_url_input,
            rule_search_input,
            pack_syncing: false,
            fingerprint: None,
            binding: None,
            rules,
            metrics,
            recent_runs: Vec::new(),
            target: ReviewTarget::WorkingTree,
            include_ai: true,
            active_tab: ActiveTab::Findings,
            severity_filter: None,
            finding_engine_filter: None,
            rule_engine_filter: None,
            report: None,
            running: false,
            status_message: None,
            new_rule_draft: None,
            sidebar_width: 260.,
            sidebar_resize: None,
            sidebar_scroll: ScrollHandle::new(),
            main_scroll: ScrollHandle::new(),
            toasts,
            _review_task: None,
            _aux_task: None,
            _subscriptions: vec![search_sub],
        }
    }

    pub fn host_theme(&self) -> ThemePreset {
        self.theme
    }

    pub fn set_host_theme(&mut self, theme: ThemePreset, cx: &mut Context<Self>) {
        if self.theme == theme {
            return;
        }
        self.theme = theme;
        self.repo_input.update(cx, |e, cx| e.set_theme(theme, cx));
        self.sarif_input.update(cx, |e, cx| e.set_theme(theme, cx));
        self.pack_url_input
            .update(cx, |e, cx| e.set_theme(theme, cx));
        self.rule_search_input
            .update(cx, |e, cx| e.set_theme(theme, cx));
        self.toasts.update(cx, |t, cx| t.set_theme(theme, cx));
        if let Some(draft) = &self.new_rule_draft {
            draft.ai_prompt.update(cx, |e, cx| e.set_theme(theme, cx));
            draft.id.update(cx, |e, cx| e.set_theme(theme, cx));
            draft.title.update(cx, |e, cx| e.set_theme(theme, cx));
            draft.paths.update(cx, |e, cx| e.set_theme(theme, cx));
            draft.content.update(cx, |e, cx| e.set_theme(theme, cx));
        }
        cx.notify();
    }

    pub fn set_bridge(&mut self, bridge: ReviewAgentBridgeHandle, cx: &mut Context<Self>) {
        self.bridge = bridge;
        if self.repo_root.is_none()
            && let Some(active) = self.bridge.active_project_root(cx)
        {
            self.set_repo_root(active, cx);
        }
    }

    /// Syncs the active project root from Projects when the user opens Review.
    pub fn sync_active_project(&mut self, cx: &mut Context<Self>) {
        if let Some(active) = self.bridge.active_project_root(cx)
            && self.repo_root.as_ref() != Some(&active)
        {
            self.set_repo_root(active, cx);
        }
    }

    pub fn set_repo_root(&mut self, root: PathBuf, cx: &mut Context<Self>) {
        let display = gpui_glint::paths::display_path(&root);
        self.repo_input
            .update(cx, |e, cx| e.set_value(display, cx));
        let fp = resolve_repo_fingerprint(&root);
        let binding = self.store.load_binding(&fp).ok();
        let resolved = binding
            .as_ref()
            .map(|b| self.store.resolve_rules(&fp, b, &[]))
            .unwrap_or_else(crate::rule_parser::builtin_rules);
        self.repo_root = Some(root);
        self.fingerprint = Some(fp);
        self.binding = binding;
        self.rules = resolved;
        self.refresh_metrics();
        cx.notify();
    }

    pub fn reload_rules(&mut self, cx: &mut Context<Self>) {
        if let Some(fp) = &self.fingerprint
            && let Ok(binding) = self.store.load_binding(fp)
        {
            self.rules = self.store.resolve_rules(fp, &binding, &[]);
            self.binding = Some(binding);
            self.refresh_metrics();
            cx.notify();
        }
    }

    fn refresh_metrics(&mut self) {
        if let Ok(db) = ReviewStorage::open(&self.store.db_path()) {
            self.metrics = db.all_metrics();
            if let Some(fp) = &self.fingerprint {
                self.recent_runs = db.recent_runs(&fp.key, 5);
            } else {
                self.recent_runs.clear();
            }
        }
    }

    fn show_toast(&mut self, kind: ToastKind, msg: impl Into<SharedString>, cx: &mut Context<Self>) {
        let toast = Toast::new(msg).kind(kind);
        self.toasts.update(cx, |host, cx| host.push(toast, cx));
    }

    fn apply_repo_input(&mut self, cx: &mut Context<Self>) {
        let raw = self.repo_input.read(cx).value().trim().to_owned();
        if raw.is_empty() {
            return;
        }
        let path = PathBuf::from(&raw);
        if !path.is_dir() {
            self.show_toast(ToastKind::Error, format!("目录不存在：{raw}"), cx);
            return;
        }
        self.set_repo_root(path, cx);
    }

    fn start_review(&mut self, cx: &mut Context<Self>) {
        if self.running {
            return;
        }
        let Some(root) = self.repo_root.clone() else {
            self.apply_repo_input(cx);
            if self.repo_root.is_none() {
                self.show_toast(ToastKind::Warning, "请先选择或输入本地 Git 仓库路径", cx);
                return;
            }
            return self.start_review(cx);
        };
        let Some(fp) = self.fingerprint.clone() else {
            return;
        };
        let binding = self.binding.clone().unwrap_or_default();
        let rules = self.rules.clone();
        let target = self.target.clone();
        let include_ai = self.include_ai;
        let db_path = self.store.db_path();
        let bridge = self.bridge.clone();

        self.running = true;
        self.active_tab = ActiveTab::Findings;
        self.status_message = Some(format!("正在收集 {} ...", target.label()));
        cx.notify();

        let target_label = target.label();
        let repo_key = fp.key.clone();
        let filter_mode = binding.rules.diff_filter_mode;
        let extra_ignores = binding.ignore.paths.clone();
        let read_agent_docs = binding.rules.read_repo_agent_docs;

        let scan_root = root.clone();
        let scan_rules = rules.clone();
        let scan_db_path = db_path.clone();
        let scan_repo_key = repo_key.clone();
        let scan_target = target.clone();
        let deterministic_work = cx.background_executor().spawn(async move {
            let files = diff_collector::collect_diffs(&scan_root, &scan_target, &extra_ignores)?;
            let suppressed: HashSet<String> = ReviewStorage::open(&scan_db_path)
                .map(|db| db.suppressed_fingerprints(&scan_repo_key))
                .unwrap_or_default();

            let repo_guidelines = if read_agent_docs {
                std::fs::read_to_string(scan_root.join("AGENTS.md"))
                    .or_else(|_| std::fs::read_to_string(scan_root.join("CLAUDE.md")))
                    .ok()
            } else {
                None
            };

            let mut findings = Vec::new();
            let mut applied_pattern_ids = HashSet::new();
            let mut applied_ast_ids = HashSet::new();
            let mut matched_ast_rules: Vec<ReviewRule> = Vec::new();
            let mut ai_jobs: Vec<(FileDiffContext, Vec<ReviewRule>, String, String)> = Vec::new();
            let mut applied_ai_ids = HashSet::new();

            for file in &files {
                let (pattern_rules, ast_rules, ai_rules) =
                    engine::dispatch_rules_for_file(file, &scan_rules);
                for r in &pattern_rules {
                    applied_pattern_ids.insert(r.id.clone());
                }
                for f in engine::run_pattern_rules(file, &pattern_rules, filter_mode) {
                    if !suppressed.contains(&f.fingerprint) {
                        findings.push(f);
                    }
                }
                for r in ast_rules {
                    if applied_ast_ids.insert(r.id.clone()) {
                        matched_ast_rules.push(r.clone());
                    }
                }
                if include_ai && !ai_rules.is_empty() {
                    for r in &ai_rules {
                        applied_ai_ids.insert(r.id.clone());
                    }
                    let (sys, usr) = engine::build_ai_review_prompt(
                        file,
                        &ai_rules,
                        repo_guidelines.as_deref(),
                    );
                    let owned_rules: Vec<ReviewRule> = ai_rules.into_iter().cloned().collect();
                    ai_jobs.push((file.clone(), owned_rules, sys, usr));
                }
            }

            let mut ast_notice: Option<String> = None;
            if !matched_ast_rules.is_empty() {
                let ast_refs: Vec<&ReviewRule> = matched_ast_rules.iter().collect();
                let (ast_findings, notice) =
                    ast_engine::run_ast_grep_rules(&scan_root, &files, &ast_refs, filter_mode);
                ast_notice = notice;
                for f in ast_findings {
                    if !suppressed.contains(&f.fingerprint) {
                        findings.push(f);
                    }
                }
            }

            Ok::<_, String>((
                files.len(),
                applied_pattern_ids.len(),
                applied_ast_ids.len(),
                applied_ai_ids.len(),
                findings,
                ai_jobs,
                suppressed,
                ast_notice,
            ))
        });

        self._review_task = Some(cx.spawn(async move |weak, cx| {
            let det_result = deterministic_work.await;
            let (
                scanned_files,
                applied_pattern,
                applied_ast,
                applied_ai,
                mut findings,
                ai_jobs,
                suppressed,
                ast_notice,
            ) = match det_result {
                    Ok(v) => v,
                    Err(err) => {
                        let _ = weak.update(cx, |this, cx| {
                            this.running = false;
                            this.status_message = Some(format!("审查失败：{err}"));
                            this.show_toast(ToastKind::Error, err, cx);
                            cx.notify();
                        });
                        return;
                    }
                };

            let mut ai_model_used: Option<String> = None;
            let mut ai_error: Option<String> = None;

            if include_ai && !ai_jobs.is_empty() {
                let total = ai_jobs.len().min(8);
                for (idx, (file, matched_rules, sys, usr)) in
                    ai_jobs.into_iter().take(total).enumerate()
                {
                    let _ = weak.update(cx, |this, cx| {
                        this.status_message = Some(format!(
                            "AI 语义审查中 ({}/{})：{}",
                            idx + 1,
                            total,
                            file.rel_path
                        ));
                        cx.notify();
                    });

                    let job_res = weak
                        .update(cx, |_, cx| {
                            bridge.complete_review_prompt(
                                ReviewLlmRequest {
                                    system_prompt: sys,
                                    user_prompt: usr,
                                },
                                cx,
                            )
                        })
                        .ok();

                    match job_res {
                        Some(Ok(job)) => match job.result().await {
                            Ok(resp) => {
                                ai_model_used = Some(resp.model_used);
                                let rule_refs: Vec<&ReviewRule> = matched_rules.iter().collect();
                                for f in engine::parse_and_verify_ai_findings(
                                    &resp.content,
                                    &file,
                                    &rule_refs,
                                    filter_mode,
                                ) {
                                    if !suppressed.contains(&f.fingerprint) {
                                        findings.push(f);
                                    }
                                }
                            }
                            Err(err) => {
                                ai_error = Some(err);
                                break;
                            }
                        },
                        Some(Err(err)) => {
                            ai_error = Some(err);
                            break;
                        }
                        None => break,
                    }
                }
            }

            findings.sort_by(|a, b| {
                a.severity
                    .cmp(&b.severity)
                    .then_with(|| a.file_path.cmp(&b.file_path))
                    .then_with(|| a.line.cmp(&b.line))
            });

            let report = ReviewReport {
                run_id: uuid::Uuid::new_v4().to_string(),
                repo_key,
                target_label,
                scanned_files,
                applied_pattern_rules: applied_pattern,
                applied_ast_rules: applied_ast,
                applied_ai_rules: applied_ai,
                findings,
                ai_model_used,
                ai_error,
                ast_notice,
                created_at: chrono::Utc::now().to_rfc3339(),
            };

            if let Ok(db) = ReviewStorage::open(&db_path) {
                let _ = db.record_report(&report);
            }

            let _ = weak.update(cx, |this, cx| {
                this.running = false;
                let summary = format!(
                    "完成：扫描 {} 个文件，发现 {} 处问题",
                    report.scanned_files,
                    report.findings.len()
                );
                this.status_message = Some(summary.clone());
                this.report = Some(report);
                this.refresh_metrics();
                this.show_toast(ToastKind::Success, summary, cx);
                cx.notify();
            });
        }));
    }

    fn merge_external_findings(
        &mut self,
        source_label: &str,
        incoming: Vec<ReviewFinding>,
        scanned_files: usize,
        cx: &mut Context<Self>,
    ) {
        let Some(fp) = self.fingerprint.clone() else {
            return;
        };
        let suppressed: HashSet<String> = ReviewStorage::open(&self.store.db_path())
            .map(|db| db.suppressed_fingerprints(&fp.key))
            .unwrap_or_default();

        let mut existing_fps: HashSet<String> = self
            .report
            .as_ref()
            .map(|r| r.findings.iter().map(|f| f.fingerprint.clone()).collect())
            .unwrap_or_default();

        let mut added = 0usize;
        let filtered: Vec<ReviewFinding> = incoming
            .into_iter()
            .filter(|f| !suppressed.contains(&f.fingerprint) && existing_fps.insert(f.fingerprint.clone()))
            .inspect(|_| added += 1)
            .collect();

        let report = if let Some(mut rep) = self.report.take() {
            rep.findings.extend(filtered);
            rep.findings.sort_by(|a, b| {
                a.severity
                    .cmp(&b.severity)
                    .then_with(|| a.file_path.cmp(&b.file_path))
                    .then_with(|| a.line.cmp(&b.line))
            });
            rep
        } else {
            let mut findings = filtered;
            findings.sort_by(|a, b| {
                a.severity
                    .cmp(&b.severity)
                    .then_with(|| a.file_path.cmp(&b.file_path))
                    .then_with(|| a.line.cmp(&b.line))
            });
            ReviewReport {
                run_id: uuid::Uuid::new_v4().to_string(),
                repo_key: fp.key.clone(),
                target_label: format!("{} · {source_label}", self.target.label()),
                scanned_files,
                applied_pattern_rules: 0,
                applied_ast_rules: 0,
                applied_ai_rules: 0,
                findings,
                ai_model_used: None,
                ai_error: None,
                ast_notice: None,
                created_at: chrono::Utc::now().to_rfc3339(),
            }
        };

        if let Ok(db) = ReviewStorage::open(&self.store.db_path()) {
            let _ = db.record_report(&report);
        }
        self.report = Some(report);
        self.active_tab = ActiveTab::Findings;
        self.refresh_metrics();
        let msg = format!("{source_label} 导入完成：按 Diff 过滤后新增 {added} 条问题");
        self.status_message = Some(msg.clone());
        self.show_toast(ToastKind::Success, msg, cx);
        cx.notify();
    }

    fn import_sarif_from_input(&mut self, cx: &mut Context<Self>) {
        if self.running {
            return;
        }
        let Some(root) = self.repo_root.clone() else {
            self.show_toast(ToastKind::Warning, "请先选择或输入本地 Git 仓库路径", cx);
            return;
        };
        let raw_path = self.sarif_input.read(cx).value().trim().to_owned();
        if raw_path.is_empty() {
            self.show_toast(ToastKind::Warning, "请输入 SARIF 2.1.0 或 Clippy JSON 文件路径", cx);
            return;
        }
        let report_path = {
            let p = PathBuf::from(&raw_path);
            if p.is_absolute() { p } else { root.join(p) }
        };
        let binding = self.binding.clone().unwrap_or_default();
        let target = self.target.clone();
        let filter_mode = binding.rules.diff_filter_mode;
        let extra_ignores = binding.ignore.paths.clone();

        self.running = true;
        self.status_message = Some("正在导入并按 Diff 过滤 SARIF 报告...".to_owned());
        cx.notify();

        let work = cx.background_executor().spawn(async move {
            let files = diff_collector::collect_diffs(&root, &target, &extra_ignores)?;
            let findings = sarif::import_report_file(&report_path, &root, &files, filter_mode)?;
            Ok::<_, String>((files.len(), findings))
        });

        self._review_task = Some(cx.spawn(async move |weak, cx| {
            let res = work.await;
            let _ = weak.update(cx, |this, cx| {
                this.running = false;
                match res {
                    Ok((scanned_files, findings)) => {
                        this.merge_external_findings("SARIF", findings, scanned_files, cx);
                    }
                    Err(err) => {
                        this.status_message = Some(format!("SARIF 导入失败：{err}"));
                        this.show_toast(ToastKind::Error, err, cx);
                        cx.notify();
                    }
                }
            });
        }));
    }

    fn run_external_preset(&mut self, preset: ExternalScannerPreset, cx: &mut Context<Self>) {
        if self.running {
            return;
        }
        let Some(root) = self.repo_root.clone() else {
            self.show_toast(ToastKind::Warning, "请先选择或输入本地 Git 仓库路径", cx);
            return;
        };
        let binding = self.binding.clone().unwrap_or_default();
        let target = self.target.clone();
        let filter_mode = binding.rules.diff_filter_mode;
        let extra_ignores = binding.ignore.paths.clone();
        let label = preset.label();

        self.running = true;
        self.status_message = Some(format!("正在运行 {label} 并按 Diff 过滤..."));
        cx.notify();

        let work = cx.background_executor().spawn(async move {
            let files = diff_collector::collect_diffs(&root, &target, &extra_ignores)?;
            let findings = sarif::run_external_scanner(preset, &root, &files, filter_mode)?;
            Ok::<_, String>((files.len(), findings))
        });

        self._review_task = Some(cx.spawn(async move |weak, cx| {
            let res = work.await;
            let _ = weak.update(cx, |this, cx| {
                this.running = false;
                match res {
                    Ok((scanned_files, findings)) => {
                        this.merge_external_findings(label, findings, scanned_files, cx);
                    }
                    Err(err) => {
                        this.status_message = Some(format!("{label} 执行失败：{err}"));
                        this.show_toast(ToastKind::Error, err, cx);
                        cx.notify();
                    }
                }
            });
        }));
    }

    fn toggle_rule(&mut self, rule_id: &str, enabled: bool, cx: &mut Context<Self>) {
        let Some(fp) = &self.fingerprint else {
            return;
        };
        let mut binding = self
            .binding
            .clone()
            .unwrap_or_else(|| ProjectBinding::for_fingerprint(fp));
        binding.set_rule_enabled(rule_id, enabled);
        match self.store.save_binding(&fp.key, &binding) {
            Ok(()) => {
                self.binding = Some(binding);
                self.reload_rules(cx);
            }
            Err(err) => {
                self.show_toast(ToastKind::Error, err, cx);
            }
        }
    }

    fn dismiss_finding(&mut self, finding: &ReviewFinding, cx: &mut Context<Self>) {
        let Some(fp) = &self.fingerprint else {
            return;
        };
        if let Ok(db) = ReviewStorage::open(&self.store.db_path()) {
            let _ = db.suppress_finding(
                &fp.key,
                &finding.fingerprint,
                &finding.rule_id,
                "用户在审查面板标记为误报",
            );
        }
        if let Some(report) = &mut self.report {
            report.findings.retain(|f| f.id != finding.id);
        }
        self.refresh_metrics();
        self.show_toast(ToastKind::Info, "已标记为误报，后续相同代码将自动忽略", cx);
        cx.notify();
    }

    fn dismiss_finding_and_learn(&mut self, finding: &ReviewFinding, cx: &mut Context<Self>) {
        let Some(fp) = self.fingerprint.clone() else {
            return;
        };
        if let Ok(db) = ReviewStorage::open(&self.store.db_path()) {
            let _ = db.suppress_finding(
                &fp.key,
                &finding.fingerprint,
                &finding.rule_id,
                "用户标记误报并回写规则反例",
            );
        }
        if let Some(report) = &mut self.report {
            report.findings.retain(|f| f.id != finding.id);
        }
        if let Some(rule) = self.rules.iter().find(|r| r.id == finding.rule_id).cloned() {
            let snippet = finding
                .code_snippet
                .as_deref()
                .unwrap_or(finding.message.as_str());
            let reason = format!("忽略 `{}` 中类似 `{}` 的场景", finding.file_path, snippet);
            match self.store.append_false_positive_guard(&fp.key, &rule, &reason) {
                Ok(_) => {
                    self.reload_rules(cx);
                    self.show_toast(
                        ToastKind::Success,
                        "已标记误报并将反例回写到项目级 AI 规则",
                        cx,
                    );
                }
                Err(err) => {
                    self.show_toast(ToastKind::Error, format!("回写规则失败：{err}"), cx);
                }
            }
        } else {
            self.refresh_metrics();
            self.show_toast(ToastKind::Info, "已标记误报", cx);
        }
        cx.notify();
    }

    fn send_finding_to_agent(
        &mut self,
        finding: &ReviewFinding,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Ok(db) = ReviewStorage::open(&self.store.db_path()) {
            db.record_accepted(&finding.rule_id);
        }
        let title = format!("Code Review: {} ({})", finding.file_path, finding.rule_id);
        let mut body = format!(
            "请帮我检查并修复以下 Code Review 问题：\n\n\
             - **文件**：`{}:{}`\n\
             - **规则**：`{}` ({})\n\
             - **严重度**：{}\n\
             - **问题描述**：{}\n",
            finding.file_path,
            finding.line,
            finding.rule_id,
            finding.rule_title,
            finding.severity.label(),
            finding.message
        );
        if let Some(code) = &finding.code_snippet {
            body.push_str(&format!("- **相关代码**：`{code}`\n"));
        }
        if let Some(sug) = &finding.suggestion {
            body.push_str(&format!("- **修复建议**：{sug}\n"));
        }
        self.bridge
            .send_finding_to_agent(title, body, window, cx);
    }

    fn open_new_rule_form(&mut self, cx: &mut Context<Self>) {
        let theme = self.theme;
        let ai_prompt = cx.new(|cx| {
            let mut e = TextEntry::new(
                cx,
                "用自然语言描述规范，点击右侧「AI 生成规则」自动填充，例如：Go handler 禁止用 context.Background()",
                "",
            );
            e.set_theme(theme, cx);
            e
        });
        let id = cx.new(|cx| {
            let mut e = TextEntry::new(cx, "规则 ID，例如 custom/no-sleep", "");
            e.set_theme(theme, cx);
            e
        });
        let title = cx.new(|cx| {
            let mut e = TextEntry::new(cx, "规则标题，例如 禁止在请求路径使用阻塞 sleep", "");
            e.set_theme(theme, cx);
            e
        });
        let paths = cx.new(|cx| {
            let mut e = TextEntry::new(cx, "路径 glob（逗号分隔），例如 **/*.rs, **/*.go", "**/*");
            e.set_theme(theme, cx);
            e
        });
        let content = cx.new(|cx| {
            let mut e = TextEntry::new(
                cx,
                "Pattern 填正则；AST 填 ast-grep pattern 或完整 YAML；AI 填检查要点...",
                "",
            );
            e.set_theme(theme, cx);
            e
        });
        self.new_rule_draft = Some(NewRuleDraft {
            ai_prompt,
            ai_generating: false,
            id,
            title,
            paths,
            content,
            engine: RuleEngine::Pattern,
            severity: Severity::Warning,
            scope_project: self.fingerprint.is_some(),
            editing_source_path: None,
            error: None,
        });
        self.active_tab = ActiveTab::Rules;
        cx.notify();
    }

    fn open_edit_rule_form(&mut self, rule: &ReviewRule, cx: &mut Context<Self>) {
        let theme = self.theme;
        let ai_prompt = cx.new(|cx| {
            let mut e = TextEntry::new(cx, "可选：用自然语言让 AI 重新生成该规则内容...", "");
            e.set_theme(theme, cx);
            e
        });
        let id = cx.new(|cx| {
            let mut e = TextEntry::new(cx, "规则 ID", &rule.id);
            e.set_theme(theme, cx);
            e
        });
        let title = cx.new(|cx| {
            let mut e = TextEntry::new(cx, "规则标题", &rule.title);
            e.set_theme(theme, cx);
            e
        });
        let paths_val = if rule.paths.is_empty() {
            "**/*".to_owned()
        } else {
            rule.paths.join(", ")
        };
        let paths = cx.new(|cx| {
            let mut e = TextEntry::new(cx, "路径 glob（逗号分隔）", &paths_val);
            e.set_theme(theme, cx);
            e
        });
        let content_val = match rule.engine {
            RuleEngine::Pattern => rule.pattern.clone().unwrap_or_default(),
            RuleEngine::Ast => rule.ast_yaml.clone().unwrap_or_default(),
            RuleEngine::Ai | RuleEngine::External => {
                if rule.body.is_empty() {
                    rule.message.clone()
                } else {
                    rule.body.clone()
                }
            }
        };
        let content = cx.new(|cx| {
            let mut e = TextEntry::new(cx, "规则内容", &content_val);
            e.set_theme(theme, cx);
            e
        });
        let (scope_project, editing_source_path) = match rule.scope {
            RuleScope::Project => (true, rule.source_path.clone()),
            RuleScope::Global => (false, rule.source_path.clone()),
            RuleScope::Builtin | RuleScope::Profile(_) | RuleScope::Adhoc => {
                (self.fingerprint.is_some(), None)
            }
        };
        self.new_rule_draft = Some(NewRuleDraft {
            ai_prompt,
            ai_generating: false,
            id,
            title,
            paths,
            content,
            engine: rule.engine,
            severity: rule.severity,
            scope_project,
            editing_source_path,
            error: None,
        });
        self.active_tab = ActiveTab::Rules;
        cx.notify();
    }

    fn delete_rule(&mut self, rule: &ReviewRule, cx: &mut Context<Self>) {
        match self.store.delete_rule(rule) {
            Ok(()) => {
                self.reload_rules(cx);
                self.show_toast(ToastKind::Info, format!("已删除规则：{}", rule.id), cx);
            }
            Err(err) => {
                self.show_toast(ToastKind::Error, err, cx);
            }
        }
    }

    fn generate_rule_with_ai(&mut self, cx: &mut Context<Self>) {
        let Some(draft) = &mut self.new_rule_draft else {
            return;
        };
        if draft.ai_generating {
            return;
        }
        let desc = draft.ai_prompt.read(cx).value().trim().to_owned();
        if desc.is_empty() {
            draft.error = Some("请先输入自然语言规则描述".to_owned());
            cx.notify();
            return;
        }
        let preferred = draft.engine;
        draft.ai_generating = true;
        draft.error = None;
        cx.notify();

        let (sys, usr) = rule_wizard::build_rule_generation_prompt(&desc, preferred);
        let job_res = self.bridge.complete_review_prompt(
            ReviewLlmRequest {
                system_prompt: sys,
                user_prompt: usr,
            },
            cx,
        );
        match job_res {
            Ok(job) => {
                self._aux_task = Some(cx.spawn(async move |weak, cx| {
                    let result = job.result().await;
                    let _ = weak.update(cx, |this, cx| {
                        let Some(draft) = &mut this.new_rule_draft else {
                            return;
                        };
                        draft.ai_generating = false;
                        match result.and_then(|resp| {
                            rule_wizard::parse_generated_rule_response(&resp.content, preferred)
                        }) {
                            Ok(generated) => {
                                draft.id.update(cx, |e, cx| e.set_value(generated.id, cx));
                                draft
                                    .title
                                    .update(cx, |e, cx| e.set_value(generated.title, cx));
                                draft
                                    .paths
                                    .update(cx, |e, cx| e.set_value(generated.paths, cx));
                                draft
                                    .content
                                    .update(cx, |e, cx| e.set_value(generated.content, cx));
                                draft.engine = generated.engine;
                                draft.severity = generated.severity;
                                draft.error = None;
                                this.show_toast(
                                    ToastKind::Success,
                                    "已生成规则草稿，确认后点击「保存规则」即可生效",
                                    cx,
                                );
                            }
                            Err(err) => {
                                draft.error = Some(err);
                            }
                        }
                        cx.notify();
                    });
                }));
            }
            Err(err) => {
                if let Some(d) = &mut self.new_rule_draft {
                    d.ai_generating = false;
                    d.error = Some(err);
                }
                cx.notify();
            }
        }
    }

    fn subscribe_pack_from_input(&mut self, cx: &mut Context<Self>) {
        if self.pack_syncing {
            return;
        }
        let Some(fp) = self.fingerprint.clone() else {
            self.show_toast(ToastKind::Warning, "请先绑定一个本地 Git 仓库", cx);
            return;
        };
        let url = self.pack_url_input.read(cx).value().trim().to_owned();
        if url.is_empty() {
            self.show_toast(ToastKind::Warning, "请输入规则包 Git 仓库地址或本地路径", cx);
            return;
        }
        let store = self.store.clone();
        self.pack_syncing = true;
        cx.notify();

        let work = cx
            .background_executor()
            .spawn(async move { pack_sync::subscribe_pack(&store, &url, None) });

        self._aux_task = Some(cx.spawn(async move |weak, cx| {
            let res = work.await;
            let _ = weak.update(cx, |this, cx| {
                this.pack_syncing = false;
                match res {
                    Ok(info) => {
                        let mut binding = this
                            .binding
                            .clone()
                            .unwrap_or_else(|| ProjectBinding::for_fingerprint(&fp));
                        if let Err(err) = pack_sync::bind_pack_to_project(
                            &this.store,
                            &fp,
                            &mut binding,
                            &info.pack_name,
                        ) {
                            this.show_toast(ToastKind::Error, err, cx);
                        } else {
                            this.binding = Some(binding);
                            this.pack_url_input
                                .update(cx, |e, cx| e.set_value(String::new(), cx));
                            this.reload_rules(cx);
                            this.show_toast(
                                ToastKind::Success,
                                format!(
                                    "已订阅规则包 `{}`（加载 {} 条规则）",
                                    info.pack_name, info.rule_count
                                ),
                                cx,
                            );
                        }
                    }
                    Err(err) => {
                        this.show_toast(ToastKind::Error, err, cx);
                    }
                }
                cx.notify();
            });
        }));
    }

    fn sync_subscribed_pack(&mut self, pack_name: String, cx: &mut Context<Self>) {
        if self.pack_syncing {
            return;
        }
        let store = self.store.clone();
        self.pack_syncing = true;
        cx.notify();

        let work = cx
            .background_executor()
            .spawn(async move { pack_sync::sync_pack(&store, &pack_name) });

        self._aux_task = Some(cx.spawn(async move |weak, cx| {
            let res = work.await;
            let _ = weak.update(cx, |this, cx| {
                this.pack_syncing = false;
                match res {
                    Ok(info) => {
                        this.reload_rules(cx);
                        this.show_toast(
                            ToastKind::Success,
                            format!(
                                "规则包 `{}` 同步完成（共 {} 条规则）",
                                info.pack_name, info.rule_count
                            ),
                            cx,
                        );
                    }
                    Err(err) => this.show_toast(ToastKind::Error, err, cx),
                }
                cx.notify();
            });
        }));
    }

    fn unsubscribe_pack(&mut self, pack_name: &str, cx: &mut Context<Self>) {
        let Some(fp) = self.fingerprint.clone() else {
            return;
        };
        let mut binding = self
            .binding
            .clone()
            .unwrap_or_else(|| ProjectBinding::for_fingerprint(&fp));
        match pack_sync::unbind_pack_from_project(&self.store, &fp, &mut binding, pack_name) {
            Ok(()) => {
                self.binding = Some(binding);
                self.reload_rules(cx);
                self.show_toast(ToastKind::Info, format!("已取消订阅规则包 `{pack_name}`"), cx);
            }
            Err(err) => self.show_toast(ToastKind::Error, err, cx),
        }
    }

    fn submit_new_rule(&mut self, cx: &mut Context<Self>) {
        let Some(draft) = &mut self.new_rule_draft else {
            return;
        };
        let id = draft.id.read(cx).value().trim().to_owned();
        let title = draft.title.read(cx).value().trim().to_owned();
        let paths_raw = draft.paths.read(cx).value().trim().to_owned();
        let content = draft.content.read(cx).value().trim().to_owned();
        let engine = draft.engine;
        let severity = draft.severity;
        let scope_project = draft.scope_project;
        let editing_source_path = draft.editing_source_path.clone();

        if id.is_empty() || title.is_empty() || content.is_empty() {
            draft.error = Some("请完整填写规则 ID、标题与规则内容".to_owned());
            cx.notify();
            return;
        }
        if engine == RuleEngine::Pattern && regex::Regex::new(&content).is_err() {
            draft.error = Some("Pattern 规则的正则表达式语法无效".to_owned());
            cx.notify();
            return;
        }

        let paths: Vec<String> = paths_raw
            .split(',')
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty())
            .collect();

        let scope = if scope_project && self.fingerprint.is_some() {
            RuleScope::Project
        } else {
            RuleScope::Global
        };

        let inferred_lang = paths.iter().find_map(|p| {
            let lower = p.to_ascii_lowercase();
            if lower.contains(".rs") {
                Some("rust")
            } else if lower.contains(".go") {
                Some("go")
            } else if lower.contains(".tsx") {
                Some("tsx")
            } else if lower.contains(".ts") {
                Some("typescript")
            } else if lower.contains(".py") {
                Some("python")
            } else if lower.contains(".js") {
                Some("javascript")
            } else {
                None
            }
        });

        let ast_yaml = if engine == RuleEngine::Ast {
            if content.contains("rule:") {
                Some(content.clone())
            } else {
                let lang = inferred_lang.unwrap_or("rust");
                Some(format!(
                    "id: {id}\nlanguage: {lang}\nseverity: {}\nmessage: \"{}\"\nrule:\n  pattern: \"{}\"\n",
                    severity.label().to_ascii_lowercase(),
                    title.replace('"', "'"),
                    content.replace('"', "\\\"")
                ))
            }
        } else {
            None
        };

        let rule = ReviewRule {
            id,
            title: title.clone(),
            engine,
            severity,
            category: "custom".to_owned(),
            languages: inferred_lang.map(|l| vec![l.to_owned()]).unwrap_or_default(),
            paths: if paths.is_empty() {
                vec!["**/*".into()]
            } else {
                paths
            },
            exclude_paths: vec![],
            diff_triggers: vec![],
            tags: vec!["custom".into()],
            message: title,
            note: None,
            pattern: if engine == RuleEngine::Pattern {
                Some(content.clone())
            } else {
                None
            },
            exclude_pattern: None,
            fix_replace: None,
            ast_yaml,
            body: if engine == RuleEngine::Ai {
                content
            } else {
                String::new()
            },
            enabled: true,
            scope,
            source_path: editing_source_path,
        };

        let repo_key = self.fingerprint.as_ref().map(|fp| fp.key.as_str());
        match self.store.save_rule(repo_key, &rule) {
            Ok(saved_path) => {
                self.new_rule_draft = None;
                self.reload_rules(cx);
                let display = gpui_glint::paths::display_path(&saved_path);
                self.show_toast(ToastKind::Success, format!("规则已保存：{display}"), cx);
            }
            Err(err) => {
                if let Some(d) = &mut self.new_rule_draft {
                    d.error = Some(err);
                }
            }
        }
        cx.notify();
    }

}
