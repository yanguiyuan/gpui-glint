//! Versioned layout snapshots with in-memory v1 migration, validation,
//! and lossless preservation of unknown modules or future versions.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::Path;

pub const CURRENT_SNAPSHOT_VERSION: u32 = 2;
const DEFAULT_SPLIT_RATIO: f32 = 0.52;
const MIN_SPLIT_RATIO: f32 = 0.28;
const MAX_SPLIT_RATIO: f32 = 0.72;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SplitAxis {
    Horizontal,
    Vertical,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DockSide {
    Left,
    Right,
    Bottom,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SnapshotItem {
    pub id: String,
    #[serde(rename = "type")]
    pub item_type: String,
    pub uri: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<Value>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SnapshotNode {
    Pane {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        active: Option<String>,
        #[serde(default)]
        items: Vec<SnapshotItem>,
    },
    Split {
        axis: SplitAxis,
        ratio: f32,
        first: Box<SnapshotNode>,
        second: Box<SnapshotNode>,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DockSnapshot {
    pub side: DockSide,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active: Option<String>,
    pub size: f32,
    pub visible: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LayoutSnapshot {
    pub version: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workspace: Option<String>,
    pub center: SnapshotNode,
    #[serde(default)]
    pub docks: Vec<DockSnapshot>,
    #[serde(default)]
    pub hidden_nav_ids: Vec<String>,
}

/// Legacy v1 flat two-pane format (`workbench-state.json`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LegacyLayoutV1 {
    pub last_route: Option<String>,
    pub secondary_route: Option<String>,
    pub split_ratio: Option<f32>,
    pub hidden_nav_ids: Vec<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum SnapshotLoadResult {
    Loaded(LayoutSnapshot),
    MigratedFromV1(LayoutSnapshot),
    FutureVersion { version: u32, raw: Value },
    Corrupted(String),
}

impl LayoutSnapshot {
    pub fn from_legacy_v1(legacy: LegacyLayoutV1) -> Self {
        let primary_item = legacy.last_route.map(|route| SnapshotItem {
            id: "v1-primary".into(),
            item_type: "legacy.route".into(),
            uri: format!("glint://route/{route}"),
            state: None,
        });
        let first_pane = SnapshotNode::Pane {
            active: primary_item.as_ref().map(|i| i.id.clone()),
            items: primary_item.into_iter().collect(),
        };
        let center = if let Some(sec_route) = legacy.secondary_route {
            let sec_item = SnapshotItem {
                id: "v1-secondary".into(),
                item_type: "legacy.route".into(),
                uri: format!("glint://route/{sec_route}"),
                state: None,
            };
            let ratio = legacy
                .split_ratio
                .filter(|r| r.is_finite())
                .unwrap_or(DEFAULT_SPLIT_RATIO)
                .clamp(MIN_SPLIT_RATIO, MAX_SPLIT_RATIO);
            SnapshotNode::Split {
                axis: SplitAxis::Horizontal,
                ratio,
                first: Box::new(first_pane),
                second: Box::new(SnapshotNode::Pane {
                    active: Some(sec_item.id.clone()),
                    items: vec![sec_item],
                }),
            }
        } else {
            first_pane
        };
        Self {
            version: CURRENT_SNAPSHOT_VERSION,
            workspace: None,
            center,
            docks: Vec::new(),
            hidden_nav_ids: legacy.hidden_nav_ids,
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.version != CURRENT_SNAPSHOT_VERSION {
            return Err(format!("unsupported snapshot version {}", self.version));
        }
        validate_node(&self.center)?;
        for dock in &self.docks {
            if !dock.size.is_finite() || dock.size < 0.0 {
                return Err("dock size must be finite and non-negative".into());
            }
        }
        Ok(())
    }
}

fn validate_node(node: &SnapshotNode) -> Result<(), String> {
    match node {
        SnapshotNode::Pane { active, items } => {
            for item in items {
                if item.id.trim().is_empty()
                    || item.item_type.trim().is_empty()
                    || item.uri.trim().is_empty()
                {
                    return Err("snapshot item must have non-empty id, type, and uri".into());
                }
            }
            if let Some(active_id) = active
                && !items.iter().any(|item| item.id == *active_id)
            {
                return Err(format!("active item {active_id:?} not found in pane"));
            }
            Ok(())
        }
        SnapshotNode::Split {
            ratio,
            first,
            second,
            ..
        } => {
            if !ratio.is_finite() || *ratio <= 0.0 || *ratio >= 1.0 {
                return Err(format!("invalid split ratio {ratio}"));
            }
            validate_node(first)?;
            validate_node(second)
        }
    }
}

/// Parses and validates a layout snapshot from JSON without mutating disk.
/// Legacy v1 payloads are migrated in memory; future versions are preserved intact.
pub fn parse_snapshot_str(raw: &str) -> SnapshotLoadResult {
    let value: Value = match serde_json::from_str(raw) {
        Ok(v) => v,
        Err(err) => return SnapshotLoadResult::Corrupted(err.to_string()),
    };
    let Some(obj) = value.as_object() else {
        return SnapshotLoadResult::Corrupted("snapshot root must be a JSON object".into());
    };
    match obj.get("version").and_then(Value::as_u64) {
        None | Some(1) => match serde_json::from_value::<LegacyLayoutV1>(value) {
            Ok(legacy) => {
                let migrated = LayoutSnapshot::from_legacy_v1(legacy);
                match migrated.validate() {
                    Ok(()) => SnapshotLoadResult::MigratedFromV1(migrated),
                    Err(err) => SnapshotLoadResult::Corrupted(err),
                }
            }
            Err(err) => SnapshotLoadResult::Corrupted(err.to_string()),
        },
        Some(v) if v == u64::from(CURRENT_SNAPSHOT_VERSION) => {
            match serde_json::from_value::<LayoutSnapshot>(value) {
                Ok(snapshot) => match snapshot.validate() {
                    Ok(()) => SnapshotLoadResult::Loaded(snapshot),
                    Err(err) => SnapshotLoadResult::Corrupted(err),
                },
                Err(err) => SnapshotLoadResult::Corrupted(err.to_string()),
            }
        }
        Some(v) => SnapshotLoadResult::FutureVersion {
            version: u32::try_from(v).unwrap_or(u32::MAX),
            raw: value,
        },
    }
}

/// Validates and writes a snapshot atomically via a sibling `.tmp` file.
pub fn save_snapshot_atomic(path: &Path, snapshot: &LayoutSnapshot) -> Result<(), String> {
    snapshot.validate()?;
    let encoded = serde_json::to_string_pretty(snapshot).map_err(|e| e.to_string())?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, encoded.as_bytes()).map_err(|e| e.to_string())?;
    if std::fs::rename(&tmp, path).is_err() {
        let _ = std::fs::remove_file(&tmp);
        std::fs::write(path, encoded.as_bytes()).map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn migrates_legacy_v1_layout_in_memory() {
        let raw = r#"{"last_route":"markdown","secondary_route":"api:requests","split_ratio":0.6,"hidden_nav_ids":["nav-db"]}"#;
        let SnapshotLoadResult::MigratedFromV1(snapshot) = parse_snapshot_str(raw) else {
            panic!("expected v1 migration");
        };
        assert_eq!(snapshot.version, CURRENT_SNAPSHOT_VERSION);
        assert_eq!(snapshot.hidden_nav_ids, ["nav-db"]);
        assert!(matches!(snapshot.center, SnapshotNode::Split { .. }));
    }

    #[test]
    fn preserves_unknown_modules_future_versions_and_rejects_corrupted_json() {
        // Unknown / disabled module item round-trips untouched.
        let v2 = r#"{
            "version": 2,
            "workspace": "demo",
            "center": {
                "kind": "pane",
                "active": "v1",
                "items": [
                    {"id": "v1", "type": "markdown.doc", "uri": "file:///D:/demo/a.md"},
                    {"id": "v2", "type": "third_party.custom", "uri": "ext://custom/42"}
                ]
            },
            "docks": [{"side": "left", "active": "api.collections", "size": 280.0, "visible": true}]
        }"#;
        let SnapshotLoadResult::Loaded(loaded) = parse_snapshot_str(v2) else {
            panic!("expected v2 load");
        };
        assert_eq!(loaded.workspace.as_deref(), Some("demo"));
        let SnapshotNode::Pane { items, .. } = &loaded.center else {
            panic!("expected pane");
        };
        assert_eq!(items.len(), 2);
        assert_eq!(items[1].item_type, "third_party.custom");

        // Future version is preserved without failing or rewriting.
        let future = r#"{"version": 99, "workspace": "demo", "experimental": true}"#;
        assert!(matches!(
            parse_snapshot_str(future),
            SnapshotLoadResult::FutureVersion { version: 99, .. }
        ));

        // Corrupted JSON & invalid active pointer are rejected cleanly.
        assert!(matches!(
            parse_snapshot_str("{not json"),
            SnapshotLoadResult::Corrupted(_)
        ));
        let bad_active = r#"{"version":2,"center":{"kind":"pane","active":"missing","items":[]}}"#;
        assert!(matches!(
            parse_snapshot_str(bad_active),
            SnapshotLoadResult::Corrupted(_)
        ));
    }
}
