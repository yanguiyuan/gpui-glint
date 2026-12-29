use super::*;

fn hover(window: &mut gpui::VisualTestContext, selector: &'static str) {
    let bounds = window.debug_bounds(selector).unwrap();
    window.simulate_event(gpui::MouseMoveEvent {
        position: bounds.center(),
        ..Default::default()
    });
}

#[gpui::test]
fn request_tree_context_menu_collapses_and_expands_all_directories(cx: &mut gpui::TestAppContext) {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("tree-context.sqlite3");
    let (host, window) = cx.add_window_view(|_, cx| {
        let mut host = Workbench::with_store(storage::Store::open(&path).unwrap(), cx);
        let woa = host.workspace.create_collection("WOA").unwrap();
        host.workspace
            .create_directory(woa, "", "应用消息")
            .unwrap();
        host.workspace
            .create_directory(woa, "应用消息", "回调")
            .unwrap();
        let admin = host.workspace.create_collection("Admin").unwrap();
        host.workspace.create_directory(admin, "", "权限").unwrap();
        host
    });
    window.run_until_parked();

    let tree_bounds = window
        .debug_bounds("request-tree")
        .expect("request-tree should be rendered");
    window.simulate_mouse_down(
        tree_bounds.center(),
        gpui::MouseButton::Right,
        gpui::Modifiers::default(),
    );
    window.run_until_parked();
    assert!(window.debug_bounds("tree-collapse-all").is_some());
    assert!(window.debug_bounds("tree-expand-all").is_some());

    // Right-clicking a directory shows directory actions alongside collapse/expand all.
    let dir_bounds = window
        .debug_bounds("request-directory:0:应用消息")
        .expect("directory row should be rendered");
    window.simulate_mouse_down(
        dir_bounds.center(),
        gpui::MouseButton::Right,
        gpui::Modifiers::default(),
    );
    window.run_until_parked();
    assert!(
        window
            .debug_bounds("tree-context-dir-action:0:应用消息:0")
            .is_some()
    );
    assert!(
        window
            .debug_bounds("tree-context-dir-action:0:应用消息:3")
            .is_some()
    );
    assert!(window.debug_bounds("tree-collapse-all").is_some());

    host.update(window, |host, cx| {
        assert!(host.collection_tree.read(cx).tree_context_menu.is_some());
        host.collapse_all_directories(cx);
        let tree = host.collection_tree.read(cx);
        assert!(tree.tree_context_menu.is_none());
        assert!(tree.collapsed_directories.contains(&(0, String::new())));
        assert!(tree.collapsed_directories.contains(&(0, "应用消息".into())));
        assert!(
            tree.collapsed_directories
                .contains(&(0, "应用消息/回调".into()))
        );
        assert!(tree.collapsed_directories.contains(&(1, String::new())));
        assert!(tree.collapsed_directories.contains(&(1, "权限".into())));
        assert!(tree.all_directories_collapsed(&host.workspace.collections));

        host.expand_all_directories(cx);
        let tree = host.collection_tree.read(cx);
        assert!(tree.collapsed_directories.is_empty());
        assert!(!tree.all_directories_collapsed(&host.workspace.collections));
    });
}

#[gpui::test]
fn request_delete_requires_confirmation_and_supports_dismissal(cx: &mut gpui::TestAppContext) {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("workspace.sqlite3");
    let (host, window) = cx.add_window_view(|_, cx| {
        let mut host = Workbench::with_store(storage::Store::open(&path).unwrap(), cx);
        host.group_edit = Some(GroupEdit::CreateCollection);
        host.group_name.update(cx, |e, cx| e.set_value("API", cx));
        host.save_group(cx);
        host.add_request(cx);
        host
    });
    for dismissal in ["cancel", "escape", "outside"] {
        hover(window, "request-leaf:0");
        let more = window.debug_bounds("request-more:0").unwrap();
        window.simulate_click(more.center(), gpui::Modifiers::default());
        let trigger = window.debug_bounds("delete-request:0").unwrap();
        window.simulate_click(trigger.center(), gpui::Modifiers::default());
        host.read_with(window, |host, cx| {
            assert_eq!(host.workspace.len(), 1);
            assert_eq!(
                host.collection_tree.read(cx).tree_delete,
                Some(model::TreeNode::Request(0))
            );
        });
        assert!(window.debug_bounds("tree-delete-confirmation").is_some());
        match dismissal {
            "cancel" => {
                let cancel = window.debug_bounds("cancel-tree-delete").unwrap();
                window.simulate_click(cancel.center(), gpui::Modifiers::default());
            }
            "escape" => window.simulate_keystrokes("escape"),
            _ => window.simulate_click(point(px(650.), px(180.)), gpui::Modifiers::default()),
        }
        host.read_with(window, |host, cx| {
            assert!(host.collection_tree.read(cx).tree_delete.is_none());
            assert_eq!(host.workspace.len(), 1);
        });
    }
    hover(window, "request-leaf:0");
    let more = window.debug_bounds("request-more:0").unwrap();
    window.simulate_click(more.center(), gpui::Modifiers::default());
    let trigger = window.debug_bounds("delete-request:0").unwrap();
    window.simulate_click(trigger.center(), gpui::Modifiers::default());
    let confirm = window.debug_bounds("confirm-tree-delete").unwrap();
    // Moving from the row to the popup must not unmount the confirmation.
    window.simulate_event(gpui::MouseMoveEvent {
        position: confirm.center(),
        ..Default::default()
    });
    window.simulate_click(confirm.center(), gpui::Modifiers::default());
    host.update(window, |host, cx| {
        assert!(host.workspace.is_empty());
        assert!(host.collection_tree.read(cx).tree_delete.is_none());
        host.persist(cx);
    });
    assert!(
        storage::Store::open(&path)
            .unwrap()
            .load()
            .unwrap()
            .requests
            .is_empty()
    );
}

#[gpui::test]
fn request_menu_copies_current_draft_with_new_identity(cx: &mut gpui::TestAppContext) {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("workspace.sqlite3");
    let (host, window) = cx.add_window_view(|_, cx| {
        let mut host = Workbench::with_store(storage::Store::open(&path).unwrap(), cx);
        host.group_edit = Some(GroupEdit::CreateCollection);
        host.group_name.update(cx, |e, cx| e.set_value("API", cx));
        host.save_group(cx);
        host.add_request(cx);
        host
    });
    let original = host.update(window, |host, cx| {
        let mut draft = host.workspace.entries[0].request.draft.clone();
        draft.method = "POST".into();
        draft.url = "https://example.test/copied".into();
        draft.body = r#"{"message":"copy me"}"#.into();
        host.load(&draft, cx);
        host.capture_draft(cx);
        host.workspace.entries[0].request.clone()
    });
    hover(window, "request-leaf:0");
    let more = window.debug_bounds("request-more:0").unwrap();
    window.simulate_click(more.center(), gpui::Modifiers::default());
    assert!(window.debug_bounds("delete-request:0").is_some());
    window.simulate_keystrokes("escape");
    host.read_with(window, |host, cx| {
        assert!(host.collection_tree.read(cx).request_menu.is_none());
    });
    hover(window, "request-leaf:0");
    let more = window.debug_bounds("request-more:0").unwrap();
    window.simulate_click(more.center(), gpui::Modifiers::default());
    let copy = window.debug_bounds("copy-request:0").unwrap();
    window.simulate_event(gpui::MouseMoveEvent {
        position: copy.center(),
        ..Default::default()
    });
    window.simulate_click(copy.center(), gpui::Modifiers::default());
    host.update(window, |host, cx| {
        assert_eq!(host.workspace.len(), 2);
        assert_eq!(host.active, 1);
        assert!(host.collection_tree.read(cx).request_menu.is_none());
        assert!(host.collection_tree.read(cx).tree_delete.is_none());
        let copy = &host.workspace.entries[1].request;
        assert_ne!(copy.id, original.id);
        assert_eq!(copy.draft, original.draft);
        assert_eq!(copy.collection, original.collection);
        assert_eq!(copy.group, original.group);
        assert_eq!(copy.name, format!("{} 副本", original.name));
        assert!(copy.history.is_empty());
        assert_eq!(copy.versions.len(), 1);
        assert_ne!(copy.versions[0].id, original.versions[0].id);
        host.duplicate_request(0, cx);
        assert_eq!(
            host.workspace.entries[2].request.name,
            format!("{} 副本 2", original.name)
        );
        host.persist(cx);
    });
    let saved = storage::Store::open(&path).unwrap().load().unwrap();
    assert_eq!(saved.requests.len(), 3);
    assert!(saved.requests.iter().all(|r| r.draft == original.draft));
}

#[gpui::test]
fn directory_delete_confirms_and_preserves_nested_requests(cx: &mut gpui::TestAppContext) {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("workspace.sqlite3");
    let (host, window) = cx.add_window_view(|_, cx| {
        let mut host = Workbench::with_store(storage::Store::open(&path).unwrap(), cx);
        host.group_edit = Some(GroupEdit::CreateCollection);
        host.group_name.update(cx, |e, cx| e.set_value("API", cx));
        host.save_group(cx);
        host.workspace.collections[0]
            .add_child("", "folder")
            .unwrap();
        host.workspace.collections[0]
            .add_child("folder", "child")
            .unwrap();
        host.add_request_to("folder/child".into(), cx);
        host
    });
    for confirm in [false, true] {
        hover(window, "request-directory:0:folder");
        let more = window.debug_bounds("directory-menu:0:folder").unwrap();
        window.simulate_click(more.center(), gpui::Modifiers::default());
        let delete = window
            .debug_bounds("directory-menu-action:0:folder:3")
            .unwrap();
        window.simulate_click(delete.center(), gpui::Modifiers::default());
        host.read_with(window, |host, cx| {
            assert!(host.workspace.collections[0].contains("folder/child"));
            assert_eq!(host.workspace.entries[0].request.group, "folder/child");
            assert!(host.collection_tree.read(cx).tree_menu.is_none());
            assert!(host.collection_tree.read(cx).tree_delete.is_some());
        });
        let action = window
            .debug_bounds(if confirm {
                "confirm-tree-delete"
            } else {
                "cancel-tree-delete"
            })
            .unwrap();
        window.simulate_event(gpui::MouseMoveEvent {
            position: action.center(),
            ..Default::default()
        });
        window.simulate_click(action.center(), gpui::Modifiers::default());
    }
    host.update(window, |host, cx| {
        assert!(host.workspace.collections[0].names.is_empty());
        assert_eq!(host.workspace.len(), 1);
        assert!(host.workspace.entries[0].request.group.is_empty());
        assert!(host.collection_tree.read(cx).tree_delete.is_none());
        host.persist(cx);
    });
    let saved = storage::Store::open(&path).unwrap().load().unwrap();
    assert!(saved.collections[0].names.is_empty());
    assert_eq!(saved.requests.len(), 1);
    assert!(saved.requests[0].group.is_empty());
}
