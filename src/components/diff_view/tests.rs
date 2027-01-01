use super::*;
use crate::components::{DiffLine, DiffLineKind, DiffStyle, Icon};
use gpui::{SharedString, TestAppContext, px, size};
use std::cell::RefCell;
use std::rc::Rc;

fn sample_lines() -> Vec<DiffLine> {
    vec![
        DiffLine {
            kind: DiffLineKind::Context,
            old_number: Some(1),
            new_number: Some(1),
            text: "fn hello() {".into(),
        },
        DiffLine {
            kind: DiffLineKind::Deleted,
            old_number: Some(2),
            new_number: None,
            text: "    println!(\"old\");".into(),
        },
        DiffLine {
            kind: DiffLineKind::Added,
            old_number: None,
            new_number: Some(2),
            text: "    println!(\"new\");".into(),
        },
        DiffLine {
            kind: DiffLineKind::Context,
            old_number: Some(3),
            new_number: Some(3),
            text: "}".into(),
        },
    ]
}

#[gpui::test]
fn diff_view_panel_handles_stats_toggles_peers_and_toolbar(cx: &mut TestAppContext) {
    let (panel, window) = cx.add_window_view(|_, cx| {
        let config = DiffViewPanelConfig {
            badge: "HEAD → 已暂存".into(),
            path: "src/lib.rs".into(),
            show_edit_source_button: true,
            diff_style: DiffStyle::Classic,
            ..Default::default()
        };
        DiffViewPanel::from_lines("rust", sample_lines(), config, cx)
    });
    let events = Rc::new(RefCell::new(Vec::<DiffViewPanelEvent>::new()));
    let events_sub = events.clone();

    window.update(|_, cx| {
        cx.subscribe(&panel, move |_, event: &DiffViewPanelEvent, _| {
            events_sub.borrow_mut().push(event.clone());
        })
        .detach();
    });

    panel.update(window, |p, cx| {
        assert_eq!(p.card().unwrap().read(cx).stats(), (1, 1));
        p.register_toolbar_item(
            DiffViewToolbarItem::icon("second", Icon::Refresh, "refresh", |_, _| {}).order(2),
            cx,
        );
        p.register_toolbar_item(
            DiffViewToolbarItem::icon("first", Icon::Search, "search", |_, _| {}).order(1),
            cx,
        );
        assert_eq!(
            p.toolbar_item_ids(),
            vec![SharedString::from("first"), SharedString::from("second")]
        );
        p.set_peers(
            vec![
                DiffViewPeer::new("a.rs", "src/a.rs"),
                DiffViewPeer::new("b.rs", "src/b.rs"),
            ],
            0,
            cx,
        );
    });
    window.simulate_resize(size(px(1000.), px(600.)));
    window.run_until_parked();

    for sel in [
        "diff-view-style-toggle",
        "diff-view-wrap-toggle",
        "diff-view-edit-source",
        "diff-view-peer-next",
    ] {
        let bounds = window.debug_bounds(sel).unwrap();
        window.simulate_click(bounds.center(), Default::default());
        window.run_until_parked();
    }

    let recorded = events.borrow().clone();
    assert!(recorded.contains(&DiffViewPanelEvent::DiffStyleChanged(DiffStyle::Bridge)));
    assert!(recorded.contains(&DiffViewPanelEvent::SoftWrapChanged(false)));
    assert!(recorded.contains(&DiffViewPanelEvent::OpenSourceFile {
        path: "src/lib.rs".into(),
    }));
    assert!(recorded.contains(&DiffViewPanelEvent::NavigatePeer {
        index: 1,
        path: "src/b.rs".into(),
    }));
}
