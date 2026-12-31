//! L2 Feature View for `glint-review`: standalone GPUI workspace with
//! findings triage, zero-intrusion rule management, and inline rule creation.

mod bottom_panel;
mod bottom_panel_views;
mod dialogs;
mod render;
mod render_findings;
mod render_progress;
mod render_rules;
mod settings_view;

pub use bottom_panel::{ReviewBottomPanel, ReviewBottomPanelCallbacks};
pub use settings_view::{
    REVIEW_SETTINGS_ITEM_ID, ReviewSettingsContributor, ReviewSettingsEvent, ReviewSettingsView,
};
use dialogs::{
    ImportSarifDialog, ImportSarifDialogEvent, PackSyncDialog, PackSyncDialogEvent,
    RuleEditorDialog, RuleEditorDialogEvent, RuleEditorSubmission,
};

use crate::ast_engine;
use crate::binding::ProjectBinding;
use crate::bridge::{
    NoopReviewBridge, ReviewAgentBridgeHandle, ReviewLlmRequest, ReviewModelOption,
};
use crate::diff_collector::{self, FileDiffContext};
use crate::engine;
use crate::fingerprint::{RepoFingerprint, resolve_repo_fingerprint};
use crate::model::{
    ReviewFinding, ReviewReport, ReviewRule, ReviewTarget, RuleEngine, RuleMetrics, RuleScope,
    Severity,
};
use crate::pack_sync;
use crate::rule_store::{ReviewAiConfig, RuleStore};
use crate::rule_wizard;
use crate::sarif::{self, ExternalScannerPreset};
use crate::storage::ReviewStorage;
use crate::validity;
use gpui::{
    AppContext, Context, Entity, EventEmitter, ScrollHandle, SharedString, Subscription, Task,
    Window,
};
use gpui_glint::components::{ShellRenderer, TextEntry, Toast, ToastHost, ToastKind};
use gpui_glint::theme::ThemePreset;
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::rc::Rc;

const SIDEBAR_MIN_WIDTH: f32 = 240.;
const SIDEBAR_MAX_WIDTH: f32 = 400.;
const AI_MAX_CONCURRENCY: usize = 4;
const AI_MAX_FILES_PER_RUN: usize = 16;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ActiveTab {
    Findings,
    Rules,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ReviewStage {
    CollectingDiff,
    PatternAndAst,
    AiSemantic,
    SavingReport,
}

#[derive(Clone, Debug)]
pub(super) struct ReviewProgress {
    pub(super) stage: ReviewStage,
    pub(super) target_label: String,
    pub(super) scanned_files: usize,
    pub(super) pattern_findings: usize,
    pub(super) ast_findings: usize,
    pub(super) ai_total: usize,
    pub(super) ai_completed: usize,
    pub(super) ai_cached: usize,
    pub(super) ai_in_flight: usize,
    pub(super) ai_current_file: Option<String>,
    pub(super) ai_findings: usize,
    pub(super) include_ai: bool,
    pub(super) ai_model_label: String,
}

#[derive(Clone, Debug)]
pub enum ReviewEvent {
    OpenFileAtLine {
        repo_root: PathBuf,
        rel_path: String,
        line: usize,
    },
    /// Opens the file's Project Diff panel (Worktree/Staged) scrolled to `line`,
    /// falling back to `OpenFileAtLine` if the file is not in the active diff.
    OpenDiffAtLine {
        repo_root: PathBuf,
        rel_path: String,
        line: usize,
        staged: bool,
    },
    /// Emitted whenever a project's active review report findings change (completed,
    /// switched project, re-validated, imported, or dismissed) so that project's
    /// Diff panel can sync inline markers.
    ReportUpdated {
        repo_root: PathBuf,
        findings: Vec<ReviewFinding>,
    },
    /// Requests opening Glint Applications (`glint-app`) pre-filtered to a CLI tool
    /// such as `golangci-lint`, `ast-grep`, or `semgrep`.
    OpenToolManager {
        tool_name: String,
    },
    /// Requests opening Workbench Settings focused on the Code Review model & thinking section.
    OpenAiSettings,
}

/// Validity status of a project's current [`ReviewReport`] against its live
/// working tree / files.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) enum ReportValidity {
    #[default]
    Valid,
    Checking,
    PartiallyStale {
        stale_count: usize,
        total_count: usize,
        reason: String,
    },
    Stale {
        reason: String,
    },
}

/// Per-project isolated review state preserved across project tab switches.
#[derive(Clone, Debug)]
struct ProjectReviewSession {
    report: Option<ReviewReport>,
    target: ReviewTarget,
    selected_finding_id: Option<String>,
    status_message: Option<String>,
    validity: ReportValidity,
    stale_finding_ids: HashSet<String>,
}

pub struct ReviewWorkspace {
    shell: Option<ShellRenderer>,
    store: RuleStore,
    bridge: ReviewAgentBridgeHandle,
    repo_root: Option<PathBuf>,
    repo_input: Entity<TextEntry>,
    rule_search_input: Entity<TextEntry>,
    pack_syncing: bool,
    fingerprint: Option<RepoFingerprint>,
    binding: Option<ProjectBinding>,
    rules: Vec<ReviewRule>,
    metrics: HashMap<String, RuleMetrics>,
    recent_runs: Vec<ReviewReport>,
    target: ReviewTarget,
    include_ai: bool,
    ai_config: ReviewAiConfig,
    ai_model_options: Vec<ReviewModelOption>,
    active_tab: ActiveTab,
    severity_filter: Option<Severity>,
    rule_engine_filter: Option<RuleEngine>,
    selected_finding_id: Option<String>,
    selected_rule_id: Option<String>,
    rule_dialog: Option<(Entity<RuleEditorDialog>, Subscription)>,
    sarif_dialog: Option<(Entity<ImportSarifDialog>, Subscription)>,
    pack_dialog: Option<(Entity<PackSyncDialog>, Subscription)>,
    report: Option<ReviewReport>,
    report_validity: ReportValidity,
    stale_finding_ids: HashSet<String>,
    project_sessions: HashMap<PathBuf, ProjectReviewSession>,
    running: bool,
    running_repo_root: Option<PathBuf>,
    progress: Option<ReviewProgress>,
    status_message: Option<String>,
    sidebar_width: f32,
    sidebar_resize: Option<(gpui::Pixels, f32)>,
    sidebar_scroll: ScrollHandle,
    main_scroll: ScrollHandle,
    detail_scroll: ScrollHandle,
    toasts: Entity<ToastHost>,
    _review_task: Option<Task<()>>,
    _validity_task: Option<Task<()>>,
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
        let repo_input = cx.new(|cx| {
            TextEntry::new(cx, "本地 Git 仓库路径，例如 D:\\Workspace\\...", "")
        });
        let rule_search_input = cx.new(|cx| {
            TextEntry::new(cx, "搜索规则 ID、标题、路径 glob...", "")
        });
        let search_sub = cx.observe(&rule_search_input, |_, _, cx| cx.notify());
        let toasts = cx.new(|_| ToastHost::new());
        let ai_config = store.load_ai_config();
        let default_model_opt = ReviewModelOption {
            value: String::new(),
            label: "跟随当前对话模型".to_owned(),
            short_label: "默认模型".to_owned(),
        };
        let metrics = ReviewStorage::open(&store.db_path())
            .map(|db| db.all_metrics())
            .unwrap_or_default();
        let rules = crate::rule_parser::builtin_rules();
        Self {
            shell,
            store,
            bridge: Rc::new(NoopReviewBridge),
            repo_root: None,
            repo_input,
            rule_search_input,
            pack_syncing: false,
            fingerprint: None,
            binding: None,
            rules,
            metrics,
            recent_runs: Vec::new(),
            target: ReviewTarget::WorkingTree,
            include_ai: true,
            ai_config,
            ai_model_options: vec![default_model_opt],
            active_tab: ActiveTab::Findings,
            severity_filter: None,
            rule_engine_filter: None,
            selected_finding_id: None,
            selected_rule_id: None,
            rule_dialog: None,
            sarif_dialog: None,
            pack_dialog: None,
            report: None,
            report_validity: ReportValidity::Valid,
            stale_finding_ids: HashSet::new(),
            project_sessions: HashMap::new(),
            running: false,
            running_repo_root: None,
            progress: None,
            status_message: None,
            sidebar_width: 248.,
            sidebar_resize: None,
            sidebar_scroll: ScrollHandle::new(),
            main_scroll: ScrollHandle::new(),
            detail_scroll: ScrollHandle::new(),
            toasts,
            _review_task: None,
            _validity_task: None,
            _aux_task: None,
            _subscriptions: vec![search_sub],
        }
    }

    pub(super) fn theme(&self, cx: &gpui::App) -> ThemePreset {
        gpui_glint::theme::active_theme(cx)
    }

    pub(super) fn is_running_for_active_repo(&self) -> bool {
        self.running && self.running_repo_root == self.repo_root
    }

    /// Active (non-stale) findings for the currently selected project.
    pub fn active_findings(&self) -> Vec<ReviewFinding> {
        if matches!(self.report_validity, ReportValidity::Stale { .. }) {
            return Vec::new();
        }
        self.report
            .as_ref()
            .map(|r| {
                r.findings
                    .iter()
                    .filter(|f| !self.stale_finding_ids.contains(&f.id))
                    .cloned()
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Returns `(is_running, valid_findings_count)` for the active project.
    pub fn status_summary(&self) -> (bool, usize) {
        self.status_summary_for(self.repo_root.as_deref())
    }

    /// Returns `(is_running, valid_findings_count)` strictly isolated to `root`.
    pub fn status_summary_for(&self, root: Option<&Path>) -> (bool, usize) {
        let Some(root) = root else {
            return (false, 0);
        };
        if self.repo_root.as_deref() == Some(root) {
            let running = self.is_running_for_active_repo();
            let count = if matches!(self.report_validity, ReportValidity::Stale { .. }) {
                0
            } else {
                self.report
                    .as_ref()
                    .map(|r| {
                        r.findings
                            .iter()
                            .filter(|f| !self.stale_finding_ids.contains(&f.id))
                            .count()
                    })
                    .unwrap_or(0)
            };
            return (running, count);
        }
        let running = self.running && self.running_repo_root.as_deref() == Some(root);
        let count = self
            .project_sessions
            .get(root)
            .map(|session| {
                if matches!(session.validity, ReportValidity::Stale { .. }) {
                    0
                } else {
                    session
                        .report
                        .as_ref()
                        .map(|r| {
                            r.findings
                                .iter()
                                .filter(|f| !session.stale_finding_ids.contains(&f.id))
                                .count()
                        })
                        .unwrap_or(0)
                }
            })
            .unwrap_or(0);
        (running, count)
    }

    pub fn open_rules_tab(&mut self, cx: &mut Context<Self>) {
        self.active_tab = ActiveTab::Rules;
        self.reload_rules(cx);
        cx.notify();
    }

    fn save_active_session(&mut self) {
        if let Some(root) = self.repo_root.clone() {
            self.project_sessions.insert(
                root,
                ProjectReviewSession {
                    report: self.report.clone(),
                    target: self.target.clone(),
                    selected_finding_id: self.selected_finding_id.clone(),
                    status_message: self.status_message.clone(),
                    validity: self.report_validity.clone(),
                    stale_finding_ids: self.stale_finding_ids.clone(),
                },
            );
        }
    }

    fn emit_active_report_updated(&self, cx: &mut Context<Self>) {
        if let Some(repo_root) = self.repo_root.clone() {
            cx.emit(ReviewEvent::ReportUpdated {
                repo_root,
                findings: self.active_findings(),
            });
        }
    }

    /// Clear the active project's current review report (e.g. after it became stale).
    pub(super) fn clear_active_report(&mut self, cx: &mut Context<Self>) {
        self.report = None;
        self.selected_finding_id = None;
        self.report_validity = ReportValidity::Valid;
        self.stale_finding_ids.clear();
        self.status_message = None;
        self.save_active_session();
        self.emit_active_report_updated(cx);
        cx.notify();
    }

    /// Asynchronously check whether the active project's current report still
    /// matches its working tree / files on disk.
    pub fn check_active_report_validity(&mut self, cx: &mut Context<Self>) {
        if self.is_running_for_active_repo() {
            return;
        }
        let Some(root) = self.repo_root.clone() else {
            return;
        };
        let Some(report) = self.report.clone() else {
            self.report_validity = ReportValidity::Valid;
            self.stale_finding_ids.clear();
            return;
        };
        if report.findings.is_empty() {
            self.report_validity = ReportValidity::Valid;
            self.stale_finding_ids.clear();
            return;
        }
        let run_id = report.run_id.clone();
        let target = validity::infer_target_from_label(&report.target_label);
        self.report_validity = ReportValidity::Checking;
        cx.notify();

        let check_root = root.clone();
        let work = cx.background_executor().spawn(async move {
            validity::check_report_validity(&check_root, &report, &target)
        });
        self._validity_task = Some(cx.spawn(async move |weak, cx| {
            let outcome = work.await;
            let _ = weak.update(cx, |this, cx| {
                if this.repo_root.as_ref() != Some(&root)
                    || this.report.as_ref().map(|r| r.run_id.as_str()) != Some(run_id.as_str())
                {
                    return;
                }
                let total_count = this.report.as_ref().map(|r| r.findings.len()).unwrap_or(0);
                let stale_count = outcome.stale_finding_ids.len();
                this.stale_finding_ids = outcome.stale_finding_ids;
                this.report_validity = if stale_count == 0 {
                    ReportValidity::Valid
                } else if outcome.valid_finding_ids.is_empty() {
                    ReportValidity::Stale {
                        reason: outcome
                            .reason
                            .unwrap_or_else(|| "对应工作区代码已变更，上次审查结果已失效".to_owned()),
                    }
                } else {
                    ReportValidity::PartiallyStale {
                        stale_count,
                        total_count,
                        reason: outcome.reason.unwrap_or_else(|| {
                            format!("{stale_count} / {total_count} 处问题对应代码已变更")
                        }),
                    }
                };
                this.save_active_session();
                this.emit_active_report_updated(cx);
                cx.notify();
            });
        }));
    }

    pub fn set_bridge(&mut self, bridge: ReviewAgentBridgeHandle, cx: &mut Context<Self>) {
        self.bridge = bridge;
        self.refresh_ai_models(cx);
        if self.repo_root.is_none()
            && let Some(active) = self.bridge.active_project_root(cx)
        {
            self.set_repo_root(active, cx);
        }
    }

    pub(super) fn refresh_ai_models(&mut self, cx: &mut Context<Self>) {
        let bridged = self.bridge.available_review_models(cx);
        let mut opts = if bridged.iter().any(|o| o.value.is_empty()) {
            Vec::with_capacity(bridged.len())
        } else {
            vec![ReviewModelOption {
                value: String::new(),
                label: "跟随当前对话模型".to_owned(),
                short_label: "默认模型".to_owned(),
            }]
        };
        opts.extend(bridged);
        self.ai_model_options = opts;
    }

    pub fn set_ai_config(&mut self, config: ReviewAiConfig, cx: &mut Context<Self>) {
        self.ai_config = config;
        self.refresh_ai_models(cx);
        cx.notify();
    }

    pub fn reload_ai_config(&mut self, cx: &mut Context<Self>) {
        self.ai_config = self.store.load_ai_config();
        self.refresh_ai_models(cx);
        cx.notify();
    }

    pub(super) fn open_ai_settings(&mut self, cx: &mut Context<Self>) {
        cx.emit(ReviewEvent::OpenAiSettings);
    }

    pub(super) fn active_ai_model_short_label(&self) -> String {
        let current = self.ai_config.model.as_deref().unwrap_or("");
        if let Some(opt) = self.ai_model_options.iter().find(|o| o.value == current) {
            return opt.short_label.clone();
        }
        if current.is_empty() {
            "默认模型".to_owned()
        } else {
            current
                .split_once("::")
                .map(|(_, m)| m)
                .or_else(|| current.split_once('/').map(|(_, m)| m))
                .unwrap_or(current)
                .to_owned()
        }
    }

    pub(super) fn active_ai_model_progress_label(&self) -> String {
        format!(
            "{} · 思考:{}",
            self.active_ai_model_short_label(),
            self.ai_config.thinking_label()
        )
    }

    /// Syncs the active project root from Projects when the user opens Review.
    pub fn sync_active_project(&mut self, cx: &mut Context<Self>) {
        if let Some(active) = self.bridge.active_project_root(cx) {
            if self.repo_root.as_ref() != Some(&active) {
                self.set_repo_root(active, cx);
            } else {
                self.reload_rules(cx);
            }
        }
    }

    pub fn set_repo_root(&mut self, root: PathBuf, cx: &mut Context<Self>) {
        if self.repo_root.as_ref() == Some(&root) {
            if self.report.is_some() && !self.is_running_for_active_repo() {
                self.check_active_report_validity(cx);
            }
            return;
        }
        // Persist current project's review session before switching.
        self.save_active_session();
        self._validity_task = None;

        let display = gpui_glint::paths::display_path(&root);
        self.repo_input
            .update(cx, |e, cx| e.set_value(display, cx));
        let fp = resolve_repo_fingerprint(&root);
        let binding = self.store.load_binding(&fp).ok();
        let resolved = binding
            .as_ref()
            .map(|b| self.store.resolve_rules(&fp, b, &[]))
            .unwrap_or_else(crate::rule_parser::builtin_rules);
        self.repo_root = Some(root.clone());
        self.fingerprint = Some(fp);
        self.binding = binding;
        self.rules = resolved;
        self.refresh_metrics();

        // Restore isolated session for `root`, or hydrate from its latest persisted run.
        if let Some(session) = self.project_sessions.get(&root).cloned() {
            self.report = session.report;
            self.target = session.target;
            self.selected_finding_id = session.selected_finding_id;
            self.status_message = session.status_message;
            self.report_validity = session.validity;
            self.stale_finding_ids = session.stale_finding_ids;
        } else if let Some(latest) = self.recent_runs.first().cloned() {
            self.target = validity::infer_target_from_label(&latest.target_label);
            self.selected_finding_id = latest.findings.first().map(|f| f.id.clone());
            self.status_message = Some(format!(
                "已恢复上次记录：扫描 {} 个文件，{} 处问题",
                latest.scanned_files,
                latest.findings.len()
            ));
            self.report_validity = ReportValidity::Valid;
            self.stale_finding_ids.clear();
            self.report = Some(latest);
        } else {
            self.report = None;
            self.target = ReviewTarget::WorkingTree;
            self.selected_finding_id = None;
            self.status_message = None;
            self.report_validity = ReportValidity::Valid;
            self.stale_finding_ids.clear();
        }
        self.severity_filter = None;
        self.emit_active_report_updated(cx);
        if self.report.is_some() && !self.is_running_for_active_repo() {
            self.check_active_report_validity(cx);
        }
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

    fn cancel_review(&mut self, cx: &mut Context<Self>) {
        if !self.running {
            return;
        }
        self._review_task = None;
        self.running = false;
        self.running_repo_root = None;
        self.progress = None;
        self.status_message = Some("已取消本次代码审查".to_owned());
        self.show_toast(ToastKind::Info, "已取消本次代码审查", cx);
        cx.notify();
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
        // Pick up any external repo rules added since the last load.
        self.reload_rules(cx);
        let binding = self.binding.clone().unwrap_or_default();
        let rules = self.rules.clone();
        let target = self.target.clone();
        let include_ai = self.include_ai;
        let ai_model_override = self.ai_config.model.clone();
        let ai_thinking = (self.ai_config.thinking != "default")
            .then(|| self.ai_config.thinking.clone());
        let ai_model_label = self.active_ai_model_progress_label();
        let db_path = self.store.db_path();
        let bridge = self.bridge.clone();

        let target_label = target.label();
        let run_root = root.clone();
        self.running = true;
        self.running_repo_root = Some(run_root.clone());
        self.active_tab = ActiveTab::Findings;
        self.progress = Some(ReviewProgress {
            stage: ReviewStage::CollectingDiff,
            target_label: target_label.clone(),
            scanned_files: 0,
            pattern_findings: 0,
            ast_findings: 0,
            ai_total: 0,
            ai_completed: 0,
            ai_cached: 0,
            ai_in_flight: 0,
            ai_current_file: None,
            ai_findings: 0,
            include_ai,
            ai_model_label,
        });
        self.status_message = Some(format!("步骤 1/4 · 正在收集 {} ...", target_label));
        cx.notify();

        let repo_key = fp.key.clone();
        let filter_mode = binding.rules.diff_filter_mode;
        let extra_ignores = binding.ignore.paths.clone();
        let read_agent_docs = binding.rules.read_repo_agent_docs;
        let bg = cx.background_executor().clone();

        self._review_task = Some(cx.spawn(async move |weak, cx| {
            // Step 1: Collect Git diffs
            let diff_root = root.clone();
            let diff_target = target.clone();
            let diff_ignores = extra_ignores.clone();
            let files = match bg
                .spawn(async move {
                    diff_collector::collect_diffs(&diff_root, &diff_target, &diff_ignores)
                })
                .await
            {
                Ok(v) => v,
                Err(err) => {
                    let _ = weak.update(cx, |this, cx| {
                        this.running = false;
                        this.running_repo_root = None;
                        this.progress = None;
                        this.status_message = Some(format!("审查失败：{err}"));
                        this.show_toast(ToastKind::Error, err, cx);
                        cx.notify();
                    });
                    return;
                }
            };

            let scanned_files = files.len();
            let _ = weak.update(cx, |this, cx| {
                if let Some(prog) = &mut this.progress {
                    prog.stage = ReviewStage::PatternAndAst;
                    prog.scanned_files = scanned_files;
                }
                this.status_message = Some(format!(
                    "步骤 2/4 · Pattern & AST 静态扫描中（{} 个文件）...",
                    scanned_files
                ));
                cx.notify();
            });

            // Step 2: Run deterministic Pattern & AST rules + Hunk AI cache lookup
            let scan_root = root.clone();
            let scan_rules = rules.clone();
            let scan_db_path = db_path.clone();
            let scan_repo_key = repo_key.clone();
            let scan_model_override = ai_model_override.clone();
            let scan_thinking = ai_thinking.clone();
            let (
                applied_pattern,
                applied_ast,
                applied_ai,
                pattern_finding_count,
                ast_finding_count,
                ai_cached_files,
                ai_cached_findings,
                ai_cached_model,
                mut findings,
                ai_jobs,
                suppressed,
                ast_notice,
            ) = bg
                .spawn(async move {
                    let storage = ReviewStorage::open(&scan_db_path).ok();
                    let suppressed: HashSet<String> = storage
                        .as_ref()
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
                    let mut ai_jobs: Vec<(FileDiffContext, Vec<ReviewRule>, String, String, String)> =
                        Vec::new();
                    let mut applied_ai_ids = HashSet::new();
                    let mut ai_cached_files = 0usize;
                    let mut ai_cached_findings = 0usize;
                    let mut ai_cached_model: Option<String> = None;

                    let compiled_rules = engine::CompiledRuleSet::new(&scan_rules);
                    for file in &files {
                        let dispatched = compiled_rules.dispatch_for_file(file);
                        for r in &dispatched.pattern_rules {
                            applied_pattern_ids.insert(r.rule().id.clone());
                        }
                        for f in compiled_rules.run_pattern_rules(
                            file,
                            &dispatched.pattern_rules,
                            filter_mode,
                        ) {
                            if !suppressed.contains(&f.fingerprint) {
                                findings.push(f);
                            }
                        }
                        for r in dispatched.ast_rules {
                            if applied_ast_ids.insert(r.id.clone()) {
                                matched_ast_rules.push(r.clone());
                            }
                        }
                        let ai_rules = dispatched.ai_rules;
                        if include_ai && !ai_rules.is_empty() {
                            for r in &ai_rules {
                                applied_ai_ids.insert(r.id.clone());
                            }
                            let (sys, usr) = engine::build_ai_review_prompt(
                                file,
                                &ai_rules,
                                repo_guidelines.as_deref(),
                            );
                            let cache_key = engine::ai_hunk_cache_key(
                                &scan_repo_key,
                                file,
                                filter_mode,
                                &sys,
                                &usr,
                                scan_model_override.as_deref(),
                                scan_thinking.as_deref(),
                            );
                            if let Some((cached_model, cached_items)) = storage
                                .as_ref()
                                .and_then(|db| db.get_ai_hunk_cache(&cache_key))
                            {
                                ai_cached_files += 1;
                                ai_cached_model = Some(cached_model);
                                for f in cached_items {
                                    if !suppressed.contains(&f.fingerprint) {
                                        findings.push(f);
                                        ai_cached_findings += 1;
                                    }
                                }
                            } else {
                                let owned_rules: Vec<ReviewRule> =
                                    ai_rules.into_iter().cloned().collect();
                                ai_jobs.push((file.clone(), owned_rules, sys, usr, cache_key));
                            }
                        }
                    }

                    let pattern_finding_count = findings.len().saturating_sub(ai_cached_findings);
                    let mut ast_finding_count = 0usize;
                    let mut ast_notice: Option<String> = None;
                    if !matched_ast_rules.is_empty() {
                        let ast_refs: Vec<&ReviewRule> = matched_ast_rules.iter().collect();
                        let (ast_findings, notice) = ast_engine::run_ast_grep_rules(
                            &scan_root,
                            &files,
                            &ast_refs,
                            filter_mode,
                        );
                        ast_notice = notice;
                        for f in ast_findings {
                            if !suppressed.contains(&f.fingerprint) {
                                findings.push(f);
                                ast_finding_count += 1;
                            }
                        }
                    }

                    (
                        applied_pattern_ids.len(),
                        applied_ast_ids.len(),
                        applied_ai_ids.len(),
                        pattern_finding_count,
                        ast_finding_count,
                        ai_cached_files,
                        ai_cached_findings,
                        ai_cached_model,
                        findings,
                        ai_jobs,
                        suppressed,
                        ast_notice,
                    )
                })
                .await;

            // Step 3: File-level parallel AI semantic review (sliding window concurrency)
            let mut ai_model_used: Option<String> = ai_cached_model;
            let mut ai_error: Option<String> = None;
            let uncached_jobs: Vec<_> = if include_ai {
                ai_jobs.into_iter().take(AI_MAX_FILES_PER_RUN).collect()
            } else {
                Vec::new()
            };
            let ai_total = if include_ai {
                ai_cached_files + uncached_jobs.len()
            } else {
                0
            };
            let mut ai_completed = ai_cached_files;
            let mut ai_findings_count = ai_cached_findings;

            let _ = weak.update(cx, |this, cx| {
                if let Some(prog) = &mut this.progress {
                    prog.pattern_findings = pattern_finding_count;
                    prog.ast_findings = ast_finding_count;
                    prog.ai_total = ai_total;
                    prog.ai_completed = ai_completed;
                    prog.ai_cached = ai_cached_files;
                    prog.ai_findings = ai_findings_count;
                    if !uncached_jobs.is_empty() {
                        prog.stage = ReviewStage::AiSemantic;
                    }
                }
                cx.notify();
            });

            if include_ai && !uncached_jobs.is_empty() {
                let mut pending: VecDeque<(usize, FileDiffContext, Vec<ReviewRule>, String, String, String)> =
                    uncached_jobs
                        .into_iter()
                        .enumerate()
                        .map(|(id, (f, rules, sys, usr, key))| (id, f, rules, sys, usr, key))
                        .collect();
                let (done_tx, done_rx) = async_channel::unbounded::<(
                    usize,
                    Result<crate::bridge::ReviewLlmResponse, String>,
                )>();
                let mut in_flight_meta: HashMap<usize, (FileDiffContext, Vec<ReviewRule>, String)> =
                    HashMap::new();
                let mut in_flight_tasks: HashMap<usize, Task<()>> = HashMap::new();

                let fill_slots =
                    |pending: &mut VecDeque<(
                        usize,
                        FileDiffContext,
                        Vec<ReviewRule>,
                        String,
                        String,
                        String,
                    )>,
                     in_flight_meta: &mut HashMap<usize, (FileDiffContext, Vec<ReviewRule>, String)>,
                     in_flight_tasks: &mut HashMap<usize, Task<()>>,
                     ai_error: &mut Option<String>,
                     cx: &mut gpui::AsyncApp| {
                        while in_flight_tasks.len() < AI_MAX_CONCURRENCY {
                            let Some((job_id, file, matched_rules, sys, usr, cache_key)) =
                                pending.pop_front()
                            else {
                                break;
                            };
                            let job_res = weak
                                .update(cx, |_, cx| {
                                    bridge.complete_review_prompt(
                                        ReviewLlmRequest {
                                            system_prompt: sys,
                                            user_prompt: usr,
                                            model_override: ai_model_override.clone(),
                                            thinking: ai_thinking.clone(),
                                        },
                                        cx,
                                    )
                                })
                                .ok();
                            match job_res {
                                Some(Ok(job)) => {
                                    let tx = done_tx.clone();
                                    let task = bg.spawn(async move {
                                        let res = job.result().await;
                                        let _ = tx.send((job_id, res)).await;
                                    });
                                    in_flight_meta.insert(job_id, (file, matched_rules, cache_key));
                                    in_flight_tasks.insert(job_id, task);
                                }
                                Some(Err(err)) => {
                                    *ai_error = Some(err);
                                    pending.clear();
                                    break;
                                }
                                None => {
                                    pending.clear();
                                    break;
                                }
                            }
                        }
                    };

                fill_slots(
                    &mut pending,
                    &mut in_flight_meta,
                    &mut in_flight_tasks,
                    &mut ai_error,
                    cx,
                );

                while !in_flight_tasks.is_empty() {
                    let active_paths: Vec<String> = in_flight_meta
                        .values()
                        .map(|(f, _, _)| f.rel_path.clone())
                        .collect();
                    let active_summary = active_paths.join(" · ");
                    let in_flight_count = in_flight_tasks.len();
                    let _ = weak.update(cx, |this, cx| {
                        if let Some(prog) = &mut this.progress {
                            prog.stage = ReviewStage::AiSemantic;
                            prog.ai_completed = ai_completed;
                            prog.ai_cached = ai_cached_files;
                            prog.ai_in_flight = in_flight_count;
                            prog.ai_current_file = Some(active_summary.clone());
                            prog.ai_findings = ai_findings_count;
                        }
                        this.status_message = Some(format!(
                            "步骤 3/4 · AI 并行审查中 ({}/{}，{} 路并发)：{}",
                            ai_completed, ai_total, in_flight_count, active_summary
                        ));
                        cx.notify();
                    });

                    let Ok((job_id, res)) = done_rx.recv().await else {
                        break;
                    };
                    in_flight_tasks.remove(&job_id);
                    let Some((file, matched_rules, cache_key)) = in_flight_meta.remove(&job_id)
                    else {
                        continue;
                    };

                    match res {
                        Ok(resp) => {
                            ai_model_used = Some(resp.model_used.clone());
                            let rule_refs: Vec<&ReviewRule> = matched_rules.iter().collect();
                            let verified = engine::parse_and_verify_ai_findings(
                                &resp.content,
                                &file,
                                &rule_refs,
                                filter_mode,
                            );

                            // Persist verified findings to SQLite Hunk cache asynchronously.
                            let cache_db = db_path.clone();
                            let cache_repo = repo_key.clone();
                            let cache_file = file.rel_path.clone();
                            let cache_model = resp.model_used;
                            let cache_findings = verified.clone();
                            bg.spawn(async move {
                                if let Ok(db) = ReviewStorage::open(&cache_db) {
                                    let _ = db.put_ai_hunk_cache(
                                        &cache_key,
                                        &cache_repo,
                                        &cache_file,
                                        &cache_model,
                                        &cache_findings,
                                    );
                                }
                            })
                            .detach();

                            for f in verified {
                                if !suppressed.contains(&f.fingerprint) {
                                    findings.push(f);
                                    ai_findings_count += 1;
                                }
                            }
                            ai_completed += 1;
                            let _ = weak.update(cx, |this, cx| {
                                if let Some(prog) = &mut this.progress {
                                    prog.ai_completed = ai_completed;
                                    prog.ai_findings = ai_findings_count;
                                    prog.ai_in_flight = in_flight_tasks.len();
                                }
                                cx.notify();
                            });

                            fill_slots(
                                &mut pending,
                                &mut in_flight_meta,
                                &mut in_flight_tasks,
                                &mut ai_error,
                                cx,
                            );
                        }
                        Err(err) => {
                            ai_error = Some(err);
                            pending.clear();
                            in_flight_tasks.clear();
                            break;
                        }
                    }
                }
            }

            // Step 4: Sort, persist & finalize
            let _ = weak.update(cx, |this, cx| {
                if let Some(prog) = &mut this.progress {
                    prog.stage = ReviewStage::SavingReport;
                    prog.ai_current_file = None;
                    prog.ai_in_flight = 0;
                    prog.ai_findings = ai_findings_count;
                }
                this.status_message = Some("步骤 4/4 · 正在汇总审查结果并写入本地记录...".to_owned());
                cx.notify();
            });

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
                this.running_repo_root = None;
                this.progress = None;
                let summary = format!(
                    "完成：扫描 {} 个文件，发现 {} 处问题",
                    report.scanned_files,
                    report.findings.len()
                );
                let updated_findings = report.findings.clone();
                let first_id = report.findings.first().map(|f| f.id.clone());
                let target_used = validity::infer_target_from_label(&report.target_label);
                // Always store into the owning project's isolated session.
                this.project_sessions.insert(
                    run_root.clone(),
                    ProjectReviewSession {
                        report: Some(report.clone()),
                        target: target_used,
                        selected_finding_id: first_id.clone(),
                        status_message: Some(summary.clone()),
                        validity: ReportValidity::Valid,
                        stale_finding_ids: HashSet::new(),
                    },
                );
                if this.repo_root.as_ref() == Some(&run_root) {
                    this.selected_finding_id = first_id;
                    this.status_message = Some(summary.clone());
                    this.report = Some(report);
                    this.report_validity = ReportValidity::Valid;
                    this.stale_finding_ids.clear();
                    this.refresh_metrics();
                }
                this.show_toast(ToastKind::Success, summary, cx);
                cx.emit(ReviewEvent::ReportUpdated {
                    repo_root: run_root.clone(),
                    findings: updated_findings,
                });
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
        self.report_validity = ReportValidity::Valid;
        self.stale_finding_ids.clear();
        self.active_tab = ActiveTab::Findings;
        self.refresh_metrics();
        self.save_active_session();
        self.emit_active_report_updated(cx);
        let msg = format!("{source_label} 导入完成：按 Diff 过滤后新增 {added} 条问题");
        self.status_message = Some(msg.clone());
        self.show_toast(ToastKind::Success, msg, cx);
        cx.notify();
    }

    fn import_sarif_from_path(&mut self, raw_path: String, cx: &mut Context<Self>) {
        if self.running {
            return;
        }
        let Some(root) = self.repo_root.clone() else {
            self.show_toast(ToastKind::Warning, "请先选择或输入本地 Git 仓库路径", cx);
            return;
        };
        let raw_path = raw_path.trim().to_owned();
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
        let tool_query = match preset {
            ExternalScannerPreset::CargoClippy => "rust".to_owned(),
            ExternalScannerPreset::GolangciLint => "golangci-lint".to_owned(),
            ExternalScannerPreset::Semgrep => "semgrep".to_owned(),
        };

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
                        this.status_message = Some(format!("{label} 执行失败"));
                        let weak_jump = cx.entity().downgrade();
                        let tool_jump = tool_query.clone();
                        this.toasts.update(cx, |t, cx| {
                            t.push(
                                Toast::new(err)
                                    .kind(ToastKind::Error)
                                    .duration(Some(std::time::Duration::from_secs(8)))
                                    .action(
                                        format!("前往应用管理安装/修复 {tool_query} →"),
                                        move |_, cx| {
                                            let _ = weak_jump.update(cx, |this, cx| {
                                                this.open_tool_manager(tool_jump.clone(), cx);
                                            });
                                        },
                                    ),
                                cx,
                            );
                        });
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

    pub(super) fn copy_filtered_findings(&mut self, cx: &mut Context<Self>) -> usize {
        let Some(report) = &self.report else {
            return 0;
        };
        let filtered: Vec<&ReviewFinding> = report
            .findings
            .iter()
            .filter(|f| self.severity_filter.is_none_or(|s| f.severity == s))
            .collect();
        if filtered.is_empty() {
            self.show_toast(ToastKind::Info, "当前没有可复制的审查问题", cx);
            return 0;
        }
        let active: Vec<&ReviewFinding> = filtered
            .iter()
            .copied()
            .filter(|f| !self.stale_finding_ids.contains(&f.id))
            .collect();
        let to_copy = if active.is_empty() { filtered } else { active };
        let count = to_copy.len();
        let repo_name = self.fingerprint.as_ref().map(|fp| fp.display_name.as_str());
        let markdown =
            crate::model::format_findings_markdown(repo_name, &report.target_label, &to_copy);
        cx.write_to_clipboard(gpui::ClipboardItem::new_string(markdown));
        let msg = format!("已复制 {count} 条审查问题（可直接粘贴给 AI 批量修复）");
        self.status_message = Some(msg.clone());
        self.show_toast(ToastKind::Success, msg, cx);
        cx.notify();
        count
    }

    fn open_finding_in_editor(&mut self, finding: &ReviewFinding, cx: &mut Context<Self>) {
        let Some(repo_root) = self.repo_root.clone() else {
            return;
        };
        cx.emit(ReviewEvent::OpenFileAtLine {
            repo_root,
            rel_path: finding.file_path.clone(),
            line: finding.line,
        });
    }

    fn open_finding_in_diff(&mut self, finding: &ReviewFinding, cx: &mut Context<Self>) {
        let Some(repo_root) = self.repo_root.clone() else {
            return;
        };
        let staged = matches!(self.target, ReviewTarget::Staged);
        cx.emit(ReviewEvent::OpenDiffAtLine {
            repo_root,
            rel_path: finding.file_path.clone(),
            line: finding.line,
            staged,
        });
    }

    fn open_tool_manager(&mut self, tool_name: impl Into<String>, cx: &mut Context<Self>) {
        cx.emit(ReviewEvent::OpenToolManager {
            tool_name: tool_name.into(),
        });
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
        self.stale_finding_ids.remove(&finding.id);
        self.save_active_session();
        self.emit_active_report_updated(cx);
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
            .send_finding_to_agent(self.repo_root.clone(), title, body, window, cx);
    }

    fn mount_rule_dialog(&mut self, dialog: Entity<RuleEditorDialog>, cx: &mut Context<Self>) {
        let sub = cx.subscribe(&dialog, |this, _, event: &RuleEditorDialogEvent, cx| match event {
            RuleEditorDialogEvent::Close => {
                this.rule_dialog = None;
                cx.notify();
            }
            RuleEditorDialogEvent::GenerateAi {
                prompt,
                preferred_engine,
            } => {
                this.generate_rule_with_ai(prompt.clone(), *preferred_engine, cx);
            }
            RuleEditorDialogEvent::Submit(submission) => {
                this.submit_rule_editor(submission.clone(), cx);
            }
        });
        self.rule_dialog = Some((dialog, sub));
        self.active_tab = ActiveTab::Rules;
        cx.notify();
    }

    fn open_new_rule_form(&mut self, cx: &mut Context<Self>) {
        let default_project = self.fingerprint.is_some();
        let dialog = cx.new(|cx| RuleEditorDialog::new_create(default_project, cx));
        self.mount_rule_dialog(dialog, cx);
    }

    fn open_edit_rule_form(&mut self, rule: &ReviewRule, cx: &mut Context<Self>) {
        let has_fp = self.fingerprint.is_some();
        let rule_clone = rule.clone();
        let dialog = cx.new(|cx| RuleEditorDialog::new_edit(&rule_clone, has_fp, cx));
        self.mount_rule_dialog(dialog, cx);
    }

    pub(super) fn open_sarif_dialog(&mut self, cx: &mut Context<Self>) {
        let running = self.running;
        let dialog = cx.new(|cx| ImportSarifDialog::new(running, cx));
        let sub = cx.subscribe(&dialog, |this, _, event: &ImportSarifDialogEvent, cx| match event {
            ImportSarifDialogEvent::Close => {
                this.sarif_dialog = None;
                cx.notify();
            }
            ImportSarifDialogEvent::RunPreset(preset) => {
                this.sarif_dialog = None;
                this.run_external_preset(*preset, cx);
            }
            ImportSarifDialogEvent::ImportFile(path) => {
                this.sarif_dialog = None;
                this.import_sarif_from_path(path.clone(), cx);
            }
            ImportSarifDialogEvent::OpenToolManager(tool) => {
                this.sarif_dialog = None;
                this.open_tool_manager(tool.clone(), cx);
            }
        });
        self.sarif_dialog = Some((dialog, sub));
        cx.notify();
    }

    pub(super) fn open_pack_dialog(&mut self, cx: &mut Context<Self>) {
        let syncing = self.pack_syncing;
        let packs = self
            .binding
            .as_ref()
            .map(|b| b.rules.subscribed_packs.clone())
            .unwrap_or_default();
        let dialog = cx.new(|cx| PackSyncDialog::new(syncing, packs, cx));
        let sub = cx.subscribe(&dialog, |this, _, event: &PackSyncDialogEvent, cx| match event {
            PackSyncDialogEvent::Close => {
                this.pack_dialog = None;
                cx.notify();
            }
            PackSyncDialogEvent::Subscribe(url) => {
                this.subscribe_pack_url(url.clone(), cx);
            }
            PackSyncDialogEvent::SyncPack(pack_name) => {
                this.sync_subscribed_pack(pack_name.clone(), cx);
            }
            PackSyncDialogEvent::Unsubscribe(pack_name) => {
                this.unsubscribe_pack(pack_name, cx);
            }
        });
        self.pack_dialog = Some((dialog, sub));
        cx.notify();
    }

    fn sync_pack_dialog_state(&self, cx: &mut Context<Self>) {
        if let Some((dialog, _)) = &self.pack_dialog {
            let syncing = self.pack_syncing;
            let packs = self
                .binding
                .as_ref()
                .map(|b| b.rules.subscribed_packs.clone())
                .unwrap_or_default();
            dialog.update(cx, |d, cx| {
                d.set_syncing(syncing, cx);
                d.set_packs(packs, cx);
            });
        }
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

    fn generate_rule_with_ai(
        &mut self,
        desc: String,
        preferred: RuleEngine,
        cx: &mut Context<Self>,
    ) {
        let (sys, usr) = rule_wizard::build_rule_generation_prompt(&desc, preferred);
        let job_res = self.bridge.complete_review_prompt(
            ReviewLlmRequest {
                system_prompt: sys,
                user_prompt: usr,
                model_override: self.ai_config.model.clone(),
                thinking: (self.ai_config.thinking != "default")
                    .then(|| self.ai_config.thinking.clone()),
            },
            cx,
        );
        match job_res {
            Ok(job) => {
                self._aux_task = Some(cx.spawn(async move |weak, cx| {
                    let result = job.result().await;
                    let _ = weak.update(cx, |this, cx| {
                        let Some(dialog) =
                            this.rule_dialog.as_ref().map(|(d, _)| d.clone())
                        else {
                            return;
                        };
                        match result.and_then(|resp| {
                            rule_wizard::parse_generated_rule_response(&resp.content, preferred)
                        }) {
                            Ok(generated) => {
                                dialog.update(cx, |d, cx| d.apply_generated_draft(generated, cx));
                                this.show_toast(
                                    ToastKind::Success,
                                    "已生成规则草稿，确认后点击「保存规则」即可生效",
                                    cx,
                                );
                            }
                            Err(err) => {
                                dialog.update(cx, |d, cx| {
                                    d.set_ai_generating(false, cx);
                                    d.set_error(Some(err), cx);
                                });
                            }
                        }
                        cx.notify();
                    });
                }));
            }
            Err(err) => {
                if let Some((dialog, _)) = &self.rule_dialog {
                    dialog.update(cx, |d, cx| {
                        d.set_ai_generating(false, cx);
                        d.set_error(Some(err), cx);
                    });
                }
                cx.notify();
            }
        }
    }

    fn subscribe_pack_url(&mut self, url: String, cx: &mut Context<Self>) {
        if self.pack_syncing {
            return;
        }
        let Some(fp) = self.fingerprint.clone() else {
            self.show_toast(ToastKind::Warning, "请先绑定一个本地 Git 仓库", cx);
            return;
        };
        let url = url.trim().to_owned();
        if url.is_empty() {
            self.show_toast(ToastKind::Warning, "请输入规则包 Git 仓库地址或本地路径", cx);
            return;
        }
        let store = self.store.clone();
        self.pack_syncing = true;
        self.sync_pack_dialog_state(cx);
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
                            if let Some((dialog, _)) = &this.pack_dialog {
                                dialog.update(cx, |d, cx| d.clear_input(cx));
                            }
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
                this.sync_pack_dialog_state(cx);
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
        self.sync_pack_dialog_state(cx);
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
                this.sync_pack_dialog_state(cx);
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
                self.sync_pack_dialog_state(cx);
                self.show_toast(ToastKind::Info, format!("已取消订阅规则包 `{pack_name}`"), cx);
            }
            Err(err) => self.show_toast(ToastKind::Error, err, cx),
        }
    }

    fn submit_rule_editor(&mut self, submission: RuleEditorSubmission, cx: &mut Context<Self>) {
        let RuleEditorSubmission {
            id,
            title,
            paths_raw,
            content,
            engine,
            severity,
            scope_project,
            editing_source_path,
        } = submission;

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
            max_lines: None,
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
                self.rule_dialog = None;
                self.reload_rules(cx);
                let display = gpui_glint::paths::display_path(&saved_path);
                self.show_toast(ToastKind::Success, format!("规则已保存：{display}"), cx);
            }
            Err(err) => {
                if let Some((dialog, _)) = &self.rule_dialog {
                    dialog.update(cx, |d, cx| d.set_error(Some(err), cx));
                }
            }
        }
        cx.notify();
    }

}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bridge::{ReviewAgentBridge, ReviewLlmResponse};
    use gpui::{App, Context, Render, Window, size};
    use std::cell::Cell;

    struct TestReviewBridge;

    impl ReviewAgentBridge for TestReviewBridge {
        fn active_project_root(&self, _cx: &App) -> Option<PathBuf> {
            None
        }

        fn available_review_models(&self, _cx: &App) -> Vec<ReviewModelOption> {
            vec![
                ReviewModelOption {
                    value: String::new(),
                    label: "跟随当前对话模型 (gpt-test)".to_owned(),
                    short_label: "gpt-test".to_owned(),
                },
                ReviewModelOption {
                    value: "prov-1::fast-review".to_owned(),
                    label: "fast-review · Test Provider".to_owned(),
                    short_label: "fast-review".to_owned(),
                },
            ]
        }

        fn complete_review_prompt(
            &self,
            _req: ReviewLlmRequest,
            _cx: &App,
        ) -> Result<glint_runtime::async_job::Job<ReviewLlmResponse>, String> {
            Err("unused in test".to_owned())
        }

        fn send_finding_to_agent(
            &self,
            _repo_root: Option<PathBuf>,
            _title: String,
            _content: String,
            _window: &mut Window,
            _cx: &mut App,
        ) {
        }
    }

    struct Harness {
        review: Entity<ReviewWorkspace>,
        opened_settings: Rc<Cell<bool>>,
        _sub: Subscription,
    }

    impl Render for Harness {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl gpui::IntoElement {
            self.review.clone()
        }
    }

    #[gpui::test]
    fn review_workspace_delegates_ai_model_config_to_settings_and_syncs(
        cx: &mut gpui::TestAppContext,
    ) {
        let dir = tempfile::tempdir().unwrap();
        let store = RuleStore::new(dir.path().to_path_buf());
        let opened_settings = Rc::new(Cell::new(false));
        let opened_sink = opened_settings.clone();
        let store_for_view = store.clone();

        let (host, window) = cx.add_window_view(|_, cx| {
            let review = cx.new(|cx| {
                let mut ws = ReviewWorkspace::new_with_store(store_for_view, None, cx);
                ws.set_bridge(Rc::new(TestReviewBridge), cx);
                ws
            });
            let _sub = cx.subscribe(&review, move |_, _, event: &ReviewEvent, _| {
                if matches!(event, ReviewEvent::OpenAiSettings) {
                    opened_sink.set(true);
                }
            });
            Harness {
                review,
                opened_settings,
                _sub,
            }
        });
        window.simulate_resize(size(gpui::px(1280.), gpui::px(800.)));
        window.run_until_parked();

        // No duplicate empty default option
        let review = host.read_with(window, |h, cx| {
            let ws = h.review.read(cx);
            let default_count = ws.ai_model_options.iter().filter(|o| o.value.is_empty()).count();
            assert_eq!(default_count, 1);
            assert_eq!(ws.ai_model_options.len(), 2);
            h.review.clone()
        });

        // Clicking settings button emits OpenAiSettings
        let btn = window.debug_bounds("review-open-ai-settings").unwrap();
        window.simulate_click(btn.center(), gpui::Modifiers::default());
        window.run_until_parked();

        host.read_with(window, |h, _| {
            assert!(h.opened_settings.get());
        });

        // set_ai_config updates progress label live
        review.update(window, |ws, cx| {
            ws.set_ai_config(
                ReviewAiConfig {
                    model: Some("prov-1::fast-review".to_owned()),
                    thinking: "high".to_owned(),
                },
                cx,
            );
        });
        window.run_until_parked();
        review.read_with(window, |ws, _| {
            assert_eq!(ws.active_ai_model_progress_label(), "fast-review · 思考:高");
        });

        // reload_ai_config picks up persisted changes from store
        store
            .save_ai_config(&ReviewAiConfig {
                model: Some("prov-x::fallback-model".to_owned()),
                thinking: "off".to_owned(),
            })
            .unwrap();
        review.update(window, |ws, cx| {
            ws.reload_ai_config(cx);
        });
        window.run_until_parked();
        review.read_with(window, |ws, _| {
            assert_eq!(ws.active_ai_model_progress_label(), "fallback-model · 思考:关");
        });
    }

    #[gpui::test]
    fn review_workspace_recognizes_external_repo_rules_and_overrides_locally(
        cx: &mut gpui::TestAppContext,
    ) {
        let review_dir = tempfile::tempdir().unwrap();
        let repo_dir = tempfile::tempdir().unwrap();
        let repo = repo_dir.path().to_path_buf();
        let rules_dir = repo.join(".glint/review/rules");
        std::fs::create_dir_all(&rules_dir).unwrap();
        let ext_rule_path = rules_dir.join("no-foo.toml");
        let ext_rule_raw = r#"
id = "repo/no-foo"
title = "禁止 foo"
engine = "pattern"
severity = "warning"
paths = ["**/*.rs"]
pattern = "foo"
message = "避免使用 foo"
"#;
        std::fs::write(&ext_rule_path, ext_rule_raw).unwrap();

        let store = RuleStore::new(review_dir.path().to_path_buf());
        let (review, window) =
            cx.add_window_view(|_, cx| ReviewWorkspace::new_with_store(store.clone(), None, cx));
        window.simulate_resize(size(gpui::px(1280.), gpui::px(800.)));

        review.update(window, |ws, cx| {
            ws.set_repo_root(repo.clone(), cx);
        });
        window.run_until_parked();

        // External repo rule is loaded immediately with Repository scope.
        let repo_rule = review.read_with(window, |ws, _| {
            let rule = ws.rules.iter().find(|r| r.id == "repo/no-foo").unwrap().clone();
            assert_eq!(rule.scope, RuleScope::Repository);
            rule
        });

        // Adding another external rule is picked up by reload_rules.
        std::fs::write(
            rules_dir.join("no-bar.toml"),
            r#"
id = "repo/no-bar"
title = "禁止 bar"
engine = "pattern"
severity = "info"
pattern = "bar"
"#,
        )
        .unwrap();
        review.update(window, |ws, cx| {
            ws.reload_rules(cx);
        });
        review.read_with(window, |ws, _| {
            assert!(ws.rules.iter().any(|r| r.id == "repo/no-bar"));
        });

        // Editing a repo rule saves a local Project override under store.root(),
        // leaving the repository file untouched.
        review.update(window, |ws, cx| {
            ws.open_edit_rule_form(&repo_rule, cx);
            ws.submit_rule_editor(
                RuleEditorSubmission {
                    id: repo_rule.id.clone(),
                    title: "禁止 foo（本地覆写）".to_owned(),
                    paths_raw: "**/*.rs".to_owned(),
                    content: "foo".to_owned(),
                    engine: RuleEngine::Pattern,
                    severity: Severity::Error,
                    scope_project: true,
                    editing_source_path: None,
                },
                cx,
            );
        });
        window.run_until_parked();

        review.read_with(window, |ws, _| {
            let updated = ws.rules.iter().find(|r| r.id == "repo/no-foo").unwrap();
            assert_eq!(updated.scope, RuleScope::Project);
            assert_eq!(updated.severity, Severity::Error);
            assert!(
                updated
                    .source_path
                    .as_ref()
                    .unwrap()
                    .starts_with(store.root())
            );
        });
        assert_eq!(std::fs::read_to_string(&ext_rule_path).unwrap(), ext_rule_raw);
    }
}
