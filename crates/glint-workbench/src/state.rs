use crate::navigation::Route;
use gpui::{Bounds, WindowBounds, point, px, size};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

const DEFAULT_WIDTH: f32 = 1440.0;
const DEFAULT_HEIGHT: f32 = 900.0;
const MIN_WIDTH: f32 = 1100.0;
const MAX_WIDTH: f32 = 3840.0;
const MIN_HEIGHT: f32 = 700.0;
const MAX_HEIGHT: f32 = 2160.0;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WorkbenchStateFile {
    pub window_width: Option<f32>,
    pub window_height: Option<f32>,
    pub window_x: Option<f32>,
    pub window_y: Option<f32>,
    pub window_maximized: bool,
    pub last_route: Option<String>,
    pub secondary_route: Option<String>,
    pub split_ratio: Option<f32>,
    pub hidden_nav_ids: Vec<String>,
}

fn state_path(dir: &Path) -> PathBuf {
    let name = if cfg!(feature = "markdown") {
        "workbench-state.json"
    } else {
        "workbench-state-no-markdown.json"
    };
    dir.join(name)
}

// Seed a reduced build from the full layout once. Never overwrite the full layout.
fn load_layout(dir: &Path) -> WorkbenchStateFile {
    let path = state_path(dir);
    if !cfg!(feature = "markdown") && !path.exists() {
        return load_from(&dir.join("workbench-state.json"));
    }
    load_from(&path)
}
pub fn load_from(path: &Path) -> WorkbenchStateFile {
    let content = match std::fs::read_to_string(path) {
        Ok(content) => content,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            return WorkbenchStateFile::default();
        }
        Err(err) => {
            tracing::warn!(path = %path.display(), error = %err, "failed to read workbench state");
            return WorkbenchStateFile::default();
        }
    };
    match serde_json::from_str::<WorkbenchStateFile>(&content) {
        Ok(state) => state,
        Err(err) => {
            tracing::warn!(path = %path.display(), error = %err, "invalid workbench state JSON; falling back to defaults");
            WorkbenchStateFile::default()
        }
    }
}

pub fn load() -> WorkbenchStateFile {
    load_layout(&crate::cli_open::app_data_dir())
}

pub fn save_to(path: &Path, state: &WorkbenchStateFile) {
    let Ok(encoded) = serde_json::to_string_pretty(state) else {
        tracing::warn!(path = %path.display(), "failed to serialize workbench state");
        return;
    };
    if let Some(parent) = path.parent()
        && let Err(err) = std::fs::create_dir_all(parent)
    {
        tracing::warn!(path = %parent.display(), error = %err, "failed to create workbench state directory");
        return;
    }
    let tmp = path.with_extension("json.tmp");
    if let Err(err) = std::fs::write(&tmp, encoded.as_bytes()) {
        tracing::warn!(path = %tmp.display(), error = %err, "failed to write temp workbench state");
        return;
    }
    if std::fs::rename(&tmp, path).is_err() {
        let _ = std::fs::remove_file(&tmp);
        if let Err(err) = std::fs::write(path, encoded.as_bytes()) {
            tracing::warn!(path = %path.display(), error = %err, "failed to save workbench state");
        }
    }
}

pub fn save(state: &WorkbenchStateFile) {
    save_to(&state_path(&crate::cli_open::app_data_dir()), state);
}

impl WorkbenchStateFile {
    /// Converts the flat v1 state file into a validated v2 `LayoutSnapshot` in memory.
    #[allow(dead_code)]
    pub fn to_layout_snapshot(&self) -> glint_platform::snapshot::LayoutSnapshot {
        glint_platform::snapshot::LayoutSnapshot::from_legacy_v1(
            glint_platform::snapshot::LegacyLayoutV1 {
                last_route: self.last_route.clone(),
                secondary_route: self.secondary_route.clone(),
                split_ratio: self.split_ratio,
                hidden_nav_ids: self.hidden_nav_ids.clone(),
            },
        )
    }

    pub fn restore_routes(&self) -> (Route, Option<Route>) {
        let primary = self.last_route.as_deref().and_then(route_from_id);
        let secondary = self.secondary_route.as_deref().and_then(route_from_id);
        let active = primary
            .or(secondary)
            .unwrap_or_else(crate::navigation::default_home_route);
        (
            active,
            secondary.filter(|other| other.module() != active.module()),
        )
    }

    pub fn clamped_size(&self) -> (f32, f32) {
        let width = self
            .window_width
            .filter(|v| v.is_finite())
            .unwrap_or(DEFAULT_WIDTH)
            .clamp(MIN_WIDTH, MAX_WIDTH);
        let height = self
            .window_height
            .filter(|v| v.is_finite())
            .unwrap_or(DEFAULT_HEIGHT)
            .clamp(MIN_HEIGHT, MAX_HEIGHT);
        (width, height)
    }

    pub fn resolve_window_bounds(&self, cx: &gpui::App) -> WindowBounds {
        let (width, height) = self.clamped_size();
        let target_size = size(px(width), px(height));
        let bounds = match (self.window_x, self.window_y) {
            (Some(x), Some(y)) if x.is_finite() && y.is_finite() => {
                let probe = point(px(x + 80.0), px(y + 24.0));
                let visible = cx
                    .displays()
                    .into_iter()
                    .any(|display| display.bounds().contains(&probe));
                if visible {
                    Bounds::new(point(px(x), px(y)), target_size)
                } else {
                    Bounds::centered(None, target_size, cx)
                }
            }
            _ => Bounds::centered(None, target_size, cx),
        };
        if self.window_maximized {
            WindowBounds::Maximized(bounds)
        } else {
            WindowBounds::Windowed(bounds)
        }
    }

    pub fn capture_window_bounds(&mut self, window: &gpui::Window) {
        let maximized = window.is_maximized();
        self.window_maximized = maximized;
        if !maximized {
            let b = window.bounds();
            self.window_x = Some(f32::from(b.origin.x));
            self.window_y = Some(f32::from(b.origin.y));
            self.window_width = Some(f32::from(b.size.width).max(MIN_WIDTH));
            self.window_height = Some(f32::from(b.size.height).max(MIN_HEIGHT));
        }
    }
}

pub fn route_to_id(route: Route) -> &'static str {
    // Both historical subpages have dedicated IDs despite sharing a rail item.
    match route {
        #[cfg(feature = "agent")]
        Route::Agent(glint_agent::Page::Vault) => "agent:vault",
        #[cfg(feature = "api")]
        Route::Api(glint_api::Page::Plugins) => "api:plugins",
        _ => crate::navigation::entry_for_route(route).saved_id,
    }
}

pub fn route_from_id(id: &str) -> Option<Route> {
    match id {
        "agent:settings" | "api:settings" | "preferences" => Some(Route::Settings),
        #[cfg(feature = "agent")]
        "agent:vault" => Some(Route::Agent(glint_agent::Page::Vault)),
        #[cfg(feature = "api")]
        "vault" | "secrets" => Some(Route::Api(glint_api::Page::Vault)),
        #[cfg(all(feature = "vault", not(feature = "api")))]
        "vault" | "secrets" => Some(Route::Vault),
        "api:plugins" | "extensions" => Some(Route::Plugins),
        _ => crate::navigation::nav_entries()
            .iter()
            .find(|entry| entry.saved_id == id)
            .map(|entry| entry.route),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_state_path(label: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        std::env::temp_dir()
            .join(format!("glint-wb-state-{label}-{nanos}"))
            .join("workbench-state.json")
    }

    #[cfg(all(feature = "agent", feature = "api", feature = "db"))]
    #[test]
    fn old_layout_resolves_aliases_and_never_mounts_a_module_twice() {
        let layout = |primary: &str, secondary: &str| {
            WorkbenchStateFile {
                last_route: Some(primary.into()),
                secondary_route: Some(secondary.into()),
                ..Default::default()
            }
            .restore_routes()
        };
        let chat = Route::Agent(glint_agent::Page::Chat);
        let requests = Route::Api(glint_api::Page::Requests);
        assert_eq!(
            layout("agent:settings", "api:plugins"),
            (Route::Settings, Some(Route::Plugins))
        );
        assert_eq!(layout("api:requests", "api:history"), (requests, None));
        assert_eq!(layout("missing", "db"), (Route::Db, None));
        assert_eq!(layout("db", "missing"), (Route::Db, None));
        assert_eq!(layout("missing", "other"), (chat, None));
    }

    #[cfg(all(feature = "db", feature = "review"))]
    #[test]
    fn full_layout_survives_a_reduced_build() {
        let full = temp_state_path("optional-module");
        let dir = full.parent().unwrap();
        std::fs::create_dir_all(dir).unwrap();
        let original = r#"{"last_route":"markdown","secondary_route":"db","split_ratio":0.61,"hidden_nav_ids":["nav-markdown","nav-req"]}"#;
        std::fs::write(&full, original).unwrap();
        let saved = load_layout(dir);
        assert_eq!(saved.split_ratio, Some(0.61));
        assert_eq!(saved.hidden_nav_ids, ["nav-markdown", "nav-req"]);
        #[cfg(feature = "markdown")]
        {
            assert_eq!(state_path(dir), full);
            assert_eq!(saved.restore_routes(), (Route::Markdown, Some(Route::Db)));
        }
        #[cfg(not(feature = "markdown"))]
        {
            assert_eq!(saved.restore_routes(), (Route::Db, None));
            assert_eq!(route_from_id("markdown"), None);
            let compact = WorkbenchStateFile {
                last_route: Some("review".into()),
                ..Default::default()
            };
            save_to(&state_path(dir), &compact);
            assert_eq!(load_layout(dir), compact);
            assert_eq!(std::fs::read_to_string(&full).unwrap(), original);
            std::fs::remove_file(state_path(dir)).unwrap();
        }
        std::fs::remove_file(&full).unwrap();
        std::fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn round_trips_state_file_and_handles_corrupted_json() {
        let path = temp_state_path("roundtrip");
        let original = WorkbenchStateFile {
            window_width: Some(1600.0),
            window_height: Some(960.0),
            window_x: Some(120.0),
            window_y: Some(80.0),
            window_maximized: true,
            last_route: Some("api:requests".into()),
            secondary_route: Some("db".into()),
            split_ratio: Some(0.58),
            hidden_nav_ids: vec!["nav-db".into(), "nav-req".into()],
        };
        save_to(&path, &original);
        assert_eq!(load_from(&path), original);

        std::fs::write(&path, "{not valid json").unwrap();
        assert_eq!(load_from(&path), WorkbenchStateFile::default());

        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[cfg(all(feature = "agent", feature = "api"))]
    #[test]
    fn legacy_route_ids_and_rail_aliases_remain_compatible() {
        use crate::navigation::entry_for_route;
        let vault = Route::Agent(glint_agent::Page::Vault);
        let settings = Route::Agent(glint_agent::Page::Settings);
        let plugins = Route::Api(glint_api::Page::Plugins);
        assert_eq!(route_to_id(vault), "agent:vault");
        assert_eq!(route_to_id(settings), "settings");
        assert_eq!(route_to_id(plugins), "api:plugins");
        assert_eq!(route_from_id("agent:vault"), Some(vault));
        assert_eq!(route_from_id("vault"), Some(Route::Api(glint_api::Page::Vault)));
        assert_eq!(route_from_id("secrets"), Some(Route::Api(glint_api::Page::Vault)));
        assert_eq!(route_from_id("agent:settings"), Some(Route::Settings));
        assert_eq!(route_from_id("api:settings"), Some(Route::Settings));
        assert_eq!(route_from_id("preferences"), Some(Route::Settings));
        assert_eq!(route_from_id("api:plugins"), Some(Route::Plugins));
        assert_eq!(route_from_id("extensions"), Some(Route::Plugins));
        assert_eq!(entry_for_route(vault).id, "nav-vault");
        assert_eq!(entry_for_route(settings).id, "nav-settings");
        assert_eq!(entry_for_route(plugins).id, "nav-plugins");
    }

    #[cfg(all(
        feature = "agent",
        feature = "api",
        feature = "db",
        feature = "req",
        feature = "review",
        feature = "web",
        feature = "apps"
    ))]
    #[test]
    fn route_codec_covers_all_routes() {
        use glint_agent::Page as Agent;
        use glint_api::Page as Api;
        // Pin existing workspace files independently of the live registry.
        let all = [
            (Route::Agent(Agent::Chat), "agent:chat"),
            (Route::Agent(Agent::Projects), "agent:projects"),
            (Route::Agent(Agent::Partners), "agent:partners"),
            (Route::Agent(Agent::Channels), "agent:channels"),
            (Route::Agent(Agent::Calendar), "agent:calendar"),
            (Route::Agent(Agent::Workflows), "agent:workflows"),
            (Route::Settings, "settings"),
            (Route::Agent(Agent::Vault), "agent:vault"),
            (Route::Api(Api::Requests), "api:requests"),
            (Route::Api(Api::Environments), "api:environments"),
            (Route::Api(Api::Proxies), "api:proxies"),
            (Route::Api(Api::History), "api:history"),
            (Route::Api(Api::Mcp), "api:mcp"),
            (Route::Api(Api::Vault), "api:vault"),
            (Route::Plugins, "plugins"),
            (Route::Db, "db"),
            #[cfg(feature = "markdown")]
            (Route::Markdown, "markdown"),
            (Route::Requirements, "requirements"),
            (Route::Review, "review"),
            (Route::Web, "web"),
            (Route::Apps, "apps"),
        ];
        for (route, id) in all {
            assert_eq!(route_to_id(route), id);
            assert_eq!(route_from_id(id), Some(route), "mismatch for {id}");
        }
        for entry in crate::navigation::nav_entries() {
            assert_eq!(route_from_id(route_to_id(entry.route)), Some(entry.route));
        }
        assert_eq!(route_from_id("unknown:page"), None);
    }

    #[test]
    fn clamped_size_enforces_bounds() {
        let too_small = WorkbenchStateFile {
            window_width: Some(400.0),
            window_height: Some(200.0),
            ..Default::default()
        };
        assert_eq!(too_small.clamped_size(), (MIN_WIDTH, MIN_HEIGHT));

        let too_large = WorkbenchStateFile {
            window_width: Some(9000.0),
            window_height: Some(5000.0),
            ..Default::default()
        };
        assert_eq!(too_large.clamped_size(), (MAX_WIDTH, MAX_HEIGHT));

        let invalid = WorkbenchStateFile {
            window_width: Some(f32::NAN),
            window_height: Some(f32::INFINITY),
            ..Default::default()
        };
        assert_eq!(invalid.clamped_size(), (DEFAULT_WIDTH, DEFAULT_HEIGHT));
    }

    #[test]
    fn converts_legacy_state_to_validated_v2_layout_snapshot() {
        let state = WorkbenchStateFile {
            last_route: Some("api:requests".into()),
            secondary_route: Some("db".into()),
            split_ratio: Some(0.55),
            hidden_nav_ids: vec!["nav-req".into()],
            ..Default::default()
        };
        let snapshot = state.to_layout_snapshot();
        assert!(snapshot.validate().is_ok());
        let encoded = serde_json::to_string(&snapshot).unwrap();
        assert!(matches!(
            glint_platform::snapshot::parse_snapshot_str(&encoded),
            glint_platform::snapshot::SnapshotLoadResult::Loaded(_)
        ));
    }
}
