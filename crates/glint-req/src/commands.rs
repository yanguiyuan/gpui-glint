//! Command contributions for the Workbench command bus.
use glint_platform::command::{CommandRule, DuplicateCommandId, FeatureCommandBus};

pub fn register(
    bus: &mut FeatureCommandBus,
    app_rule: CommandRule,
) -> Result<(), DuplicateCommandId> {
    bus.register(
        "req",
        "req.open_item",
        app_rule.clone(),
        Box::new(|payload| {
            let item_id = payload["item_id"]
                .as_str()
                .filter(|s| !s.trim().is_empty())
                .ok_or("missing item_id")?;
            Ok(serde_json::json!({
                "module": "req",
                "action": "open_item",
                "item_id": item_id,
            }))
        }),
    )?;
    bus.register(
        "req",
        "req.create_from_review",
        app_rule,
        Box::new(|payload| {
            let title = payload["title"]
                .as_str()
                .filter(|s| !s.trim().is_empty())
                .ok_or("missing finding title")?;
            Ok(serde_json::json!({
                "module": "req",
                "action": "create_from_review",
                "title": title,
                "finding_id": payload["finding_id"],
            }))
        }),
    )
}
