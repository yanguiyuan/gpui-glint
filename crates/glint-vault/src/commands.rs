//! Command contributions for the Workbench command bus.
use glint_platform::command::{CommandRule, DuplicateCommandId, FeatureCommandBus};

pub fn register(
    bus: &mut FeatureCommandBus,
    app_rule: CommandRule,
) -> Result<(), DuplicateCommandId> {
    bus.register(
        "vault",
        "vault.open",
        app_rule,
        Box::new(|payload| {
            let ws = payload["workspace"].as_str().unwrap_or("default");
            let entry = payload["entry_id"].as_str();
            let uri = match entry.filter(|s| !s.trim().is_empty()) {
                Some(id) => format!("glint://vault/workspaces/{ws}/entries/{id}"),
                None => format!("glint://vault/workspaces/{ws}"),
            };
            Ok(serde_json::json!({
                "module": "vault",
                "resource_uri": uri,
            }))
        }),
    )
}
