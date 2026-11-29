//! Shared application and Dock menus for the Agent and Workbench hosts.
use std::{cell::Cell, path::PathBuf, rc::Rc};

use crate::AgentWorkspace;
use gpui::{
    App, AppContext, Context, Global, KeyBinding, Menu, MenuItem, Render, Window, WindowHandle,
};

gpui::actions!(
    glint_desktop,
    [ShowMainWindow, OpenProject, Settings, Quit, Minimize, Zoom]
);

#[derive(Clone, Debug, PartialEq, gpui::Action)]
#[action(no_json)]
struct RecentProject(PathBuf);

struct Desktop {
    title: &'static str,
    projects: Vec<(String, PathBuf)>,
    reopen: Rc<dyn Fn(&mut App)>,
}
impl Global for Desktop {}

pub fn reopen(cx: &mut App) {
    if let Some(reopen) = cx
        .try_global::<Desktop>()
        .map(|desktop| desktop.reopen.clone())
    {
        reopen(cx);
    }
}

pub fn install<T: Render>(
    cx: &mut App,
    title: &'static str,
    open_window: fn(&mut App) -> WindowHandle<T>,
    agent: fn(&mut T, &mut Window, &mut Context<T>) -> gpui::Entity<AgentWorkspace>,
    flush: fn(&mut T, &mut Context<T>) -> bool,
) {
    let window = Rc::new(Cell::new(None::<WindowHandle<T>>));
    let shown = window.clone();
    let show = Rc::new(move |cx: &mut App| {
        let handle = shown
            .get()
            .filter(|handle| {
                handle
                    .update(cx, |_, window, _| window.activate_window())
                    .is_ok()
            })
            .unwrap_or_else(|| {
                let handle = open_window(cx);
                shown.set(Some(handle));
                handle
            });
        cx.activate(true);
        handle
    });
    let handle = show(cx);
    let reopen_window = show.clone();
    cx.set_global(Desktop {
        title,
        projects: Vec::new(),
        reopen: Rc::new(move |cx| {
            reopen_window(cx);
        }),
    });
    cx.on_action(|_: &ShowMainWindow, cx| reopen(cx));
    let main = show.clone();
    cx.on_action(move |_: &OpenProject, cx| {
        let _ = main(cx).update(cx, |app, window, cx| {
            agent(app, window, cx).update(cx, |agent, cx| agent.open_project(cx));
        });
    });
    let main = show.clone();
    cx.on_action(move |action: &RecentProject, cx| {
        let _ = main(cx).update(cx, |app, window, cx| {
            agent(app, window, cx)
                .update(cx, |agent, cx| agent.choose_project(action.0.clone(), cx));
        });
    });
    let main = show;
    cx.on_action(move |_: &Settings, cx| {
        let _ = main(cx).update(cx, |app, window, cx| {
            agent(app, window, cx).update(cx, |agent, cx| agent.open_settings(window, cx));
        });
    });
    cx.on_action(|_: &Minimize, cx| {
        if let Some(handle) = cx.active_window() {
            let _ = cx.update_window(handle, |_, window, _| window.minimize_window());
        }
    });
    cx.on_action(|_: &Zoom, cx| {
        if let Some(handle) = cx.active_window() {
            let _ = cx.update_window(handle, |_, window, _| window.zoom_window());
        }
    });
    cx.on_action(move |_: &Quit, cx| {
        if window.get().is_none_or(|window| {
            window
                .update(cx, |app, _, cx| flush(app, cx))
                .unwrap_or(true)
        }) {
            cx.quit();
        }
    });
    cx.bind_keys([
        KeyBinding::new("cmd-o", OpenProject, None),
        KeyBinding::new("cmd-q", Quit, None),
        KeyBinding::new("cmd-m", Minimize, None),
    ]);
    refresh(cx);
    let _ = handle.update(cx, |app, window, cx| {
        agent(app, window, cx).update(cx, |agent, cx| recent_projects(agent, cx));
    });
}

pub(crate) fn recent_projects(workspace: &AgentWorkspace, cx: &mut App) {
    let Some(desktop) = cx.try_global::<Desktop>() else {
        return;
    };
    let history = &workspace.history;
    let mut previous: Vec<_> = desktop.projects.iter().map(|(_, path)| path).collect();
    if previous.is_empty() {
        let mut sessions: Vec<_> = history.sessions.iter().collect();
        sessions.sort_by_key(|session| std::cmp::Reverse(session.updated));
        previous.extend(
            sessions
                .into_iter()
                .filter_map(|session| session.project.as_ref()),
        );
    }
    let mut seen = std::collections::HashSet::new();
    let projects: Vec<_> = history
        .active()
        .project
        .iter()
        .chain(previous)
        .chain(history.projects.iter().rev())
        .filter(|path| history.projects.contains(path) && seen.insert(*path))
        .take(8)
        .map(|path| {
            (
                crate::project_grouping::project_label(history, path),
                path.clone(),
            )
        })
        .collect();
    if projects != desktop.projects {
        cx.global_mut::<Desktop>().projects = projects;
        refresh(cx);
    }
}

fn refresh(cx: &App) {
    let desktop = cx.global::<Desktop>();
    let recent = || {
        desktop
            .projects
            .iter()
            .map(|(title, path)| MenuItem::action(title.clone(), RecentProject(path.clone())))
    };
    let mut file = vec![MenuItem::action("打开项目…", OpenProject)];
    if !desktop.projects.is_empty() {
        file.push(MenuItem::submenu(Menu::new("最近项目").items(recent())));
    }
    cx.set_menus([
        Menu::new(desktop.title).items([
            MenuItem::action("设置…", Settings),
            MenuItem::separator(),
            MenuItem::action(format!("退出 {}", desktop.title), Quit),
        ]),
        Menu::new("文件").items(file),
        // GPUI uses this name to register AppKit's managed windows menu.
        Menu::new("Window").items([
            MenuItem::action("显示主窗口", ShowMainWindow),
            MenuItem::action("最小化", Minimize),
            MenuItem::action("缩放", Zoom),
            MenuItem::separator(),
        ]),
    ]);
    let mut dock = vec![
        MenuItem::action("显示主窗口", ShowMainWindow),
        MenuItem::action("打开项目…", OpenProject),
    ];
    if !desktop.projects.is_empty() {
        dock.push(MenuItem::separator());
        dock.extend(recent());
    }
    cx.set_dock_menu(dock);
}
