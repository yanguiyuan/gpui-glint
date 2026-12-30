//! Extensible Workflow node trait, declarative inspector field schema, and
//! thread-safe global node registry (L3 — zero `gpui` dependency).

use super::{ExecutionEnv, WorkflowRun, WorkflowStage};
use crate::tools::ToolContext;
use serde_json::{Map, Value};
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, OnceLock, RwLock};

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Pure L3 icon identifier mapped to `gpui_glint::components::Icon` in L2.
#[allow(dead_code)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NodeIconKind {
    Sparkles,
    Shield,
    Shell,
    Code,
    CheckCircle,
    Play,
    Workflow,
}

/// Pure L3 accent tone mapped to `gpui_glint::components::NodeTone` in L2.
#[allow(dead_code)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NodeColorTone {
    Blue,
    Purple,
    Amber,
    Teal,
    Green,
    Neutral,
}

/// Declarative form widget rendered automatically by the L2 Details Inspector.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FieldWidget {
    /// Single-line text input.
    Text {
        placeholder: &'static str,
        monospace: bool,
    },
    /// Multi-line prompt/code editor with optional `{{var}}` token chips.
    Prompt {
        placeholder: &'static str,
        monospace: bool,
        allow_tokens: bool,
    },
    /// Segmented option bar of `(stored_value, display_label)`.
    Segmented {
        options: Vec<(&'static str, &'static str)>,
    },
    /// Boolean toggle pill.
    Toggle {
        active_label: &'static str,
        inactive_label: &'static str,
        danger_accent: bool,
    },
    /// Bounded integer input (e.g. timeout in seconds).
    Number {
        placeholder: &'static str,
        min: u64,
        max: u64,
    },
}

/// Declarative specification of one config field belonging to a node type.
#[derive(Clone, Debug, PartialEq)]
pub struct NodeFieldSpec {
    pub key: &'static str,
    pub label: &'static str,
    pub widget: FieldWidget,
    pub default_value: Value,
    /// When true, Blueprint data wires and `{{token}}` clicks target this field.
    pub is_primary_body: bool,
}

impl NodeFieldSpec {
    pub fn text(
        key: &'static str,
        label: &'static str,
        placeholder: &'static str,
        monospace: bool,
    ) -> Self {
        Self {
            key,
            label,
            widget: FieldWidget::Text {
                placeholder,
                monospace,
            },
            default_value: Value::String(String::new()),
            is_primary_body: false,
        }
    }

    pub fn prompt(
        key: &'static str,
        label: &'static str,
        placeholder: &'static str,
        default_text: &'static str,
        monospace: bool,
        allow_tokens: bool,
    ) -> Self {
        Self {
            key,
            label,
            widget: FieldWidget::Prompt {
                placeholder,
                monospace,
                allow_tokens,
            },
            default_value: Value::String(default_text.to_owned()),
            is_primary_body: true,
        }
    }

    pub fn segmented(
        key: &'static str,
        label: &'static str,
        options: Vec<(&'static str, &'static str)>,
        default_val: &'static str,
    ) -> Self {
        Self {
            key,
            label,
            widget: FieldWidget::Segmented { options },
            default_value: Value::String(default_val.to_owned()),
            is_primary_body: false,
        }
    }

    pub fn toggle(
        key: &'static str,
        label: &'static str,
        active_label: &'static str,
        inactive_label: &'static str,
        default_val: bool,
        danger_accent: bool,
    ) -> Self {
        Self {
            key,
            label,
            widget: FieldWidget::Toggle {
                active_label,
                inactive_label,
                danger_accent,
            },
            default_value: Value::Bool(default_val),
            is_primary_body: false,
        }
    }

    pub fn number(
        key: &'static str,
        label: &'static str,
        placeholder: &'static str,
        default_val: Option<u64>,
        min: u64,
        max: u64,
    ) -> Self {
        Self {
            key,
            label,
            widget: FieldWidget::Number {
                placeholder,
                min,
                max,
            },
            default_value: default_val.map(Value::from).unwrap_or(Value::Null),
            is_primary_body: false,
        }
    }
}

/// Static metadata & inspector schema describing a registered workflow node.
#[derive(Clone, Debug)]
pub struct NodeDescriptor {
    pub kind_id: &'static str,
    pub label: &'static str,
    pub template_name: &'static str,
    pub category: &'static str,
    pub description: &'static str,
    pub icon: NodeIconKind,
    pub tone: NodeColorTone,
    pub default_id_prefix: &'static str,
    pub default_stage_name: &'static str,
    /// Extra Blueprint output pins beyond default `exec_out` and `data_out`.
    pub extra_output_pins: Vec<(&'static str, &'static str)>,
    pub fields: Vec<NodeFieldSpec>,
}

impl NodeDescriptor {
    /// Builds a fresh default JSON config object from `self.fields`.
    pub fn default_config(&self) -> Map<String, Value> {
        let mut map = Map::new();
        for f in &self.fields {
            if !f.default_value.is_null() {
                map.insert(f.key.to_owned(), f.default_value.clone());
            }
        }
        map
    }

    /// Returns the primary body field key if declared.
    pub fn primary_body_key(&self) -> Option<&'static str> {
        self.fields
            .iter()
            .find(|f| f.is_primary_body)
            .map(|f| f.key)
    }
}

/// Runtime context passed into [`WorkflowNode::execute`].
pub struct StageExecContext<'a> {
    pub stage: &'a WorkflowStage,
    pub result_idx: usize,
    pub run: &'a WorkflowRun,
    pub env: &'a ExecutionEnv,
    pub tool_context: ToolContext,
}

/// Result produced by executing a single workflow node.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StageOutcome {
    /// Stage finished normally and produced output for downstream `{{prev}}` / `{{stages.<id>}}`.
    Completed(String),
    /// Stage finished and directs the runner to jump to `target_stage_id` (or finish if `None`).
    Branch {
        output: String,
        target_stage_id: Option<String>,
    },
    /// Stage pauses execution durably and waits for human approval with the rendered prompt.
    WaitApproval(String),
}

/// Extensible trait implemented by every workflow node type.
///
/// Implement this trait and register it via [`register_node`] to expose a new
/// node in the Blueprint palette, Details inspector, validator, and runner with
/// zero changes to core engine or UI code.
pub trait WorkflowNode: Send + Sync {
    fn kind_id(&self) -> &'static str;
    fn descriptor(&self) -> NodeDescriptor;

    /// Validates stage configuration before saving or running a workflow.
    fn validate(&self, stage_id: &str, config: &Map<String, Value>) -> Result<(), String> {
        let _ = (stage_id, config);
        Ok(())
    }

    /// Produces a short single-line summary displayed on the Blueprint card.
    fn summarize(&self, config: &Map<String, Value>) -> String {
        let desc = self.descriptor();
        let body_key = desc.primary_body_key().unwrap_or("prompt");
        config
            .get(body_key)
            .and_then(Value::as_str)
            .unwrap_or("")
            .lines()
            .next()
            .unwrap_or("")
            .trim()
            .chars()
            .take(44)
            .collect()
    }

    /// Optional dynamic label (e.g. "外部代理" when `external_agent` is configured).
    fn runtime_label(&self, config: &Map<String, Value>) -> String {
        let _ = config;
        self.descriptor().label.to_owned()
    }

    /// Executes the stage asynchronously.
    fn execute<'a>(
        &'a self,
        ctx: StageExecContext<'a>,
        config: &'a Map<String, Value>,
    ) -> BoxFuture<'a, Result<StageOutcome, String>>;
}

/// Ordered registry of available [`WorkflowNode`] implementations.
pub struct NodeRegistry {
    entries: Vec<(String, Arc<dyn WorkflowNode>)>,
}

impl NodeRegistry {
    pub fn new() -> Self {
        Self {
            entries: Vec::new(),
        }
    }

    /// Registers (or replaces) a node implementation by its `kind_id`.
    pub fn register(&mut self, node: Arc<dyn WorkflowNode>) {
        let id = node.kind_id().to_owned();
        if let Some(slot) = self.entries.iter_mut().find(|(k, _)| k == &id) {
            slot.1 = node;
        } else {
            self.entries.push((id, node));
        }
    }

    pub fn get(&self, kind_id: &str) -> Option<Arc<dyn WorkflowNode>> {
        self.entries
            .iter()
            .find(|(k, _)| k == kind_id)
            .map(|(_, n)| Arc::clone(n))
    }

    pub fn descriptors(&self) -> Vec<NodeDescriptor> {
        self.entries.iter().map(|(_, n)| n.descriptor()).collect()
    }

    pub fn descriptor(&self, kind_id: &str) -> Option<NodeDescriptor> {
        self.get(kind_id).map(|n| n.descriptor())
    }
}

impl Default for NodeRegistry {
    fn default() -> Self {
        Self::new()
    }
}

static GLOBAL_REGISTRY: OnceLock<RwLock<NodeRegistry>> = OnceLock::new();

fn global_lock() -> &'static RwLock<NodeRegistry> {
    GLOBAL_REGISTRY.get_or_init(|| {
        let mut reg = NodeRegistry::new();
        super::nodes::register_builtin_nodes(&mut reg);
        RwLock::new(reg)
    })
}

/// Registers a custom [`WorkflowNode`] into the global workflow registry.
///
/// Can be called from L1 (`glint-workbench`) or plugin loaders at startup to
/// add new node types without modifying `glint-agent`.
#[allow(dead_code)]
pub fn register_node(node: Arc<dyn WorkflowNode>) {
    if let Ok(mut guard) = global_lock().write() {
        guard.register(node);
    }
}

/// Looks up a registered node by `kind_id`.
pub fn get_node(kind_id: &str) -> Option<Arc<dyn WorkflowNode>> {
    global_lock().read().ok().and_then(|g| g.get(kind_id))
}

/// Returns descriptors of all registered nodes in registration order.
pub fn list_node_descriptors() -> Vec<NodeDescriptor> {
    global_lock()
        .read()
        .ok()
        .map(|g| g.descriptors())
        .unwrap_or_default()
}

/// Returns the descriptor for a specific `kind_id`, if registered.
pub fn get_node_descriptor(kind_id: &str) -> Option<NodeDescriptor> {
    global_lock()
        .read()
        .ok()
        .and_then(|g| g.descriptor(kind_id))
}
