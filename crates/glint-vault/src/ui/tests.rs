use super::*;
use crate::browser;
#[gpui::test]
fn environment_tracks_saved_edits_and_lock(cx: &mut gpui::TestAppContext) {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("vault.sqlite3");
    let store = VaultStore::new(path.clone());
    let vault = store.create("a safe test master password").unwrap();
    let (page, window) =
        cx.add_window_view(|_, cx| VaultPage::new(path, ThemePreset::Moonstone, cx));
    page.update(window, |this, cx| {
        this.vault = Some(vault);
        let environment = this.environment();
        this.select(None, true, cx);
        for (index, value) in [(0, "Work"), (2, "first-secret"), (5, " work_mail ")] {
            this.fields[index].update(cx, |field, cx| field.set_value(value, cx));
        }
        assert!(this.dirty(cx));
        assert!(environment.snapshot().is_empty());
        this.save(cx);
        assert!(!this.dirty(cx));
        assert_eq!(environment.snapshot()[0].0, "GLINT_WORK_MAIL_PWD");
        assert_eq!(environment.snapshot()[0].1, "first-secret");
        this.fields[2].update(cx, |field, cx| field.set_value("updated-secret", cx));
        this.save(cx);
        assert_eq!(environment.snapshot()[0].1, "updated-secret");
        this.fields[5].update(cx, |field, cx| field.set_value("", cx));
        this.save(cx);
        assert!(environment.snapshot().is_empty());
        this.fields[5].update(cx, |field, cx| field.set_value("WORK", cx));
        this.save(cx);
        assert!(!environment.snapshot().is_empty());
        this.lock(cx);
        assert!(environment.snapshot().is_empty());
    });
}

#[gpui::test]
fn browser_lists_all_entries_by_default_and_matching_is_optional(
    cx: &mut gpui::TestAppContext,
) {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("vault.sqlite3");
    let store = VaultStore::new(path.clone());
    let mut vault = store.create("a safe test master password").unwrap();
    assert!(!store.browser_match_website().unwrap());
    let mut first = String::new();
    for index in 0..52 {
        let mut entry = Entry::default();
        entry.title = format!("Entry {index}");
        entry.website = "https://example.com/login".into();
        entry.password = "test-password".into();
        let id = vault.upsert(entry).unwrap();
        if index == 0 {
            first = id;
        }
    }
    store.set_browser_auto_approve(true).unwrap();
    let (page, window) =
        cx.add_window_view(|_, cx| VaultPage::new(path.clone(), ThemePreset::Moonstone, cx));
    page.update(window, |this, cx| {
        this.vault = Some(vault);
        let request = |op: &str, offset: Option<usize>| {
            let (respond, response) = std::sync::mpsc::sync_channel(1);
            (
                Pending {
                    request: browser::Request {
                        op: op.into(),
                        origin: "https://other.test".into(),
                        entry_id: Some(first.clone()),
                        offset,
                    },
                    respond,
                },
                response,
            )
        };
        for (offset, count) in [(None, 50), (Some(50), 2)] {
            let (pending, response) = request("list", offset);
            this.handle_browser_request(pending, cx);
            let reply = response.try_recv().unwrap();
            assert_eq!(reply.0["entries"].as_array().unwrap().len(), count);
            assert_eq!(reply.0["match_website"], false);
            if offset.is_none() {
                assert_eq!(reply.0["next_offset"], 50);
            } else {
                assert!(reply.0["next_offset"].is_null());
            }
            assert!(!reply.0.to_string().contains("test-password"));
        }
        for op in ["fill", "copy"] {
            let (pending, response) = request(op, None);
            this.handle_browser_request(pending, cx);
            assert_eq!(response.try_recv().unwrap().0["ok"], true);
        }
        cx.notify();
    });
    let toggle = window.debug_bounds("vault-browser-match-website").unwrap();
    window.simulate_click(toggle.center(), gpui::Modifiers::default());
    assert!(VaultStore::new(path).browser_match_website().unwrap());
    page.update(window, |this, cx| {
        for op in ["list", "fill", "copy"] {
            let (respond, response) = std::sync::mpsc::sync_channel(1);
            this.handle_browser_request(
                Pending {
                    request: browser::Request {
                        op: op.into(),
                        origin: "https://other.test".into(),
                        entry_id: Some(first.clone()),
                        offset: None,
                    },
                    respond,
                },
                cx,
            );
            let reply = response.try_recv().unwrap();
            if op == "list" {
                assert!(reply.0["entries"].as_array().unwrap().is_empty());
            } else {
                assert_eq!(reply.0["ok"], false);
            }
        }
    });
}
#[gpui::test]
fn browser_auto_approval_is_persistent_and_respects_lock_origin_and_opt_out(
    cx: &mut gpui::TestAppContext,
) {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("vault.sqlite3");
    let store = VaultStore::new(path.clone());
    let mut vault = store.create("a safe test master password").unwrap();
    store.set_browser_match_website(true).unwrap();
    let mut entry = Entry::default();
    entry.title = "Example".into();
    entry.website = "https://example.com/login".into();
    entry.username = "test-user".into();
    entry.password = "test-password".into();
    let id = vault.upsert(entry).unwrap();
    let (page, window) =
        cx.add_window_view(|_, cx| VaultPage::new(path.clone(), ThemePreset::Moonstone, cx));
    page.update(window, |this, cx| {
        this.vault = Some(vault);
        cx.notify();
    });
    assert!(!store.browser_auto_approve().unwrap());
    let toggle = window.debug_bounds("vault-browser-auto-approve").unwrap();
    window.simulate_click(toggle.center(), gpui::Modifiers::default());
    assert!(VaultStore::new(path).browser_auto_approve().unwrap());
    page.update(window, |this, cx| {
        let request = |op: &str, origin: &str| {
            let (respond, response) = std::sync::mpsc::sync_channel(1);
            (
                Pending {
                    request: browser::Request {
                        op: op.into(),
                        origin: origin.into(),
                        entry_id: Some(id.clone()),
                        offset: None,
                    },
                    respond,
                },
                response,
            )
        };
        for op in ["fill", "copy"] {
            let (pending, response) = request(op, "https://example.com");
            this.handle_browser_request(pending, cx);
            let reply = response.try_recv().unwrap();
            assert_eq!(reply.0["ok"], true);
            assert!(this.browser_pending.is_none());
            if op == "fill" {
                assert_eq!(reply.0["password"], "test-password");
            } else {
                assert_eq!(reply.0["copied"], true);
                assert!(reply.0.get("password").is_none());
                assert_eq!(
                    cx.read_from_clipboard().unwrap().text().unwrap(),
                    "test-password"
                );
            }
            let (pending, response) = request(op, "https://other.test");
            this.handle_browser_request(pending, cx);
            assert_eq!(response.try_recv().unwrap().0["ok"], false);
        }
        // Another host disables the preference while this view still shows it on.
        assert!(this.browser_auto_approve);
        store.set_browser_auto_approve(false).unwrap();
        for op in ["fill", "copy"] {
            let (pending, response) = request(op, "https://example.com");
            this.handle_browser_request(pending, cx);
            assert!(response.try_recv().is_err());
            assert!(this.browser_pending.is_some());
            this.reply_browser(false, cx);
            assert_eq!(response.try_recv().unwrap().0["ok"], false);
        }
        this.set_browser_auto_approve(true, cx);
        this.lock(cx);
        for op in ["fill", "copy"] {
            let (pending, response) = request(op, "https://example.com");
            this.handle_browser_request(pending, cx);
            assert_eq!(response.try_recv().unwrap().0["ok"], false);
            assert!(this.browser_pending.is_none());
        }
    });
}
#[gpui::test]
fn navigation_retains_unlock_explicit_lock_clears_secrets_and_browser_requires_approval(
    cx: &mut gpui::TestAppContext,
) {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("vault.sqlite3");
    let store = VaultStore::new(path.clone());
    let mut vault = store.create("a safe test master password").unwrap();
    store.set_browser_match_website(true).unwrap();
    let mut entry = Entry::default();
    entry.title = "Example".into();
    entry.username = "alice".into();
    entry.password = "test-password".into();
    entry.website = "https://example.com/login".into();
    let id = vault.upsert(entry).unwrap();
    let (page, window) =
        cx.add_window_view(|_, cx| VaultPage::new(path, ThemePreset::Moonstone, cx));
    page.update(window, |this, cx| {
        this.vault = Some(vault);
        cx.notify();
    });
    let add = window.debug_bounds("vault-add-empty").unwrap();
    window.simulate_click(add.center(), gpui::Modifiers::default());
    page.read_with(window, |this, _| {
        assert!(this.editing, "empty state add must open the form")
    });
    assert!(window.debug_bounds("vault-save").is_some());
    page.update(window, |this, cx| {
        this.editing = false;
        cx.notify();
    });
    let add = window.debug_bounds("vault-add-toolbar").unwrap();
    window.simulate_click(add.center(), gpui::Modifiers::default());
    page.read_with(window, |this, _| {
        assert!(this.editing, "toolbar add must open the form")
    });
    page.update(window, |this, cx| {
        this.select(Some(id.clone()), true, cx);
        this.save(cx);
        assert!(
            this.notice.is_none(),
            "successful save must not add an inline banner"
        );
        assert!(this.toasts.read(cx).toasts().any(
            |toast| toast.message.as_ref() == "已保存" && toast.kind == ToastKind::Success
        ));
        let (respond, response) = std::sync::mpsc::sync_channel(1);
        this.browser_pending = Some((
            Pending {
                request: browser::Request {
                    op: "fill".into(),
                    origin: "https://example.com".into(),
                    entry_id: Some(id.clone()),
                    offset: None,
                },
                respond,
            },
            Instant::now(),
        ));
        this.reply_browser(false, cx);
        assert_eq!(response.recv().unwrap().0["ok"], false);
        let (respond, response) = std::sync::mpsc::sync_channel(1);
        this.browser_pending = Some((
            Pending {
                request: browser::Request {
                    op: "fill".into(),
                    origin: "https://example.com".into(),
                    entry_id: Some(id.clone()),
                    offset: None,
                },
                respond,
            },
            Instant::now(),
        ));
        assert!(response.try_recv().is_err());
        this.reply_browser(true, cx);
        let reply = response.recv().unwrap();
        assert_eq!(reply.0["password"], "test-password");
        // Browser copy is approved locally, and only returns a status to
        // the extension. It uses the existing clipboard expiry/lock cleanup.
        cx.write_to_clipboard(ClipboardItem::new_string("unchanged".into()));
        for approved in [false, true] {
            let (respond, response) = std::sync::mpsc::sync_channel(1);
            this.browser_pending = Some((
                Pending {
                    request: browser::Request {
                        op: "copy".into(),
                        origin: "https://example.com".into(),
                        entry_id: Some(id.clone()),
                        offset: None,
                    },
                    respond,
                },
                Instant::now(),
            ));
            assert!(response.try_recv().is_err());
            this.reply_browser(approved, cx);
            let reply = response.recv().unwrap();
            assert_eq!(reply.0["ok"], approved);
            assert!(reply.0.get("password").is_none());
            assert_eq!(
                cx.read_from_clipboard().unwrap().text().unwrap(),
                if approved {
                    "test-password"
                } else {
                    "unchanged"
                }
            );
            if approved {
                assert_eq!(reply.0["copied"], true);
                assert!(this.clipboard.is_some());
            }
        }
        let (respond, response) = std::sync::mpsc::sync_channel(1);
        this.browser_pending = Some((
            Pending {
                request: browser::Request {
                    op: "fill".into(),
                    origin: "https://example.com.evil.test".into(),
                    entry_id: Some(id),
                    offset: None,
                },
                respond,
            },
            Instant::now(),
        ));
        this.reply_browser(true, cx);
        assert_eq!(response.recv().unwrap().0["ok"], false);
        this.copy_password(cx);
        assert_eq!(
            cx.read_from_clipboard().unwrap().text().unwrap(),
            "test-password"
        );
        this.set_host_state(false, ThemePreset::Moonstone, cx);
        assert!(
            this.vault.is_some(),
            "navigation must preserve the unlock session"
        );
        assert_eq!(this.fields[2].read(cx).value(), "test-password");
        this.set_host_state(true, ThemePreset::Moonstone, cx);
        assert!(this.vault.is_some());
        assert_eq!(this.fields[2].read(cx).value(), "test-password");
        this.lock(cx);
        assert!(this.vault.is_none());
        assert!(this.bridge.is_none());
        assert!(this.selected.is_none());
        for field in &this.fields {
            assert!(field.read(cx).value().is_empty());
        }
        assert_eq!(
            cx.read_from_clipboard()
                .and_then(|item| item.text())
                .unwrap_or_default(),
            ""
        );
    });
}

#[gpui::test]
fn passwordless_vault_auto_unlocks_on_startup_and_toggles_master_password(
    cx: &mut gpui::TestAppContext,
) {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("vault.sqlite3");
    let store = VaultStore::new(path.clone());
    let mut vault = store.create("a safe test master password").unwrap();
    let mut item = Entry::default();
    item.title = "Prod API".into();
    item.password = "prod-secret".into();
    item.env_identifier = "PROD_API".into();
    vault.upsert(item).unwrap();
    drop(vault);

    let (page, window) =
        cx.add_window_view(|_, cx| VaultPage::new(path.clone(), ThemePreset::Moonstone, cx));
    page.update(window, |this, cx| {
        assert!(!this.is_unlocked());
        assert!(!this.no_master_password_enabled());
        // Request disabling master password while locked -> requires verifying current password once.
        this.set_no_master_password(true, cx);
        assert!(this.pending_disable_master);
        this.master
            .update(cx, |e, cx| e.set_value("a safe test master password", cx));
        this.unlock(cx);
    });
    window.run_until_parked();
    page.update(window, |this, _| {
        assert!(this.is_unlocked());
        assert!(this.no_master_password_enabled());
        assert_eq!(this.environment().snapshot()[0].0, "GLINT_PROD_API_PWD");
        assert_eq!(this.environment().snapshot()[0].1, "prod-secret");
    });

    // Reopening a new VaultPage automatically unlocks without prompting for a master password.
    let (reopened, reopened_window) =
        cx.add_window_view(|_, cx| VaultPage::new(path, ThemePreset::Moonstone, cx));
    reopened.update(reopened_window, |this, cx| {
        assert!(this.is_unlocked());
        assert!(this.no_master_password_enabled());
        assert_eq!(this.environment().snapshot()[0].1, "prod-secret");

        // Turning off no_master_password opens the set-master-password dialog.
        this.set_no_master_password(false, cx);
        assert!(this.enabling_master);
    });
}
