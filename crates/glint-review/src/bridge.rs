//! Narrow host bridge decoupling `glint-review` from `glint-agent`.
//!
//! `glint-workbench` implements [`ReviewAgentBridge`] in L1 and injects it into
//! [`crate::ReviewWorkspace`], avoiding any direct crate dependency on `glint-agent`.

use glint_ide::async_job::Job;
use gpui::{App, Window};
use std::path::PathBuf;
use std::rc::Rc;

/// Single-shot LLM completion request for rule-guided AI review.
#[derive(Clone, Debug)]
pub struct ReviewLlmRequest {
    pub system_prompt: String,
    pub user_prompt: String,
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

    /// Executes a single-shot LLM completion using the workbench's active provider.
    fn complete_review_prompt(
        &self,
        req: ReviewLlmRequest,
        cx: &App,
    ) -> Result<Job<ReviewLlmResponse>, String>;

    /// Sends a finding and context snippet to the Agent chat composer for deeper fixes.
    fn send_finding_to_agent(
        &self,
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
        _title: String,
        _content: String,
        _window: &mut Window,
        _cx: &mut App,
    ) {
    }
}
