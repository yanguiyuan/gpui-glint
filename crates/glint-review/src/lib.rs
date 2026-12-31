//! Local-first, zero-intrusion hybrid Code Review engine & workspace for Glint Workbench.

pub mod commands;
pub mod agent_tools;
pub mod ast_engine;
pub mod binding;
pub mod bridge;
pub mod diff_collector;
pub mod engine;
pub mod fingerprint;
pub mod model;
pub mod pack_sync;
pub mod review_ui;
pub mod rule_parser;
pub mod rule_store;
pub mod rule_wizard;
pub mod sarif;
pub mod storage;
pub mod validity;
pub mod workflow_runner;

pub use bridge::{
    NoopReviewBridge, ReviewAgentBridge, ReviewAgentBridgeHandle, ReviewLlmRequest,
    ReviewLlmResponse, ReviewModelOption,
};
pub use rule_store::ReviewAiConfig;
pub use model::{
    DiffFilterMode, ReviewFinding, ReviewReport, ReviewRule, ReviewTarget, RuleEngine,
    RuleMetrics, RuleScope, Severity,
};
pub use review_ui::{
    REVIEW_SETTINGS_ITEM_ID, ReviewBottomPanel, ReviewBottomPanelCallbacks, ReviewEvent,
    ReviewSettingsContributor, ReviewSettingsEvent, ReviewSettingsView, ReviewWorkspace,
};

mod feature;
pub use feature::NAVIGATION;
