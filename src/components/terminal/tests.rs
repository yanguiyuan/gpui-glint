use super::session::{
    TerminalColors, TerminalOutputLink, key_bytes, resolve_output_target, resolve_output_url,
};
use super::{
    TerminalPanel, TerminalPanelConfig, TerminalPanelEvent, TerminalToolbarItem,
};
use crate::components::Icon;
use crate::theme::ThemePreset;
use gpui::{Modifiers, div, prelude::*, px, size};
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

#[test]
fn key_bytes_handles_navigation_ctrl_and_app_cursor() {
    assert_eq!(key_bytes("enter", false, false, false, false), Some(b"\r".to_vec()));
    assert_eq!(key_bytes("tab", false, false, true, false), Some(b"\x1b[Z".to_vec()));
    assert_eq!(key_bytes("up", false, false, false, false), Some(b"\x1b[A".to_vec()));
    assert_eq!(key_bytes("up", false, false, false, true), Some(b"\x1bOA".to_vec()));
    assert_eq!(key_bytes("c", true, false, false, false), Some(vec![3]));
    assert_eq!(key_bytes("space", true, false, false, false), Some(vec![0]));
    assert_eq!(key_bytes("f", false, true, false, false), Some(b"\x1bf".to_vec()));
    assert_eq!(key_bytes("a", false, false, false, false), None);
}

#[test]
fn output_url_and_file_link_resolution() {
    let line = "see (https://example.com/docs/page?a=1).";
    let offset = line.find("example.com").unwrap();
    let (url, range) = resolve_output_url(line, offset).unwrap();
    assert_eq!(url, "https://example.com/docs/page?a=1");
    assert_eq!(&line[range], "https://example.com/docs/page?a=1");

    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("sample.rs");
    std::fs::write(&file, "fn main() {}\n").unwrap();
    let output = "error at sample.rs:12:4";
    let file_offset = output.find("sample.rs").unwrap();
    let (target, _) = resolve_output_target(output, file_offset, dir.path(), true).unwrap();
    assert_eq!(
        target,
        TerminalOutputLink::File {
            path: file,
            line: Some(12),
        }
    );

    let file_url = format!(
        "file://{}",
        dir.path()
            .join("sample.rs")
            .to_string_lossy()
            .replace('\\', "/")
    );
    let url_output = format!("open {file_url}:3");
    let (target, _) = resolve_output_target(&url_output, 6, dir.path(), true).unwrap();
    assert_eq!(
        target,
        TerminalOutputLink::File {
            path: dir.path().join("sample.rs"),
            line: Some(3),
        }
    );
}

#[test]
fn terminal_colors_cover_all_theme_presets() {
    for theme in ThemePreset::ALL {
        let colors = TerminalColors::for_theme(theme);
        assert_eq!(colors.background, theme.palette().workspace);
        assert_eq!(colors.foreground, theme.palette().text);
        assert_eq!(colors.cursor, theme.palette().accent);
    }
}

#[gpui::test]
fn terminal_panel_manages_tabs_and_top_right_toolbar_registration(
    cx: &mut gpui::TestAppContext,
) {
    let dir = tempfile::tempdir().unwrap();
    let events: Arc<std::sync::Mutex<Vec<TerminalPanelEvent>>> = Arc::default();
    let icon_clicks = Arc::new(AtomicUsize::new(0));

    let (panel, window) = cx.add_window_view(|_, cx| {
        let cfg = TerminalPanelConfig {
            working_directory: dir.path().to_path_buf(),
            auto_create_first_tab: false,
            ..TerminalPanelConfig::default()
        };
        let panel = TerminalPanel::with_config(cfg, cx);
        let captured = events.clone();
        cx.subscribe(&cx.entity(), move |_, _, event: &TerminalPanelEvent, _| {
            captured.lock().unwrap().push(event.clone());
        })
        .detach();
        panel
    });
    window.simulate_resize(size(px(960.), px(320.)));
    window.run_until_parked();

    panel.read_with(window, |p, _| {
        assert_eq!(p.tab_count(), 0);
        assert_eq!(p.active_tab_id(), None);
    });

    // Register a custom icon button and a custom element in the top-right toolbar.
    let clicks = icon_clicks.clone();
    panel.update(window, |p, cx| {
        p.register_toolbar_item(
            TerminalToolbarItem::icon("custom-action", Icon::Refresh, "Refresh", move |_, _| {
                clicks.fetch_add(1, Ordering::SeqCst);
            })
            .order(10)
            .debug_selector("test-term-tb-icon"),
            cx,
        );
        p.register_toolbar_element(
            "custom-badge",
            |_, _, _| {
                div()
                    .debug_selector(|| "test-term-tb-badge".into())
                    .child("env")
                    .into_any_element()
            },
            cx,
        );
        assert_eq!(p.toolbar_item_ids(), vec!["custom-badge", "custom-action"]);
    });
    window.run_until_parked();

    let icon_bounds = window.debug_bounds("test-term-tb-icon").unwrap();
    assert!(window.debug_bounds("test-term-tb-badge").is_some());
    window.simulate_click(icon_bounds.center(), Modifiers::default());
    assert_eq!(icon_clicks.load(Ordering::SeqCst), 1);

    // Unregister custom badge.
    panel.update(window, |p, cx| {
        assert!(p.unregister_toolbar_item("custom-badge", cx));
        assert_eq!(p.toolbar_item_ids(), vec!["custom-action"]);
    });
    window.run_until_parked();
    assert!(window.debug_bounds("test-term-tb-badge").is_none());

    // Add, switch, and close tabs cleanly.
    let (tab1, tab2) = panel.update(window, |p, cx| {
        let t1 = p.new_tab(None, cx).unwrap();
        let t2 = p.new_tab(None, cx).unwrap();
        assert_eq!(p.tab_count(), 2);
        assert_eq!(p.active_tab_id(), Some(t2));
        p.select_tab(t1, None, cx);
        assert_eq!(p.active_tab_id(), Some(t1));
        (t1, t2)
    });
    panel.update(window, |p, cx| {
        p.close_tab(tab1, None, cx);
        assert_eq!(p.active_tab_id(), Some(tab2));
        p.close_tab(tab2, None, cx);
        assert_eq!(p.tab_count(), 0);
        p.stop_all(cx);
    });
    window.run_until_parked();

    assert!(
        events
            .lock()
            .unwrap()
            .contains(&TerminalPanelEvent::AllTabsClosed)
    );
}

#[gpui::test]
fn terminal_panel_respects_max_tabs_limit(cx: &mut gpui::TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let hit_limit = Arc::new(AtomicUsize::new(0));
    let (panel, window) = cx.add_window_view(|_, cx| {
        let cfg = TerminalPanelConfig {
            working_directory: dir.path().to_path_buf(),
            max_tabs: 2,
            auto_create_first_tab: false,
            ..TerminalPanelConfig::default()
        };
        let panel = TerminalPanel::with_config(cfg, cx);
        let flag = hit_limit.clone();
        cx.subscribe(&cx.entity(), move |_, _, event: &TerminalPanelEvent, _| {
            if matches!(event, TerminalPanelEvent::MaxTabsReached { limit: 2 }) {
                flag.fetch_add(1, Ordering::SeqCst);
            }
        })
        .detach();
        panel
    });
    panel.update(window, |p, cx| {
        assert!(p.new_tab(None, cx).is_some());
        assert!(p.new_tab(None, cx).is_some());
        assert!(p.new_tab(None, cx).is_none());
        assert_eq!(p.tab_count(), 2);
        p.stop_all(cx);
    });
    window.run_until_parked();
    assert_eq!(hit_limit.load(Ordering::SeqCst), 1);
}
