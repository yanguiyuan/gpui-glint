use super::*;
use crate::workflow_ui::blueprint_bridge::{
    DraftSnapshot, PIN_APPROVAL_COMMENT, PIN_DATA_IN, PIN_DATA_OUT, PIN_EXEC_IN, PIN_EXEC_OUT,
    PIN_INPUT, START_NODE_ID, build_editor_blueprint, build_run_blueprint,
    reorder_indices_from_exec_edges,
};
use gpui_glint::components::{BlueprintEdge, NodeExecutionState};

#[test]
fn registered_node_descriptors_are_complete() {
    let descriptors = list_node_descriptors();
    assert!(descriptors.len() >= 5);
    for desc in descriptors {
        assert!(!desc.kind_id.is_empty());
        assert!(!desc.label.is_empty());
        assert!(!desc.template_name.is_empty());
        assert!(!desc.description.is_empty());
        assert!(!desc.fields.is_empty());
    }
}

#[test]
fn workflow_ui_modes_default_as_expected() {
    assert_ne!(ViewMode::Workflow, ViewMode::Run);
    assert_ne!(SidebarTab::Workflows, SidebarTab::Runs);
    assert_ne!(EditorMode::Visual, EditorMode::Json);
}

#[test]
fn blueprint_bridge_derives_exec_and_template_data_wires() {
    let snapshots = vec![
        DraftSnapshot {
            key: "k1".into(),
            stage_id: "triage".into(),
            title: "排查".into(),
            summary: "{{input}}".into(),
            body: "分析 {{input}}".into(),
            kind_id: "agent".into(),
            position: (360.0, 120.0),
            ..Default::default()
        },
        DraftSnapshot {
            key: "k2".into(),
            stage_id: "approve".into(),
            title: "审批".into(),
            summary: "{{prev}}".into(),
            body: "确认 {{prev}}".into(),
            kind_id: "approval".into(),
            position: (660.0, 120.0),
            ..Default::default()
        },
        DraftSnapshot {
            key: "k3".into(),
            stage_id: "fix".into(),
            title: "修复".into(),
            summary: "{{stages.triage}}".into(),
            body: "根据 {{stages.triage}} 与 {{approval_comment}} 修复".into(),
            kind_id: "agent".into(),
            position: (960.0, 120.0),
            ..Default::default()
        },
    ];
    let bp = build_editor_blueprint("测试流程", None, &snapshots);
    assert_eq!(bp.nodes.len(), 4);
    assert!(bp.edges.iter().any(|e| e.from_node == START_NODE_ID && e.from_pin == PIN_EXEC_OUT && e.to_node == "k1" && e.to_pin == PIN_EXEC_IN));
    assert!(bp.edges.iter().any(|e| e.from_node == START_NODE_ID && e.from_pin == PIN_INPUT && e.to_node == "k1" && e.to_pin == PIN_DATA_IN));
    assert!(bp.edges.iter().any(|e| e.from_node == "k1" && e.from_pin == PIN_DATA_OUT && e.to_node == "k2" && e.to_pin == PIN_DATA_IN));
    assert!(bp.edges.iter().any(|e| e.from_node == "k1" && e.from_pin == PIN_DATA_OUT && e.to_node == "k3" && e.to_pin == PIN_DATA_IN));
    assert!(bp.edges.iter().any(|e| e.from_node == "k2" && e.from_pin == PIN_APPROVAL_COMMENT && e.to_node == "k3" && e.to_pin == PIN_DATA_IN));
}

#[test]
fn blueprint_bridge_reorders_stages_from_exec_edges() {
    let keys = vec!["k1".to_owned(), "k2".to_owned(), "k3".to_owned()];
    let edges = vec![
        BlueprintEdge::new(START_NODE_ID, PIN_EXEC_OUT, "k2", PIN_EXEC_IN),
        BlueprintEdge::new("k2", PIN_EXEC_OUT, "k1", PIN_EXEC_IN),
    ];
    assert_eq!(reorder_indices_from_exec_edges(&keys, &edges), vec![1, 0, 2]);
}

#[test]
fn run_blueprint_maps_stage_statuses() {
    let spec = WorkflowSpec::preset_code_review();
    let mut run = WorkflowRun::new(&spec, PathBuf::from("."), "check".into());
    run.stage_results[0].status = StageStatus::Completed;
    run.stage_results[1].status = StageStatus::Running;
    let bp = build_run_blueprint(&run, Some(&spec));
    assert_eq!(bp.nodes.len(), 3);
    assert_eq!(bp.nodes[1].execution, NodeExecutionState::Completed);
    assert_eq!(bp.nodes[2].execution, NodeExecutionState::Running);
    assert!(bp.edges[0].active);
    assert!(bp.edges[1].active);
}

#[test]
fn blueprint_bridge_renders_condition_loop_edges() {
    let snapshots = vec![
        DraftSnapshot {
            key: "k1".into(),
            stage_id: "review_1".into(),
            title: "代码审查".into(),
            kind_id: "code_review".into(),
            position: (360.0, 120.0),
            ..Default::default()
        },
        DraftSnapshot {
            key: "k2".into(),
            stage_id: "fix_1".into(),
            title: "Agent 修复".into(),
            body: "{{stages.review_1}}".into(),
            kind_id: "agent".into(),
            position: (660.0, 120.0),
            ..Default::default()
        },
        DraftSnapshot {
            key: "k3".into(),
            stage_id: "loop_check".into(),
            title: "条件判断".into(),
            body: "{{prev}}".into(),
            kind_id: "condition".into(),
            true_target: "review_1".into(),
            false_target: "__end__".into(),
            position: (960.0, 120.0),
            ..Default::default()
        },
    ];
    let bp = build_editor_blueprint("审查循环", None, &snapshots);
    assert!(bp.edges.iter().any(|e| {
        e.from_node == "k3"
            && e.from_pin == super::blueprint_bridge::PIN_EXEC_TRUE
            && e.to_node == "k1"
            && e.to_pin == PIN_EXEC_IN
    }));
    assert!(!bp.edges.iter().any(|e| {
        e.from_node == "k3" && e.from_pin == super::blueprint_bridge::PIN_EXEC_FALSE
    }));
}
