use super::*;
use gpui::Entity;

fn row(label: &str, staged: bool) -> ChangeRow {
    ChangeRow::File {
        path: format!("/repo/{label}"),
        label: label.into(),
        depth: 0,
        status: Some(ChangeStatus::Modified),
        staged,
        additions: Some(3),
        deletions: Some(1),
        binary: false,
    }
}

fn rows() -> Vec<ChangeRow> {
    vec![
        ChangeRow::Group {
            title: "已暂存".into(),
            count: 1,
            staged: Some(true),
        },
        row("src/staged.rs", true),
        ChangeRow::Group {
            title: "未暂存".into(),
            count: 1,
            staged: Some(false),
        },
        row("src/work.rs", false),
    ]
}

fn panel(
    cx: &mut gpui::TestAppContext,
) -> (Entity<ChangeNavigation>, &mut gpui::VisualTestContext) {
    cx.add_window_view(|_, cx| {
        let mut panel = ChangeNavigation::new(cx).stage_controls(true);
        panel.set_rows(rows(), cx);
        panel
    })
}

#[gpui::test]
fn rows_keep_their_layer_and_offer_stage_checkboxes(cx: &mut gpui::TestAppContext) {
    let (_, window) = panel(cx);
    window.simulate_resize(gpui::size(px(280.), px(600.)));
    window.run_until_parked();
    // The same path can appear in both layers, so the layer is part of the row identity.
    assert!(
        window
            .debug_bounds("change-file:/repo/src/staged.rs:true")
            .is_some()
    );
    assert!(
        window
            .debug_bounds("change-file:/repo/src/work.rs:false")
            .is_some()
    );
    assert!(
        window
            .debug_bounds("stage-file:/repo/src/work.rs:false")
            .is_some()
    );
}

#[gpui::test]
fn clicking_a_row_reports_the_layer_it_belongs_to(cx: &mut gpui::TestAppContext) {
    let (panel, window) = panel(cx);
    let events = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let received = events.clone();
    let _observer = window.new(|cx: &mut Context<()>| {
        cx.subscribe(&panel, move |_, _, event: &ChangeNavigationEvent, _| {
            received.borrow_mut().push(event.clone())
        })
        .detach();
    });
    window.run_until_parked();
    let row = window
        .debug_bounds("change-file:/repo/src/staged.rs:true")
        .unwrap();
    window.simulate_click(row.center(), Default::default());
    window.run_until_parked();
    assert_eq!(
        *events.borrow(),
        vec![ChangeNavigationEvent::Select {
            path: "/repo/src/staged.rs".into(),
            staged: true,
        }]
    );
}

#[gpui::test]
fn the_group_checkbox_stages_the_whole_layer(cx: &mut gpui::TestAppContext) {
    let (panel, window) = panel(cx);
    let events = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let received = events.clone();
    let _observer = window.new(|cx: &mut Context<()>| {
        cx.subscribe(&panel, move |_, _, event: &ChangeNavigationEvent, _| {
            received.borrow_mut().push(event.clone())
        })
        .detach();
    });
    window.run_until_parked();
    let checkbox = window.debug_bounds("stage-group:false").unwrap();
    window.simulate_click(checkbox.center(), Default::default());
    window.run_until_parked();
    assert_eq!(
        *events.borrow(),
        vec![ChangeNavigationEvent::StageGroup {
            layer: false,
            staged: true
        }]
    );
}

#[gpui::test]
fn error_state_is_distinguishable_from_an_empty_list(cx: &mut gpui::TestAppContext) {
    let (panel, window) = cx.add_window_view(|_, cx| ChangeNavigation::new(cx));
    window.simulate_resize(gpui::size(px(280.), px(600.)));
    window.run_until_parked();
    assert!(window.debug_bounds("change-navigation-error").is_none());
    panel.update(window, |panel, cx| {
        panel.set_error("不在 Git 仓库中".into(), cx);
    });
    window.run_until_parked();
    assert!(window.debug_bounds("change-navigation-error").is_some());
    panel.update(window, |panel, cx| panel.set_rows(Vec::new(), cx));
    window.run_until_parked();
    assert!(window.debug_bounds("change-navigation-error").is_none());
}

#[gpui::test]
fn unknown_statistics_never_render_as_binary(cx: &mut gpui::TestAppContext) {
    let (panel, window) = cx.add_window_view(|_, cx| {
        let mut panel = ChangeNavigation::new(cx);
        panel.set_rows(
            vec![ChangeRow::File {
                path: "/repo/src/pending.rs".into(),
                label: "src/pending.rs".into(),
                depth: 0,
                status: Some(ChangeStatus::Modified),
                staged: false,
                // Counts were not loaded yet; that must not look like binary.
                additions: None,
                deletions: None,
                binary: false,
            }],
            cx,
        );
        panel
    });
    window.simulate_resize(gpui::size(px(280.), px(400.)));
    window.run_until_parked();
    assert!(window.debug_bounds("change-file-binary").is_none());
    panel.update(window, |panel, cx| {
        panel.set_rows(
            vec![ChangeRow::File {
                path: "/repo/logo.png".into(),
                label: "logo.png".into(),
                depth: 0,
                status: Some(ChangeStatus::Modified),
                staged: false,
                additions: None,
                deletions: None,
                binary: true,
            }],
            cx,
        )
    });
    window.run_until_parked();
    assert!(window.debug_bounds("change-file-binary").is_some());
}
