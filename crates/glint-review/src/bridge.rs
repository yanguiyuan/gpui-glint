//! Narrow host bridge decoupling `glint-review` from `glint-agent`.
//!
//! `glint-workbench` implements [`ReviewAgentBridge`] in L1 and injects it into
//! [`crate::ReviewWorkspace`], avoiding any direct crate dependency on `glint-agent`.

use glint_runtime::async_job::Job;
use gpui::{App, Window};
use std::path::PathBuf;
use std::rc::Rc;

/// Available AI model choice exposed by the host workbench for Code Review.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReviewModelOption {
    /// `""` means follow the Agent workspace's active default model;
    /// otherwise `"<provider_uuid>::<model>"`.
    pub value: String,
    /// Full display label (e.g. `"claude-sonnet-4 · Anthropic"`).
    pub label: String,
    /// Compact short label for narrow toolbars and progress bars.
    pub short_label: String,
}

/// Single-shot LLM completion request for rule-guided AI review.
#[derive(Clone, Debug)]
pub struct ReviewLlmRequest {
    pub system_prompt: String,
    pub user_prompt: String,
    /// Optional `"<provider_uuid>::<model>"` or bare model name override.
    pub model_override: Option<String>,
    /// Optional thinking level (`"default"`, `"off"`, `"low"`, `"medium"`, `"high"`).
    pub thinking: Option<String>,
}

/// Response from a single-shot LLM review request.
#[derive(Clone, Debug)]
pub struct ReviewLlmResponse {
    pub content: String,
    pub model_used: String,
}

pub trait ReviewAgentBridge: 'static {
    /// Returns the currently active local project root from Projects (if any).
    fn active_project_root(&self, cx: &App) -> Option<PathBuf>;

    /// Lists available AI models configured in the host workbench.
    fn available_review_models(&self, _cx: &App) -> Vec<ReviewModelOption> {
        Vec::new()
    }

    /// Executes a single-shot LLM completion using the workbench's active or overridden provider.
    fn complete_review_prompt(
        &self,
        req: ReviewLlmRequest,
        cx: &App,
    ) -> Result<Job<ReviewLlmResponse>, String>;

    /// Sends a finding and context snippet to the project's Agent sidebar (or chat) for fixes.
    fn send_finding_to_agent(
        &self,
        repo_root: Option<PathBuf>,
        title: String,
        content: String,
        window: &mut Window,
        cx: &mut App,
    );
}

pub type ReviewAgentBridgeHandle = Rc<dyn ReviewAgentBridge>;

#[derive(Default)]
pub struct NoopReviewBridge;

impl ReviewAgentBridge for NoopReviewBridge {
    fn active_project_root(&self, _cx: &App) -> Option<PathBuf> {
        None
    }

    fn complete_review_prompt(
        &self,
        _req: ReviewLlmRequest,
        _cx: &App,
    ) -> Result<Job<ReviewLlmResponse>, String> {
        Err("当前未配置 AI 模型，已仅执行本地确定性规则扫描".to_owned())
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
