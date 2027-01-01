use super::*;
use crate::components::Icon;
use gpui::{div, prelude::*, px, size};
use std::cell::RefCell;
use std::rc::Rc;

#[gpui::test]
fn notification_panel_deduplicates_tracks_unread_and_emits_actions(cx: &mut gpui::TestAppContext) {
    let events: Rc<RefCell<Vec<NotificationPanelEvent>>> = Rc::new(RefCell::new(Vec::new()));
    let events_sub = events.clone();

    let (panel, window) = cx.add_window_view(|_, cx| {
        let mut p = NotificationPanel::with_config(
            NotificationPanelConfig {
                max_items: 2,
                ..Default::default()
            },
            cx,
        );
        p.register_toolbar_item(
            NotificationToolbarItem::custom("custom-a", |_, _, _| div().child("A").into_any_element())
                .order(10),
            cx,
        );
        p.register_toolbar_icon("custom-b", Icon::Settings, "Settings", |_, _| {}, cx);
        p.set_empty_action_builder(
            Some(Rc::new(|_, _, _| {
                Some(
                    div()
                        .debug_selector(|| "empty-cta".into())
                        .child("Check")
                        .into_any_element(),
                )
            })),
            cx,
        );
        p
    });
    window.update(|_, cx| {
        cx.subscribe(&panel, move |_, event: &NotificationPanelEvent, _| {
            events_sub.borrow_mut().push(event.clone());
        })
        .detach();
    });
    window.simulate_resize(size(px(800.), px(260.)));
    window.run_until_parked();

    assert!(window.debug_bounds("empty-cta").is_some());
    panel.read_with(window, |p, _| {
        assert_eq!(p.toolbar_item_ids(), vec!["custom-b", "custom-a"]);
        assert_eq!(p.unread_count(), 0);
    });

    let mut id_error = 0;
    let mut id_busy = 0;
    panel.update(window, |p, cx| {
        assert!(p.unregister_toolbar_item("custom-b", cx));
        assert_eq!(p.toolbar_item_ids(), vec!["custom-a"]);

        id_busy = p.upsert(
            Some("task:1".into()),
            NotificationLevel::Info,
            "Installing",
            "working...",
            true,
            vec![],
            cx,
        );
        id_error = p.upsert(
            Some("lsp:rs".into()),
            NotificationLevel::Error,
            "LSP Failed",
            "missing rust-analyzer",
            false,
            vec![NotificationActionItem::new("install", "Install")],
            cx,
        );
        // Update same key bumps to top without adding a 3rd entry.
        let updated = p.upsert(
            Some("lsp:rs".into()),
            NotificationLevel::Warning,
            "LSP Warning",
            "retrying",
            false,
            vec![NotificationActionItem::new("retry", "Retry")],
            cx,
        );
        assert_eq!(updated, id_error);
        assert_eq!(p.items().len(), 2);
        assert_eq!(p.items()[0].id, id_error);
        assert_eq!(p.unread_count(), 2);
        assert_eq!(p.highest_unread_level(), Some(NotificationLevel::Warning));

        p.mark_all_read(cx);
        assert_eq!(p.unread_count(), 0);
        assert_eq!(p.highest_unread_level(), None);
    });
    window.run_until_parked();

    // Click action button on top card.
    let action_sel = Box::leak(format!("notif-action-{id_error}-0").into_boxed_str());
    let action_bounds = window.debug_bounds(action_sel).unwrap();
    window.simulate_click(action_bounds.center(), Default::default());
    window.run_until_parked();
    assert!(events.borrow().contains(&NotificationPanelEvent::ActionClicked {
        notification_id: id_error,
        action_id: "retry".into(),
    }));

    // Clear all preserves busy notification.
    let clear_bounds = window.debug_bounds("glint-notifications-clear").unwrap();
    window.simulate_click(clear_bounds.center(), Default::default());
    window.run_until_parked();
    panel.read_with(window, |p, _| {
        assert_eq!(p.items().len(), 1);
        assert_eq!(p.items()[0].id, id_busy);
    });
    assert!(events.borrow().contains(&NotificationPanelEvent::Cleared));

    // Close button emits CloseRequested.
    let close_bounds = window.debug_bounds("glint-notifications-close").unwrap();
    window.simulate_click(close_bounds.center(), Default::default());
    window.run_until_parked();
    assert!(
        events
            .borrow()
            .contains(&NotificationPanelEvent::CloseRequested)
    );
}
