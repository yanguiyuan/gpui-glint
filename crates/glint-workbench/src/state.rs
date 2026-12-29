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

pub fn state_path() -> PathBuf {
    crate::cli_open::app_data_dir().join("workbench-state.json")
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
    load_from(&state_path())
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
    let tmp = path.with_file_name("workbench-state.json.tmp");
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
    save_to(&state_path(), state);
}

impl WorkbenchStateFile {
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
    use glint_agent::Page as Agent;
    use glint_api::Page as Api;
    match route {
        Route::Agent(Agent::Chat) => "agent:chat",
        Route::Agent(Agent::Projects) => "agent:projects",
        Route::Agent(Agent::Partners) => "agent:partners",
        Route::Agent(Agent::Channels) => "agent:channels",
        Route::Agent(Agent::Calendar) => "agent:calendar",
        Route::Agent(Agent::Workflows) => "agent:workflows",
        Route::Agent(Agent::Settings) => "agent:settings",
        Route::Agent(Agent::Vault) => "agent:vault",
        Route::Api(Api::Requests) => "api:requests",
        Route::Api(Api::Environments) => "api:environments",
        Route::Api(Api::Proxies) => "api:proxies",
        Route::Api(Api::History) => "api:history",
        Route::Api(Api::Mcp) => "api:mcp",
        Route::Api(Api::Vault) => "api:vault",
        Route::Api(Api::Plugins) => "api:plugins",
        Route::Plugins => "plugins",
        Route::Db => "db",
        Route::Markdown => "markdown",
        Route::Requirements => "requirements",
        Route::Review => "review",
        Route::Web => "web",
        Route::Apps => "apps",
    }
}

pub fn route_from_id(id: &str) -> Option<Route> {
    use glint_agent::Page as Agent;
    use glint_api::Page as Api;
    Some(match id {
        "agent:chat" => Route::Agent(Agent::Chat),
        "agent:projects" => Route::Agent(Agent::Projects),
        "agent:partners" => Route::Agent(Agent::Partners),
        "agent:channels" => Route::Agent(Agent::Channels),
        "agent:calendar" => Route::Agent(Agent::Calendar),
        "agent:workflows" => Route::Agent(Agent::Workflows),
        "agent:settings" => Route::Agent(Agent::Settings),
        "agent:vault" => Route::Agent(Agent::Vault),
        "api:requests" => Route::Api(Api::Requests),
        "api:environments" => Route::Api(Api::Environments),
        "api:proxies" => Route::Api(Api::Proxies),
        "api:history" => Route::Api(Api::History),
        "api:mcp" => Route::Api(Api::Mcp),
        "api:vault" => Route::Api(Api::Vault),
        "api:plugins" | "plugins" => Route::Plugins,
        "db" => Route::Db,
        "markdown" => Route::Markdown,
        "requirements" => Route::Requirements,
        "review" => Route::Review,
        "web" => Route::Web,
        "apps" => Route::Apps,
        _ => return None,
    })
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

    #[test]
    fn route_codec_covers_all_routes() {
        use glint_agent::Page as Agent;
        use glint_api::Page as Api;
        let all = [
            Route::Agent(Agent::Chat),
            Route::Agent(Agent::Projects),
            Route::Agent(Agent::Partners),
            Route::Agent(Agent::Channels),
            Route::Agent(Agent::Calendar),
            Route::Agent(Agent::Workflows),
            Route::Agent(Agent::Settings),
            Route::Agent(Agent::Vault),
            Route::Api(Api::Requests),
            Route::Api(Api::Environments),
            Route::Api(Api::Proxies),
            Route::Api(Api::History),
            Route::Api(Api::Mcp),
            Route::Api(Api::Vault),
            Route::Plugins,
            Route::Db,
            Route::Markdown,
            Route::Requirements,
            Route::Review,
            Route::Web,
            Route::Apps,
        ];
        for route in all {
            let id = route_to_id(route);
            assert_eq!(route_from_id(id), Some(route), "mismatch for {id}");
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
}
