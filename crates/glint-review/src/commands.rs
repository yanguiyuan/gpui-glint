//! Command contributions for the Workbench command bus.
use glint_platform::command::{CommandRule, DuplicateCommandId, FeatureCommandBus};

pub fn register(
    bus: &mut FeatureCommandBus,
    app_rule: CommandRule,
) -> Result<(), DuplicateCommandId> {
    bus.register(
        "review",
        "review.run_check",
        app_rule,
        Box::new(|payload| {
            let target = payload["target"].as_str().unwrap_or("workspace");
            Ok(serde_json::json!({
                "module": "review",
                "action": "run_check",
                "target": target,
            }))
        }),
    )
}

pub type FileResourceBuilder =
    fn(&str, &str, Option<u32>, Option<u32>) -> Result<glint_platform::resource::ResourceId, String>;

/// The host only contributes this command when a file opener is available.
pub fn register_jump(
    bus: &mut FeatureCommandBus,
    app_rule: CommandRule,
    file_resource: FileResourceBuilder,
) -> Result<(), DuplicateCommandId> {
    bus.register(
        "review",
        "review.jump_to_finding",
        app_rule,
        Box::new(move |payload| {
            let ws = payload["workspace"].as_str().unwrap_or("default");
            let path = payload["path"]
                .as_str()
                .filter(|s| !s.trim().is_empty())
                .ok_or("missing path")?;
            let number = |name: &str| {
                payload[name]
                    .as_u64()
                    .map(u32::try_from)
                    .transpose()
                    .map_err(|_| format!("{name} out of range"))
            };
            let uri = file_resource(ws, path, number("line")?, number("column")?)?;
            Ok(serde_json::json!({
                "module": "review",
                "resource_uri": uri.as_str(),
            }))
        }),
    )
}
