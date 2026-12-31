mod activity_ui;
mod api_ui;
mod app_icon;
mod background_tasks_ui;
mod collection_import;
mod collection_ui;
mod commands;
mod curl;
mod curl_ui;
mod directory_ui;
mod environment;
mod environment_host;
mod environment_ui;
mod hosting;
mod http;
mod json_path;
mod json_picker_ui;
mod mcp;
mod mcp_history;
mod mcp_history_ui;
mod mcp_result_view;
mod mcp_tools;
mod mcp_ui;
mod tool_history_ui;
mod tool_sources;
pub mod tool_windows_ui;
pub use tool_history_ui::ToolHistorySidebar;
mod model;
mod navigation;
mod oauth;
mod oauth_ui;
mod pair_ui;
mod plugin_ui;
mod plugins;
pub use glint_plugin_host::{
    EditorActionTarget, ManagedApp, ResolvedEditorAction, ResolvedLanguageServer,
    ResolvedWebSidebar, ResolvedWebTweak, ResolvedWebTweakToolbarAction, WebSidebarGroupBy,
    WebSidebarPanel,
};
pub use plugins::{bundled_plugins, validate_manifest as validate_plugin_manifest};
mod post_actions;
mod presigned_upload;
mod proxy_capture_ui;
mod proxy_service;
mod proxy_ui;
mod request_config_ui;
mod request_editor;
mod request_execution;
mod request_fingerprint;
pub mod request_item_ui;
pub use request_item_ui as request_item;
mod request_preview_ui;
mod request_window;
mod response_ui;
mod shell_ui;
mod sse;
mod storage;
mod template;
mod theme_ui;
mod triggers;
mod ui_helpers;
mod update_ui;
mod updater;
mod version_diff;
mod version_history;
mod websocket;
mod websocket_ui;
mod workspace_adapter;
mod workspace_host;
mod workspace_service;
mod workspace_transfer;
mod workspace_transfer_ui;
mod workspace_ui;

pub use hosting::{Page, PreloadedWorkbench, preload_workbench};
use ui_helpers::{method_color, record_time, status_label, tab_button};
pub use api_ui::{ApiHistorySummary, ApiRequestSummary, ApiView};
/// Compatibility name for existing embedders. New hosts should use [ApiView].
pub use api_ui::ApiView as Workbench;
pub use navigation::NAVIGATION;
use api_ui::{GroupEdit, PairInput, TabCloseMode, TraceEntry};

use environment::EnvironmentVariables;
use gpui::{
    App, AppContext, Bounds, ClipboardItem, Context, Entity, FocusHandle, Focusable, FontWeight,
    KeyBinding, Subscription, Task, TitlebarOptions, Window, WindowBounds, WindowOptions, div, img,
    point, prelude::*, px, rgb, size,
};
use gpui_glint::{
    components::{
        AppLayout, Button, ButtonKind, ButtonSize, Checkbox, ClosableTab, ClosableTabs, CodeCard,
        CommandItem, CommandPalette, CommandPaletteEvent, DataTable, Dialog, DropdownMenu,
        GlintAssets, Icon, IconButton, MenuItem, Popover, SearchInput, SegmentOption,
        SegmentedControl, Select, SelectEvent, SelectField, SelectFieldEvent, SelectOption, Switch,
        TableCell, TableColumn, TableEvent, TableRow, TextCompletion, TextEntry,
        TextReferenceResolver, Toast, ToastHost, ToastKind, Tooltip, TreeDrop, TreeListItem,
        bind_code_card_keys, bind_text_entry_keys,
    },
    theme::ThemePreset,
};
use http::{HttpResponse, PreparedRequest};
use model::{BodyFormat, Draft, Pair, Record, Request, RequestGroups};
use std::collections::{HashMap, HashSet};
use std::time::Instant;

gpui::actions!(
    api_workbench,
    [SendRequest, SaveRequest, SearchCommands, SearchResponse]
);

/// Handle API product CLI protocols and the installer guard before opening a window.
/// Returns true if the process should exit without starting GPUI.
pub fn handle_product_command() -> bool {
    if handle_background_command() {
        return true;
    }
    let mut args = std::env::args_os().skip(1);
    let action = args.next();
    if action
        .as_deref()
        .is_some_and(|arg| arg == "--version" || arg == "-V")
    {
        println!("Glint API {}", updater::VERSION);
        return true;
    }
    if action.as_deref() == Some(std::ffi::OsStr::new("--check-update")) {
        match updater::check_blocking() {
            Ok(update) => println!(
                "{}",
                serde_json::json!({
                    "currentVersion": updater::VERSION,
                    "availableVersion": update.as_ref().map(|update| update.version.to_string()),
                    "releaseUrl": update.as_ref().map(updater::Update::release_url),
                })
            ),
            Err(error) => {
                eprintln!("{error}");
                std::process::exit(1);
            }
        }
        return true;
    }
    if action.as_deref() == Some(std::ffi::OsStr::new("--download-release")) {
        let result = args
            .next()
            .and_then(|value| value.into_string().ok())
            .ok_or("缺少发布版本".to_owned())
            .and_then(|version| {
                args.next()
                    .ok_or("缺少下载目录".to_owned())
                    .and_then(|directory| {
                        updater::download_release(&version, std::path::Path::new(&directory))
                    })
            });
        match result {
            Ok(path) => println!("{}", path.display()),
            Err(error) => {
                eprintln!("{error}");
                std::process::exit(1);
            }
        }
        return true;
    }
    if action.as_deref() == Some(std::ffi::OsStr::new("--apply-update")) {
        let result = args
            .next()
            .ok_or("缺少更新任务路径".to_owned())
            .and_then(|path| updater::run_helper(std::path::Path::new(&path)));
        if let Err(error) = result {
            eprintln!("{error}");
            std::process::exit(1);
        }
        return true;
    }
    if let Err(error) = updater::ensure_not_installing() {
        eprintln!("{error}");
        std::process::exit(1);
    }
    false
}

pub fn run() {
    if handle_product_command() {
        return;
    }
    glint_runtime::logging::init("glint-api");
    let _instance_guard = match mcp::workbench_guard() {
        Ok(Some(guard)) => guard,
        Ok(None) => return,
        Err(error) => {
            tracing::error!(error = %error, "failed to lock glint-api workbench");
            eprintln!("无法锁定 Glint API 工作台：{error}");
            std::process::exit(1);
        }
    };
    gpui_platform::application()
        .with_assets(GlintAssets)
        .run(|cx: &mut App| {
            app_icon::install();
            gpui_glint::desktop::install_appearance_preferences(cx);
            initialize(cx);
            let bounds = Bounds::centered(None, size(px(1440.), px(900.)), cx);
            cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    window_min_size: Some(size(px(1050.), px(700.))),
                    titlebar: Some(TitlebarOptions {
                        title: Some("Glint API".into()),
                        appears_transparent: true,
                        traffic_light_position: Some(point(px(16.), px(14.))),
                        ..Default::default()
                    }),
                    ..Default::default()
                },
                |window, cx| {
                    let app = cx.new(ApiView::new);
                    let closing = app.downgrade();
                    window.on_window_should_close(cx, move |_, cx| {
                        let _ = closing.update(cx, |app, cx| app.persist(cx));
                        true
                    });
                    let focus = app.read(cx).focus.clone();
                    window.focus(&focus, cx);
                    app
                },
            )
            .expect("无法打开 API 工作台窗口");
            cx.activate(true);
        });
}

#[cfg(test)]
mod collection_rename_tests;
#[cfg(test)]
mod persistence_tests;

/// Registers API editor shortcuts in the hosting application.
pub fn initialize(cx: &mut App) {
    bind_text_entry_keys(cx);
    bind_code_card_keys(cx);
    cx.bind_keys([
        KeyBinding::new(
            "cmd-enter",
            SendRequest,
            Some("ApiWorkbench > GlassCodeCard"),
        ),
        KeyBinding::new(
            "ctrl-enter",
            SendRequest,
            Some("ApiWorkbench > GlassCodeCard"),
        ),
        KeyBinding::new("cmd-enter", SendRequest, Some("ApiWorkbench")),
        KeyBinding::new("ctrl-enter", SendRequest, Some("ApiWorkbench")),
        KeyBinding::new("cmd-s", SaveRequest, Some("ApiWorkbench")),
        KeyBinding::new("ctrl-s", SaveRequest, Some("ApiWorkbench")),
        KeyBinding::new("cmd-f", SearchResponse, Some("ApiWorkbench")),
        KeyBinding::new("ctrl-f", SearchResponse, Some("ApiWorkbench")),
        KeyBinding::new("cmd-k", SearchCommands, Some("ApiWorkbench")),
        KeyBinding::new("ctrl-k", SearchCommands, Some("ApiWorkbench")),
    ]);
}

/// Handles the API subprocess protocols before starting a GUI.
pub fn handle_background_command() -> bool {
    if let Some(action) = std::env::args().nth(1) {
        if action == "--mcp" || action == "--mcp-config" {
            let result = if action == "--mcp" {
                mcp::proxy()
            } else {
                mcp::configuration().map(|config| println!("{}", config))
            };
            if let Err(error) = result {
                eprintln!("{error}");
                std::process::exit(1);
            }
            return true;
        }
    }
    if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("--plugin-worker")) {
        if !plugins::worker() {
            std::process::exit(1);
        }
        return true;
    }
    false
}

/// Shares the API data-store ownership lock with standalone Glint API.
pub fn workbench_guard() -> Result<Option<std::fs::File>, String> {
    mcp::workbench_guard()
}
