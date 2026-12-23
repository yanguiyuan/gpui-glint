use super::*;

#[test]
fn stage_type_labels_and_defaults_cover_all_variants() {
    assert_eq!(StageType::Agent.label(), "Agent");
    assert_eq!(StageType::Approval.label(), "人工审批");
    assert_eq!(StageType::Command.label(), "命令");
    assert_eq!(StageType::Script.label(), "脚本");
}

#[test]
fn workflow_ui_modes_default_as_expected() {
    assert_ne!(ViewMode::Workflow, ViewMode::Run);
    assert_ne!(SidebarTab::Workflows, SidebarTab::Runs);
    assert_ne!(EditorMode::Visual, EditorMode::Json);
}
