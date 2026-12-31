//! Assemble feature-owned tool windows and connect history to the active pane.

use crate::Workbench;
use glint_workbench_core::dock::DockLayout;
#[cfg(any(feature = "api", feature = "agent"))]
use gpui::Entity;
use gpui::{App, WeakEntity};

pub(crate) fn register_builtin_tool_windows(
    docks: &mut DockLayout,
    workbench: WeakEntity<Workbench>,
    #[cfg(feature = "api")] api: Entity<glint_api::ApiView>,
    #[cfg(feature = "agent")] agent: Entity<glint_agent::AgentWorkspace>,
    cx: &mut App,
) {
    #[cfg(not(feature = "api"))]
    let _ = workbench;
    #[cfg(not(any(feature = "api", feature = "ide", feature = "agent")))]
    let _ = (docks, cx);

    #[cfg(any(feature = "api", feature = "ide", feature = "agent"))]
    let mut register = |side, tool| {
        assert!(
            docks.dock_tool(side, tool),
            "duplicate built-in tool window"
        );
    };

    #[cfg(feature = "api")]
    glint_api::tool_windows_ui::register_tool_windows(
        api,
        cx,
        move |summary, window, cx| {
            let _ = workbench.update(cx, |wb, cx| {
                crate::tab_bar_ui::open_api_request_tab(
                    wb,
                    crate::items::ApiRequestTarget {
                        workspace: &summary.workspace,
                        request_id: &summary.request_id,
                        name: &summary.name,
                        method: &summary.method,
                        url: &summary.url,
                    },
                    window,
                    cx,
                );
            });
        },
        &mut register,
    );
    #[cfg(feature = "ide")]
    glint_ide::items::register_tool_windows(cx, &mut register);
    #[cfg(feature = "agent")]
    glint_agent::tool_windows_ui::register_tool_windows(agent, cx, &mut register);
}
