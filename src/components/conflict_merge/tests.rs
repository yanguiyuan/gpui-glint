use super::*;
use crate::components::Icon;
use gpui::{SharedString, TestAppContext, px, size};
use std::cell::RefCell;
use std::rc::Rc;

const SAMPLE_CONFLICT: &str = "\
fn greet() {
<<<<<<< HEAD
    println!(\"hello from ours\");
=======
    println!(\"hello from theirs\");
>>>>>>> feature
}
";

#[test]
fn parses_standard_diff3_and_custom_width_markers() {
    let hunks = parse_conflict_hunks(SAMPLE_CONFLICT).unwrap();
    assert_eq!(hunks.len(), 1);
    assert_eq!(hunks[0].start_line, 2);
    assert_eq!(hunks[0].ours, "    println!(\"hello from ours\");\n");
    assert_eq!(hunks[0].base, None);
    assert_eq!(hunks[0].theirs, "    println!(\"hello from theirs\");\n");

    let diff3 = "<<<<<<< ours\na\n||||||| base\nb\n=======\nc\n>>>>>>> theirs\n";
    let hunks = parse_conflict_hunks(diff3).unwrap();
    assert_eq!(hunks.len(), 1);
    assert_eq!(hunks[0].ours, "a\n");
    assert_eq!(hunks[0].base.as_deref(), Some("b\n"));
    assert_eq!(hunks[0].theirs, "c\n");

    let custom = "<<<<<<<<< ours\nx\n=========\ny\n>>>>>>>>> theirs\n";
    let hunks = parse_conflict_hunks(custom).unwrap();
    assert_eq!(hunks.len(), 1);
    assert_eq!(hunks[0].ours, "x\n");
    assert_eq!(hunks[0].theirs, "y\n");
}

#[test]
fn rejects_nested_and_unterminated_markers() {
    let nested = "<<<<<<< a\n<<<<<<< b\n=======\n>>>>>>> b\n";
    assert!(parse_conflict_hunks(nested).is_err());

    let unterminated = "<<<<<<< a\nline\n=======\nother\n";
    assert!(parse_conflict_hunks(unterminated).is_err());
}

#[test]
fn resolves_single_and_all_hunks() {
    let hunks = parse_conflict_hunks(SAMPLE_CONFLICT).unwrap();
    let ours = resolve_hunk_in_text(SAMPLE_CONFLICT, &hunks[0], ConflictChoice::Ours);
    assert!(ours.contains("hello from ours"));
    assert!(!ours.contains("hello from theirs"));
    assert!(!has_conflict_markers(&ours));

    let both = resolve_hunk_in_text(SAMPLE_CONFLICT, &hunks[0], ConflictChoice::Both);
    assert!(both.contains("hello from ours"));
    assert!(both.contains("hello from theirs"));

    let two = "<<<<<<< a\n1\n=======\n2\n>>>>>>> b\nmid\n<<<<<<< a\n3\n=======\n4\n>>>>>>> b\n";
    let all_theirs = resolve_all_hunks(two, ConflictChoice::Theirs).unwrap();
    assert_eq!(all_theirs, "2\nmid\n4\n");
}

#[gpui::test]
fn conflict_merge_panel_resolves_resets_and_emits_events(cx: &mut TestAppContext) {
    let (panel, window) = cx.add_window_view(|_, cx| {
        ConflictMergePanel::with_config(
            ConflictMergePanelConfig {
                label: "src/main.rs".into(),
                language: "rust".into(),
                kind: ConflictKind::BothModified,
                original: SAMPLE_CONFLICT.into(),
                ..Default::default()
            },
            cx,
        )
    });
    let events = Rc::new(RefCell::new(Vec::<ConflictMergePanelEvent>::new()));
    let events_sub = events.clone();

    window.update(|_, cx| {
        cx.subscribe(&panel, move |_, event: &ConflictMergePanelEvent, _| {
            events_sub.borrow_mut().push(event.clone());
        })
        .detach();
    });

    panel.update(window, |p, cx| {
        assert_eq!(p.hunk_count(), 1);
        assert!(!p.is_dirty());
        assert!(p.has_markers());
        p.register_toolbar_item(
            ConflictMergeToolbarItem::icon("second", Icon::Refresh, "refresh", |_, _| {}).order(2),
            cx,
        );
        p.register_toolbar_item(
            ConflictMergeToolbarItem::icon("first", Icon::Sparkles, "auto", |_, _| {}).order(1),
            cx,
        );
        assert_eq!(
            p.toolbar_item_ids(),
            vec![SharedString::from("first"), SharedString::from("second")]
        );
    });
    window.simulate_resize(size(px(1000.), px(700.)));
    window.run_until_parked();

    // Resolve hunk 0 with ours.
    let ours_bounds = window.debug_bounds("conflict-hunk-ours-0").unwrap();
    window.simulate_click(ours_bounds.center(), Default::default());
    window.run_until_parked();
    panel.read_with(window, |p, cx| {
        assert!(p.is_dirty());
        assert!(!p.has_markers());
        assert_eq!(p.hunk_count(), 0);
        assert!(p.content(cx).contains("hello from ours"));
    });

    // Save emits Resolved when no conflict markers remain.
    let save_bounds = window.debug_bounds("conflict-merge-save").unwrap();
    window.simulate_click(save_bounds.center(), Default::default());
    window.run_until_parked();
    let recorded = events.borrow().clone();
    assert!(recorded.contains(&ConflictMergePanelEvent::DirtyChanged(true)));
    assert!(recorded.iter().any(|e| matches!(
        e,
        ConflictMergePanelEvent::Resolved { content } if content.contains("hello from ours")
    )));

    // Reset restores original conflict content.
    let reset_bounds = window.debug_bounds("conflict-merge-reset").unwrap();
    window.simulate_click(reset_bounds.center(), Default::default());
    window.run_until_parked();
    panel.read_with(window, |p, _| {
        assert!(!p.is_dirty());
        assert!(p.has_markers());
        assert_eq!(p.hunk_count(), 1);
    });
}
