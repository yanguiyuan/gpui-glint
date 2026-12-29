//! L2 Feature View for `glint-review`: standalone GPUI workspace with
//! findings triage, zero-intrusion rule management, and inline rule creation.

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
use crate::rule_store::RuleStore;
use crate::sarif::{self, ExternalScannerPreset};
use crate::storage::ReviewStorage;
use gpui::{
    AppContext, Context, Entity, EventEmitter, ScrollHandle, SharedString, Subscription, Task,
    Window, div, prelude::*, px, rgb,
};
use gpui_glint::components::{
    Button, ButtonKind, ButtonSize, Checkbox, Icon, IconButton, ResizableDivider, RoundedCard,
    ShellRenderer, TextEntry, Toast, ToastHost, ToastKind, WorkspaceSlots,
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
    id: Entity<TextEntry>,
    title: Entity<TextEntry>,
    paths: Entity<TextEntry>,
    content: Entity<TextEntry>,
    engine: RuleEngine,
    severity: Severity,
    scope_project: bool,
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
    fingerprint: Option<RepoFingerprint>,
    binding: Option<ProjectBinding>,
    rules: Vec<ReviewRule>,
    metrics: HashMap<String, RuleMetrics>,
    target: ReviewTarget,
    include_ai: bool,
    active_tab: ActiveTab,
    severity_filter: Option<Severity>,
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
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<ReviewEvent> for ReviewWorkspace {}

fn pill_badge(label: impl Into<SharedString>, theme: ThemePreset) -> impl IntoElement {
    let p = theme.palette();
    div()
        .px(px(6.))
        .py(px(1.))
        .rounded(px(4.))
        .bg(rgb(p.surface_subtle))
        .border_1()
        .border_color(rgb(p.border))
        .text_xs()
        .text_color(rgb(p.text_muted))
        .child(label.into())
}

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
            fingerprint: None,
            binding: None,
            rules,
            metrics,
            target: ReviewTarget::WorkingTree,
            include_ai: true,
            active_tab: ActiveTab::Findings,
            severity_filter: None,
            report: None,
            running: false,
            status_message: None,
            new_rule_draft: None,
            sidebar_width: 268.,
            sidebar_resize: None,
            sidebar_scroll: ScrollHandle::new(),
            main_scroll: ScrollHandle::new(),
            toasts,
            _review_task: None,
            _subscriptions: Vec::new(),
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
        self.toasts.update(cx, |t, cx| t.set_theme(theme, cx));
        if let Some(draft) = &self.new_rule_draft {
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

    fn reload_rules(&mut self, cx: &mut Context<Self>) {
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
            id,
            title,
            paths,
            content,
            engine: RuleEngine::Pattern,
            severity: Severity::Warning,
            scope_project: self.fingerprint.is_some(),
            error: None,
        });
        self.active_tab = ActiveTab::Rules;
        cx.notify();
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
            source_path: None,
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

    fn render_sidebar(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.theme.palette();
        let finding_count = self.report.as_ref().map_or(0, |r| r.findings.len());
        let enabled_rule_count = self.rules.iter().filter(|r| r.enabled).count();
        let fp_badge = self
            .fingerprint
            .as_ref()
            .map(|fp| format!("零侵入键：{}", fp.key))
            .unwrap_or_else(|| "未绑定本地仓库".to_owned());

        let target_btn = |id: &'static str, label: &'static str, active: bool, target: ReviewTarget| {
            div()
                .id(id)
                .px_2()
                .py_1()
                .rounded(px(6.))
                .cursor_pointer()
                .text_xs()
                .bg(if active { rgb(p.accent) } else { rgb(p.surface) })
                .text_color(if active { rgb(0xffffff) } else { rgb(p.text) })
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.target = target.clone();
                    cx.notify();
                }))
                .child(label)
        };

        let weak_ai = cx.entity().downgrade();
        let mut run_btn = Button::new(if self.running {
            "审查中..."
        } else {
            "开始代码审查"
        })
        .kind(ButtonKind::Primary)
        .theme(self.theme);
        if self.running {
            run_btn = run_btn.disabled();
        }

        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(p.panel))
            .p_3()
            .gap_3()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(Icon::Shield.render(16.).text_color(rgb(p.accent)))
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(rgb(p.text))
                                    .child("代码审查"),
                            ),
                    )
                    .child(
                        IconButton::new(Icon::Plus, "新增规则")
                            .theme(self.theme)
                            .render()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.open_new_rule_form(cx);
                            })),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(p.text_muted))
                            .child("目标仓库（零侵入）"),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .child(div().flex_1().min_w_0().child(self.repo_input.clone()))
                            .child(
                                IconButton::new(Icon::Refresh, "加载仓库")
                                    .theme(self.theme)
                                    .render()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.apply_repo_input(cx);
                                    })),
                            ),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(p.text_muted))
                            .truncate()
                            .child(fp_badge),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(div().text_xs().text_color(rgb(p.text_muted)).child("审查范围"))
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap_1()
                            .child(target_btn(
                                "review-target-wt",
                                "工作区",
                                self.target == ReviewTarget::WorkingTree,
                                ReviewTarget::WorkingTree,
                            ))
                            .child(target_btn(
                                "review-target-staged",
                                "已暂存",
                                self.target == ReviewTarget::Staged,
                                ReviewTarget::Staged,
                            ))
                            .child(target_btn(
                                "review-target-main",
                                "对比 main",
                                matches!(&self.target, ReviewTarget::BranchDiff { base } if base == "main"),
                                ReviewTarget::BranchDiff {
                                    base: "main".into(),
                                },
                            )),
                    ),
            )
            .child(
                Checkbox::new("启用 AI 语义规则")
                    .checked(self.include_ai)
                    .theme(self.theme)
                    .on_change(move |checked, _, cx| {
                        let _ = weak_ai.update(cx, |this, cx| {
                            this.include_ai = checked;
                            cx.notify();
                        });
                    })
                    .render(),
            )
            .child(
                run_btn
                    .render()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.start_review(cx);
                    })),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(p.text_muted))
                            .child("外部扫描 / SARIF 导入（按 Diff 过滤）"),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .child(div().flex_1().min_w_0().child(self.sarif_input.clone()))
                            .child(
                                Button::new("导入")
                                    .kind(ButtonKind::Gray)
                                    .size(ButtonSize::Small)
                                    .theme(self.theme)
                                    .render()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.import_sarif_from_input(cx);
                                    })),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap_1()
                            .child(
                                Button::new("clippy")
                                    .kind(ButtonKind::Ghost)
                                    .size(ButtonSize::Small)
                                    .theme(self.theme)
                                    .render()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.run_external_preset(
                                            ExternalScannerPreset::CargoClippy,
                                            cx,
                                        );
                                    })),
                            )
                            .child(
                                Button::new("golangci-lint")
                                    .kind(ButtonKind::Ghost)
                                    .size(ButtonSize::Small)
                                    .theme(self.theme)
                                    .render()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.run_external_preset(
                                            ExternalScannerPreset::GolangciLint,
                                            cx,
                                        );
                                    })),
                            )
                            .child(
                                Button::new("semgrep")
                                    .kind(ButtonKind::Ghost)
                                    .size(ButtonSize::Small)
                                    .theme(self.theme)
                                    .render()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.run_external_preset(
                                            ExternalScannerPreset::Semgrep,
                                            cx,
                                        );
                                    })),
                            ),
                    ),
            )
            .child(
                div()
                    .id("review-sidebar-nav")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.sidebar_scroll)
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .id("review-tab-findings")
                            .px_2()
                            .py_2()
                            .rounded(px(6.))
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .justify_between()
                            .bg(if self.active_tab == ActiveTab::Findings {
                                rgb(p.surface)
                            } else {
                                rgb(p.panel)
                            })
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.active_tab = ActiveTab::Findings;
                                cx.notify();
                            }))
                            .child(div().text_sm().text_color(rgb(p.text)).child("审查结果"))
                            .child(pill_badge(finding_count.to_string(), self.theme)),
                    )
                    .child(
                        div()
                            .id("review-tab-rules")
                            .px_2()
                            .py_2()
                            .rounded(px(6.))
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .justify_between()
                            .bg(if self.active_tab == ActiveTab::Rules {
                                rgb(p.surface)
                            } else {
                                rgb(p.panel)
                            })
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.active_tab = ActiveTab::Rules;
                                cx.notify();
                            }))
                            .child(div().text_sm().text_color(rgb(p.text)).child("规则库管理"))
                            .child(pill_badge(
                                format!("{enabled_rule_count}/{}", self.rules.len()),
                                self.theme,
                            )),
                    ),
            )
    }

    fn render_findings_view(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.theme.palette();
        let mut container = div().flex().flex_col().gap_3();

        if let Some(status) = &self.status_message {
            container = container.child(
                div()
                    .text_xs()
                    .text_color(rgb(p.text_muted))
                    .child(status.clone()),
            );
        }

        let Some(report) = self.report.clone() else {
            return container.child(
                RoundedCard::new().theme(self.theme).child(
                    div()
                        .p_6()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(
                            div()
                                .text_base()
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(rgb(p.text))
                                .child("点击左侧「开始代码审查」运行混合审查"),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(rgb(p.text_muted))
                                .child("所有项目规则均外置存储在 ~/.glint/review/，不会向目标仓库写入任何文件。"),
                        ),
                ),
            );
        };

        let err_count = report.count_by_severity(Severity::Error);
        let warn_count = report.count_by_severity(Severity::Warning);
        let info_count = report.count_by_severity(Severity::Info);

        let filter_chip = |id: &'static str, label: String, target_sev: Option<Severity>| {
            let active = self.severity_filter == target_sev;
            div()
                .id(id)
                .px_2()
                .py_1()
                .rounded(px(6.))
                .cursor_pointer()
                .text_xs()
                .bg(if active { rgb(p.accent) } else { rgb(p.surface) })
                .text_color(if active { rgb(0xffffff) } else { rgb(p.text) })
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.severity_filter = target_sev;
                    cx.notify();
                }))
                .child(label)
        };

        container = container.child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_2()
                .child(filter_chip(
                    "sev-all",
                    format!("全部 ({})", report.findings.len()),
                    None,
                ))
                .child(filter_chip(
                    "sev-err",
                    format!("Error ({err_count})"),
                    Some(Severity::Error),
                ))
                .child(filter_chip(
                    "sev-warn",
                    format!("Warning ({warn_count})"),
                    Some(Severity::Warning),
                ))
                .child(filter_chip(
                    "sev-info",
                    format!("Info ({info_count})"),
                    Some(Severity::Info),
                ))
                .child(
                    div()
                        .ml_auto()
                        .text_xs()
                        .text_color(rgb(p.text_muted))
                        .child(format!(
                            "文件 {} · Pattern {} · AST {} · AI {}{}",
                            report.scanned_files,
                            report.applied_pattern_rules,
                            report.applied_ast_rules,
                            report.applied_ai_rules,
                            report
                                .ai_model_used
                                .as_deref()
                                .map(|m| format!(" · 模型 {m}"))
                                .unwrap_or_default()
                        )),
                ),
        );

        if let Some(ast_notice) = &report.ast_notice {
            container = container.child(
                RoundedCard::new().theme(self.theme).child(
                    div()
                        .p_3()
                        .text_xs()
                        .text_color(rgb(p.text_muted))
                        .child(format!("AST 通道提示：{ast_notice}")),
                ),
            );
        }

        if let Some(ai_err) = &report.ai_error {
            container = container.child(
                RoundedCard::new().theme(self.theme).child(
                    div()
                        .p_3()
                        .text_xs()
                        .text_color(rgb(p.text_muted))
                        .child(format!("AI 通道提示：{ai_err}")),
                ),
            );
        }

        let visible: Vec<ReviewFinding> = report
            .findings
            .into_iter()
            .filter(|f| self.severity_filter.is_none_or(|s| f.severity == s))
            .collect();

        if visible.is_empty() {
            return container.child(
                RoundedCard::new().theme(self.theme).child(
                    div()
                        .p_6()
                        .text_sm()
                        .text_color(rgb(p.text))
                        .child("当前筛选条件下未发现代码问题。"),
                ),
            );
        }

        for (idx, finding) in visible.into_iter().enumerate() {
            let f_open = finding.clone();
            let f_open_btn = finding.clone();
            let f_agent = finding.clone();
            let f_dismiss = finding.clone();
            let sev_color = match finding.severity {
                Severity::Error => 0xe05252u32,
                Severity::Warning => 0xd99026u32,
                Severity::Info => p.accent,
            };
            let mut card_body = div()
                .p_3()
                .flex()
                .flex_col()
                .gap_2()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .min_w_0()
                                .child(
                                    div()
                                        .px_2()
                                        .py(px(2.))
                                        .rounded(px(4.))
                                        .text_xs()
                                        .bg(rgb(sev_color))
                                        .text_color(rgb(0xffffff))
                                        .child(finding.severity.label()),
                                )
                                .child(pill_badge(finding.engine.label(), self.theme))
                                .child(
                                    div()
                                        .id(("review-finding-loc", idx))
                                        .text_sm()
                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                        .text_color(rgb(p.text))
                                        .cursor_pointer()
                                        .hover(|s| s.text_color(rgb(p.accent)))
                                        .truncate()
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            if let Some(root) = this.repo_root.clone() {
                                                cx.emit(ReviewEvent::OpenFileAtLine {
                                                    repo_root: root,
                                                    rel_path: f_open.file_path.clone(),
                                                    line: f_open.line,
                                                });
                                            }
                                        }))
                                        .child(format!("{}:{}", finding.file_path, finding.line)),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(rgb(p.text_muted))
                                        .child(finding.rule_id.clone()),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_1()
                                .child(
                                    Button::new("定位代码")
                                        .kind(ButtonKind::Ghost)
                                        .size(ButtonSize::Small)
                                        .theme(self.theme)
                                        .render()
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            if let Some(root) = this.repo_root.clone() {
                                                cx.emit(ReviewEvent::OpenFileAtLine {
                                                    repo_root: root,
                                                    rel_path: f_open_btn.file_path.clone(),
                                                    line: f_open_btn.line,
                                                });
                                            }
                                        })),
                                )
                                .child(
                                    Button::new("交给 Agent 修复")
                                        .kind(ButtonKind::Gray)
                                        .size(ButtonSize::Small)
                                        .theme(self.theme)
                                        .render()
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.send_finding_to_agent(&f_agent, window, cx);
                                        })),
                                )
                                .child(
                                    Button::new("标记误报")
                                        .kind(ButtonKind::Ghost)
                                        .size(ButtonSize::Small)
                                        .theme(self.theme)
                                        .render()
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.dismiss_finding(&f_dismiss, cx);
                                        })),
                                ),
                        ),
                )
                .child(
                    div()
                        .text_sm()
                        .text_color(rgb(p.text))
                        .child(finding.message.clone()),
                );

            if let Some(snippet) = &finding.code_snippet {
                card_body = card_body.child(
                    div()
                        .px_2()
                        .py_1()
                        .rounded(px(4.))
                        .bg(rgb(p.canvas))
                        .text_xs()
                        .text_color(rgb(p.text))
                        .child(snippet.clone()),
                );
            }
            if let Some(sug) = &finding.suggestion {
                card_body = card_body.child(
                    div()
                        .text_xs()
                        .text_color(rgb(p.text_muted))
                        .child(format!("建议：{sug}")),
                );
            }

            container = container.child(RoundedCard::new().theme(self.theme).child(card_body));
        }

        container
    }

    fn render_rules_view(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.theme.palette();
        let mut container = div().flex().flex_col().gap_3();

        container = container.child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .text_base()
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(rgb(p.text))
                                .child("规则库（四层零侵入优先级：项目 > Profile > 全局 > 内置）"),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(rgb(p.text_muted))
                                .child(format!(
                                    "存储根目录：{}",
                                    gpui_glint::paths::display_path(self.store.root())
                                )),
                        ),
                )
                .child(
                    Button::new("+ 新增规则")
                        .kind(ButtonKind::Primary)
                        .size(ButtonSize::Small)
                        .theme(self.theme)
                        .render()
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.open_new_rule_form(cx);
                        })),
                ),
        );

        if let Some(draft) = &self.new_rule_draft {
            let id_entry = draft.id.clone();
            let title_entry = draft.title.clone();
            let paths_entry = draft.paths.clone();
            let content_entry = draft.content.clone();
            let cur_engine = draft.engine;
            let cur_sev = draft.severity;
            let cur_proj = draft.scope_project;
            let err_msg = draft.error.clone();

            let mut form = div()
                .p_3()
                .flex()
                .flex_col()
                .gap_2()
                .child(
                    div()
                        .text_sm()
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(rgb(p.text))
                        .child("新增自定义规则（实时落盘到 ~/.glint/review/，零侵入仓库）"),
                )
                .child(
                    div()
                        .flex()
                        .gap_2()
                        .child(div().flex_1().child(id_entry))
                        .child(div().flex_1().child(title_entry)),
                )
                .child(paths_entry)
                .child(content_entry)
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap_2()
                        .child(
                            Button::new(match cur_engine {
                                RuleEngine::Pattern => "引擎：Pattern（正则）",
                                RuleEngine::Ast => "引擎：AST（ast-grep YAML）",
                                RuleEngine::Ai | RuleEngine::External => "引擎：AI（语义审查）",
                            })
                            .kind(ButtonKind::Gray)
                            .size(ButtonSize::Small)
                            .theme(self.theme)
                            .render()
                            .on_click(cx.listener(|this, _, _, cx| {
                                if let Some(d) = &mut this.new_rule_draft {
                                    d.engine = match d.engine {
                                        RuleEngine::Pattern => RuleEngine::Ast,
                                        RuleEngine::Ast => RuleEngine::Ai,
                                        RuleEngine::Ai | RuleEngine::External => {
                                            RuleEngine::Pattern
                                        }
                                    };
                                }
                                cx.notify();
                            })),
                        )
                        .child(
                            Button::new(format!("严重度：{}", cur_sev.label()))
                                .kind(ButtonKind::Gray)
                                .size(ButtonSize::Small)
                                .theme(self.theme)
                                .render()
                                .on_click(cx.listener(|this, _, _, cx| {
                                    if let Some(d) = &mut this.new_rule_draft {
                                        d.severity = match d.severity {
                                            Severity::Error => Severity::Warning,
                                            Severity::Warning => Severity::Info,
                                            Severity::Info => Severity::Error,
                                        };
                                    }
                                    cx.notify();
                                })),
                        )
                        .child(
                            Button::new(if cur_proj {
                                "作用域：当前项目（零侵入外置）"
                            } else {
                                "作用域：用户全局"
                            })
                            .kind(ButtonKind::Gray)
                            .size(ButtonSize::Small)
                            .theme(self.theme)
                            .render()
                            .on_click(cx.listener(|this, _, _, cx| {
                                if let Some(d) = &mut this.new_rule_draft {
                                    d.scope_project = !d.scope_project;
                                }
                                cx.notify();
                            })),
                        )
                        .child(
                            div()
                                .ml_auto()
                                .flex()
                                .gap_2()
                                .child(
                                    Button::new("取消")
                                        .kind(ButtonKind::Ghost)
                                        .size(ButtonSize::Small)
                                        .theme(self.theme)
                                        .render()
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.new_rule_draft = None;
                                            cx.notify();
                                        })),
                                )
                                .child(
                                    Button::new("保存规则")
                                        .kind(ButtonKind::Primary)
                                        .size(ButtonSize::Small)
                                        .theme(self.theme)
                                        .render()
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.submit_new_rule(cx);
                                        })),
                                ),
                        ),
                );
            if let Some(err) = err_msg {
                form = form.child(div().text_xs().text_color(rgb(0xe05252)).child(err));
            }
            container = container.child(RoundedCard::new().theme(self.theme).child(form));
        }

        for rule in self.rules.clone() {
            let rule_id = rule.id.clone();
            let weak_rule = cx.entity().downgrade();
            let metrics = self.metrics.get(&rule.id).cloned().unwrap_or_default();
            container = container.child(
                RoundedCard::new().theme(self.theme).child(
                    div()
                        .p_3()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap_2()
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap_2()
                                        .child(
                                            Checkbox::new(rule.title.clone())
                                                .checked(rule.enabled)
                                                .theme(self.theme)
                                                .on_change(move |checked, _, cx| {
                                                    let _ = weak_rule.update(cx, |this, cx| {
                                                        this.toggle_rule(&rule_id, checked, cx);
                                                    });
                                                })
                                                .render(),
                                        )
                                        .child(pill_badge(rule.engine.label(), self.theme))
                                        .child(pill_badge(rule.scope.label(), self.theme))
                                        .child(pill_badge(rule.severity.label(), self.theme)),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(rgb(p.text_muted))
                                        .child(format!(
                                            "命中 {} · 采纳 {} · 误报 {}",
                                            metrics.hits, metrics.accepted, metrics.dismissed
                                        )),
                                ),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(rgb(p.text_muted))
                                .child(format!(
                                    "ID: {} · 路径: {}",
                                    rule.id,
                                    if rule.paths.is_empty() {
                                        "*".to_owned()
                                    } else {
                                        rule.paths.join(", ")
                                    }
                                )),
                        ),
                ),
            );
        }

        container
    }
}

impl Render for ReviewWorkspace {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.theme.palette();
        let sidebar = self.render_sidebar(cx).into_any_element();
        let resize_handle = ResizableDivider::horizontal("review-sidebar-resize")
            .overlay(self.shell.is_some())
            .theme(self.theme)
            .dragging(self.sidebar_resize.is_some())
            .on_drag_start(cx.listener(|this, event: &gpui::MouseDownEvent, _, cx| {
                this.sidebar_resize = Some((event.position.x, this.sidebar_width));
                cx.stop_propagation();
            }))
            .into_any_element();

        let main_body = match self.active_tab {
            ActiveTab::Findings => self.render_findings_view(cx).into_any_element(),
            ActiveTab::Rules => self.render_rules_view(cx).into_any_element(),
        };

        let content = div()
            .id("review-main-scroll")
            .relative()
            .flex_1()
            .size_full()
            .min_w_0()
            .bg(rgb(p.canvas))
            .overflow_y_scroll()
            .track_scroll(&self.main_scroll)
            .p_4()
            .child(main_body)
            .child(self.toasts.clone())
            .into_any_element();

        let root = if let Some(shell) = self.shell.clone() {
            shell(WorkspaceSlots {
                topbar: div().into_any_element(),
                sidebar,
                content,
                status_bar: None,
                sidebar_width: self.sidebar_width,
                sidebar_visible: true,
                sidebar_resize_handle: Some(resize_handle),
                content_manages_islands: false,
                theme: self.theme,
            })
        } else {
            div()
                .size_full()
                .flex()
                .child(sidebar)
                .child(resize_handle)
                .child(content)
                .into_any_element()
        };

        div()
            .size_full()
            .on_mouse_move(cx.listener(|this, event: &gpui::MouseMoveEvent, _, cx| {
                if let Some((start_x, start_w)) = this.sidebar_resize {
                    let delta: f32 = (event.position.x - start_x).into();
                    this.sidebar_width =
                        (start_w + delta).clamp(SIDEBAR_MIN_WIDTH, SIDEBAR_MAX_WIDTH);
                    cx.notify();
                }
            }))
            .on_mouse_up(
                gpui::MouseButton::Left,
                cx.listener(|this, _, _, _| {
                    this.sidebar_resize = None;
                }),
            )
            .child(root)
    }
}
