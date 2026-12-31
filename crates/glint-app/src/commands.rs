//! Command contributions for the Workbench command bus.
use glint_platform::command::{CommandRule, DuplicateCommandId, FeatureCommandBus};

pub fn register(
    bus: &mut FeatureCommandBus,
    app_rule: CommandRule,
) -> Result<(), DuplicateCommandId> {
    bus.register(
        "app",
        "app.open_manager",
        app_rule.clone(),
        Box::new(|payload| {
            let filter = payload["query"].as_str().unwrap_or("");
            Ok(serde_json::json!({
                "module": "app",
                "action": "open_manager",
                "query": filter,
            }))
        }),
    )?;
    bus.register(
        "app",
        "app.check_tool",
        app_rule,
        Box::new(|payload| {
            let tool = payload["tool"]
                .as_str()
                .filter(|s| !s.trim().is_empty())
                .ok_or("missing tool name")?;
            Ok(serde_json::json!({
                "module": "app",
                "action": "check_tool",
                "tool": tool,
            }))
        }),
    )
}
