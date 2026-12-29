//! Bidirectional bridge between `WorkflowSpec` / `WorkflowRun` and
//! `gpui_glint::components::BlueprintData`, driven entirely by [`NodeRegistry`].

use super::StageDraft;
use crate::workflow::{
    NodeColorTone, NodeIconKind, StageStatus, WorkflowRun, WorkflowSpec, get_node,
    get_node_descriptor, list_node_descriptors,
};
use gpui::App;
use gpui_glint::components::{
    BlueprintData, BlueprintEdge, BlueprintNode, BlueprintNodeTemplate, BlueprintPin, Icon,
    NodeExecutionState, NodeTone, PinDirection, PinKind,
};
use std::collections::HashSet;

pub const START_NODE_ID: &str = "__start__";
pub const PIN_EXEC_IN: &str = "exec_in";
pub const PIN_EXEC_OUT: &str = "exec_out";
pub const PIN_DATA_IN: &str = "data_in";
pub const PIN_DATA_OUT: &str = "data_out";
pub const PIN_INPUT: &str = "input";
pub const PIN_APPROVAL_COMMENT: &str = "approval_comment";

pub fn map_icon(kind: NodeIconKind) -> Icon {
    match kind {
        NodeIconKind::Sparkles => Icon::Sparkles,
        NodeIconKind::Shield => Icon::Shield,
        NodeIconKind::Shell => Icon::Shell,
        NodeIconKind::Code => Icon::Code,
        NodeIconKind::CheckCircle => Icon::CheckCircle,
        NodeIconKind::Play => Icon::Play,
        NodeIconKind::Workflow => Icon::Workflow,
    }
}

pub fn map_tone(tone: NodeColorTone) -> NodeTone {
    match tone {
        NodeColorTone::Blue => NodeTone::Blue,
        NodeColorTone::Purple => NodeTone::Purple,
        NodeColorTone::Amber => NodeTone::Amber,
        NodeColorTone::Teal => NodeTone::Teal,
        NodeColorTone::Green => NodeTone::Green,
        NodeColorTone::Neutral => NodeTone::Neutral,
    }
}

pub fn node_templates() -> Vec<BlueprintNodeTemplate> {
    list_node_descriptors()
        .into_iter()
        .map(|desc| {
            BlueprintNodeTemplate::new(desc.kind_id, desc.template_name, desc.category)
                .description(desc.description)
                .icon(map_icon(desc.icon))
                .tone(map_tone(desc.tone))
        })
        .collect()
}

pub fn default_stage_position(index: usize) -> (f32, f32) {
    let x = 372.0 + index as f32 * 300.0;
    let y = if index % 2 == 0 { 132.0 } else { 156.0 };
    (x, y)
}

pub struct DraftSnapshot {
    pub key: String,
    pub stage_id: String,
    pub title: String,
    pub summary: String,
    pub body: String,
    pub kind_id: String,
    pub position: (f32, f32),
}

pub fn snapshot_drafts(drafts: &[StageDraft], cx: &App) -> Vec<DraftSnapshot> {
    drafts
        .iter()
        .enumerate()
        .map(|(idx, draft)| {
            let name = draft.name.read(cx).value().trim().to_owned();
            let stage_id = draft.id.read(cx).value().trim().to_owned();
            let body = draft.primary_body_text(cx);
            let cfg = draft.collect_config_lossy(cx);
            let summary = get_node(&draft.kind_id)
                .map(|node| node.summarize(&cfg))
                .unwrap_or_else(|| {
                    body.lines()
                        .next()
                        .unwrap_or("")
                        .trim()
                        .chars()
                        .take(44)
                        .collect()
                });
            DraftSnapshot {
                key: draft.key.clone(),
                stage_id,
                title: if name.is_empty() {
                    format!("阶段 {}", idx + 1)
                } else {
                    name
                },
                summary,
                body,
                kind_id: draft.kind_id.clone(),
                position: draft.position.unwrap_or_else(|| default_stage_position(idx)),
            }
        })
        .collect()
}

pub fn build_editor_blueprint(
    workflow_name: &str,
    start_pos: Option<(f32, f32)>,
    snapshots: &[DraftSnapshot],
) -> BlueprintData {
    let start_summary = if workflow_name.trim().is_empty() {
        "工作流入口 · 输出 {{input}}".to_owned()
    } else {
        workflow_name.trim().to_owned()
    };
    let mut nodes = Vec::with_capacity(snapshots.len() + 1);
    let mut edges = Vec::new();

    nodes.push(
        BlueprintNode::new(START_NODE_ID, "On Workflow Start")
            .subtitle("Event")
            .summary(start_summary)
            .icon(Icon::Play)
            .tone(NodeTone::Event)
            .position(
                start_pos.map(|p| p.0).unwrap_or(60.0),
                start_pos.map(|p| p.1).unwrap_or(144.0),
            )
            .removable(false)
            .outputs([
                BlueprintPin::exec_out(PIN_EXEC_OUT),
                BlueprintPin::new(PIN_INPUT, "input", PinKind::String, PinDirection::Output),
            ]),
    );

    for snap in snapshots {
        let desc = get_node_descriptor(&snap.kind_id);
        let subtitle = desc
            .as_ref()
            .map(|d| d.label.to_owned())
            .unwrap_or_else(|| snap.kind_id.clone());
        let icon = desc
            .as_ref()
            .map(|d| map_icon(d.icon))
            .unwrap_or(Icon::Sparkles);
        let tone = desc
            .as_ref()
            .map(|d| map_tone(d.tone))
            .unwrap_or(NodeTone::Neutral);

        let mut outputs = vec![
            BlueprintPin::exec_out(PIN_EXEC_OUT),
            BlueprintPin::new(PIN_DATA_OUT, "output", PinKind::String, PinDirection::Output),
        ];
        if let Some(d) = &desc {
            for (pin_id, pin_label) in &d.extra_output_pins {
                outputs.push(BlueprintPin::new(
                    *pin_id,
                    *pin_label,
                    PinKind::String,
                    PinDirection::Output,
                ));
            }
        }
        nodes.push(
            BlueprintNode::new(snap.key.clone(), snap.title.clone())
                .subtitle(subtitle)
                .summary(snap.summary.clone())
                .icon(icon)
                .tone(tone)
                .position(snap.position.0, snap.position.1)
                .inputs([
                    BlueprintPin::exec_in(PIN_EXEC_IN),
                    BlueprintPin::new(PIN_DATA_IN, "data", PinKind::String, PinDirection::Input)
                        .multi(true),
                ])
                .outputs(outputs),
        );
    }

    // Sequential Exec chain matching current stage order.
    let mut prev_exec = START_NODE_ID.to_owned();
    for snap in snapshots {
        edges.push(BlueprintEdge::new(
            prev_exec.clone(),
            PIN_EXEC_OUT,
            snap.key.clone(),
            PIN_EXEC_IN,
        ));
        prev_exec = snap.key.clone();
    }

    // Automatically derive data wires from template tokens in each stage body.
    let mut seen_edges: HashSet<(String, String, String, String)> = HashSet::new();
    let mut push_data_edge = |from_n: &str, from_p: &str, to_n: &str, to_p: &str| {
        if from_n == to_n {
            return;
        }
        let key = (
            from_n.to_owned(),
            from_p.to_owned(),
            to_n.to_owned(),
            to_p.to_owned(),
        );
        if seen_edges.insert(key) {
            edges.push(BlueprintEdge::new(from_n, from_p, to_n, to_p));
        }
    };

    for (idx, snap) in snapshots.iter().enumerate() {
        let body = &snap.body;
        if body.contains("{{input}}") {
            push_data_edge(START_NODE_ID, PIN_INPUT, &snap.key, PIN_DATA_IN);
        }
        if body.contains("{{prev}}") && idx > 0 {
            push_data_edge(&snapshots[idx - 1].key, PIN_DATA_OUT, &snap.key, PIN_DATA_IN);
        }
        if body.contains("{{approval_comment}}")
            && let Some(approval) = snapshots[..idx]
                .iter()
                .rev()
                .find(|s| s.kind_id == "approval")
        {
            push_data_edge(&approval.key, PIN_APPROVAL_COMMENT, &snap.key, PIN_DATA_IN);
        }
        for src in snapshots.iter().take(idx) {
            if !src.stage_id.is_empty() {
                let token = format!("{{{{stages.{}}}}}", src.stage_id);
                if body.contains(&token) {
                    push_data_edge(&src.key, PIN_DATA_OUT, &snap.key, PIN_DATA_IN);
                }
            }
        }
    }

    BlueprintData { nodes, edges }
}

pub fn build_run_blueprint(run: &WorkflowRun, spec: Option<&WorkflowSpec>) -> BlueprintData {
    let mut nodes = Vec::with_capacity(run.stage_results.len() + 1);
    let mut edges = Vec::new();
    let start_pos = spec.and_then(|s| s.start_position).unwrap_or((40.0, 92.0));

    nodes.push(
        BlueprintNode::new(START_NODE_ID, "开始运行")
            .subtitle("Event")
            .summary(run.input.clone())
            .icon(Icon::Play)
            .tone(NodeTone::Event)
            .position(start_pos.0, start_pos.1)
            .removable(false)
            .execution(NodeExecutionState::Completed)
            .outputs([BlueprintPin::exec_out(PIN_EXEC_OUT)]),
    );

    let mut prev_id = START_NODE_ID.to_owned();
    let mut prev_completed = true;
    for (idx, res) in run.stage_results.iter().enumerate() {
        let exec_state = match res.status {
            StageStatus::Pending => NodeExecutionState::Pending,
            StageStatus::Running => NodeExecutionState::Running,
            StageStatus::WaitingApproval => NodeExecutionState::Waiting,
            StageStatus::Completed => NodeExecutionState::Completed,
            StageStatus::Failed | StageStatus::Rejected | StageStatus::Interrupted => {
                NodeExecutionState::Failed
            }
        };
        let stage_spec = spec.and_then(|s| s.stages.get(idx));
        let (tone, icon) = stage_spec
            .and_then(|s| get_node_descriptor(&s.kind))
            .map(|d| (map_tone(d.tone), map_icon(d.icon)))
            .unwrap_or((NodeTone::Blue, Icon::Sparkles));
        let pos = stage_spec
            .and_then(|s| s.position)
            .unwrap_or((330.0 + idx as f32 * 280.0, 92.0));
        let node_id = format!("run_stage:{idx}");
        let elapsed_hint = if res.elapsed_ms > 0 {
            format!("{:.1}s", res.elapsed_ms as f64 / 1000.0)
        } else {
            res.kind_label.clone()
        };
        nodes.push(
            BlueprintNode::new(node_id.clone(), res.stage_name.clone())
                .subtitle(elapsed_hint)
                .icon(icon)
                .tone(tone)
                .position(pos.0, pos.1)
                .width(220.0)
                .removable(false)
                .execution(exec_state)
                .inputs([BlueprintPin::exec_in(PIN_EXEC_IN)])
                .outputs([BlueprintPin::exec_out(PIN_EXEC_OUT)]),
        );
        let wire_active = prev_completed
            && matches!(
                res.status,
                StageStatus::Completed
                    | StageStatus::Running
                    | StageStatus::WaitingApproval
                    | StageStatus::Failed
            );
        edges.push(
            BlueprintEdge::new(prev_id, PIN_EXEC_OUT, node_id.clone(), PIN_EXEC_IN)
                .active(wire_active),
        );
        prev_id = node_id;
        prev_completed = res.status == StageStatus::Completed;
    }

    BlueprintData { nodes, edges }
}

/// Computes stage order indices by following `Exec` edges starting from `START_NODE_ID`.
/// Any unreachable stages are appended in their original order so nothing is dropped.
pub fn reorder_indices_from_exec_edges(stage_keys: &[String], edges: &[BlueprintEdge]) -> Vec<usize> {
    let mut visited = HashSet::new();
    let mut order = Vec::with_capacity(stage_keys.len());
    let mut cursor = START_NODE_ID;
    while let Some(edge) = edges
        .iter()
        .find(|e| e.from_node == cursor && e.from_pin == PIN_EXEC_OUT && e.to_pin == PIN_EXEC_IN)
    {
        if let Some(idx) = stage_keys.iter().position(|k| k == &edge.to_node)
            && visited.insert(idx)
        {
            order.push(idx);
            cursor = stage_keys[idx].as_str();
        } else {
            break;
        }
    }
    for idx in 0..stage_keys.len() {
        if visited.insert(idx) {
            order.push(idx);
        }
    }
    order
}
