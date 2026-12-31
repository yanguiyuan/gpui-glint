use super::*;
use glint_platform::NavEntry;

pub const NAVIGATION: &[NavEntry<()>] = &[NavEntry {
    id: "nav-web",
    icon: Icon::Compass,
    title: "AI 网页",
    keywords: "web browser webview sites 网页 浏览器",
    shortcut_slot: Some(7),
    route: (),
    saved_id: "web",
    order: 160,
    toggleable: true,
}];

/// Facts about the shell layout. A main-window menu cannot cover a detached WebView.
#[derive(Clone, Copy, Debug, Default)]
pub struct WebHostState {
    pub in_main_pane: bool,
    pub in_popout: bool,
    pub main_overlay: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[gpui::test]
    fn only_overlays_in_the_host_window_cover_a_web_session(cx: &mut gpui::TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let web = cx.new(|cx| {
            WebWorkspace::new_with_paths(
                dir.path().join("apps.json"),
                dir.path().join("profiles"),
                None,
                cx,
            )
        });
        let transitions = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let events = transitions.clone();
        web.update(cx, |web, cx| {
            web.active_app_id = Some("example".into());
            let sidebar = WebRightSidebar {
                id: "history".into(),
                title: "History".into(),
                app_ids: vec!["example".into()],
                url_patterns: Vec::new(),
                default_open: true,
                width: 300.,
                view: cx.new(|_| ToastHost::new()).into(),
                on_active_changed: Some(std::rc::Rc::new(move |active, _| {
                    events.borrow_mut().push(active);
                })),
            };
            web.set_right_sidebars(vec![sidebar], cx);
            let mut state = WebHostState {
                in_main_pane: true,
                main_overlay: true,
                ..Default::default()
            };
            web.set_host_state(state, cx);
            assert!(web.active_in_host && web.has_overlay());
            state.in_popout = true;
            state.in_main_pane = false;
            web.set_host_state(state, cx);
            assert!(web.active_in_host && !web.has_overlay());
            web.pending_remove_app_id = Some("example".into());
            assert!(web.has_overlay());
            web.set_host_state(WebHostState::default(), cx);
            assert!(!web.active_in_host);
        });
        cx.run_until_parked();
        // Moving to a popout should not restart a running sidebar.
        assert_eq!(*transitions.borrow(), [false, true, false]);
    }
}
