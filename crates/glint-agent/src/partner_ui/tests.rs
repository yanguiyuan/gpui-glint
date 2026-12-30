use super::*;
fn fixture(
    cx: &mut gpui::TestAppContext,
) -> (
    tempfile::TempDir,
    Entity<AgentWorkspace>,
    &mut gpui::VisualTestContext,
    Uuid,
) {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("providers.json"),
        r#"{"providers":[],"active":null,"active_model":""}"#,
    )
    .unwrap();
    let (host, window) = cx.add_window_view(|_, cx| {
        let mut w = AgentWorkspace::with_path(dir.path().join("sessions.json"), cx);
        w.partner_repo().create().unwrap();
        w.open_partners(cx);
        w
    });
    window.simulate_resize(size(px(1440.), px(900.)));
    window.run_until_parked();
    let id = host.read_with(window, |h, cx| {
        h.partners_ui.view.read(cx).selected.unwrap()
    });
    (dir, host, window, id)
}

#[gpui::test]
fn every_overview_goal_and_experience_arrow_opens_its_own_memory(cx: &mut gpui::TestAppContext) {
    let (dir, host, window, partner) = fixture(cx);
    let db = database::open(&dir.path().join("sessions.json")).unwrap();
    let mut targets = Vec::new();
    for (kind, selector) in [
        ("goal", "partner-goal-open"),
        ("fact", "partner-experience-open"),
    ] {
        for index in 0..3 {
            let id = Uuid::new_v4();
            db.execute(
                "INSERT INTO partner_memories(id,partner_id,kind,title,summary,content,touched_at) VALUES(?1,?2,?3,?4,'summary','content',?5)",
                rusqlite::params![id.to_string(), partner.to_string(), kind, format!("{kind} {index}"), chrono::Utc::now().timestamp()],
            ).unwrap();
            let selector: &'static str = Box::leak(format!("{selector}-{id}").into_boxed_str());
            targets.push((id, selector));
        }
    }
    window.simulate_resize(size(px(1440.), px(2400.)));
    for (id, selector) in targets {
        host.update(window, |h, cx| {
            h.partners_ui
                .view
                .update(cx, |v, cx| v.partner_tab(Tab::Overview, cx))
        });
        window.run_until_parked();
        let arrow = window.debug_bounds(selector).expect("overview arrow");
        window.simulate_click(arrow.center(), gpui::Modifiers::default());
        window.run_until_parked();
        host.read_with(window, |h, cx| {
            assert!(h.partners_ui.view.read(cx).tab == Tab::Memories);
            assert_eq!(h.partners_ui.view.read(cx).expanded, Some(id));
        });
    }
}

#[gpui::test]
fn topbar_renders_avatar_separately_from_partner_name(cx: &mut gpui::TestAppContext) {
    let (dir, host, window, id) = fixture(cx);
    let image = dir.path().join("avatar.png");
    std::fs::write(&image, include_bytes!("../../assets/glint-agent-icon.png")).unwrap();
    let reference = host.update(window, |h, cx| {
        let reference = h.partner_repo().import_avatar(id, &image).unwrap();
        h.partner_repo().update(id, "知微", &reference, "").unwrap();
        h.history.active_mut().partner_id = Some(id);
        h.page = crate::Page::Chat;
        h.partners_ui
            .view
            .update(cx, |view, cx| view.refresh_partner_snapshot(cx));
        cx.notify();
        reference
    });
    for missing in [false, true] {
        if missing {
            host.update(window, |h, cx| {
                std::fs::remove_file(h.partner_repo().avatar_path(&reference).unwrap()).unwrap();
                h.partners_ui
                    .view
                    .update(cx, |view, cx| view.refresh_partner_snapshot(cx));
                cx.notify();
            });
        }
        window.run_until_parked();
        let avatar = window.debug_bounds("chat-partner-avatar").unwrap();
        let name = window.debug_bounds("chat-partner-name").unwrap();
        let switcher = window.debug_bounds("chat-partner").unwrap();
        assert_eq!(avatar.size.width, px(18.));
        assert_eq!(avatar.size.height, px(18.));
        assert!(name.left() >= avatar.right());
        assert!(switcher.size.width <= px(220.));
        host.read_with(window, |h, _| {
            assert_eq!(
                h.partner_repo()
                    .list()
                    .unwrap()
                    .into_iter()
                    .find(|p| p.id == id)
                    .unwrap()
                    .avatar,
                reference
            );
        });
    }
}

#[gpui::test]
fn partner_transfer_file_pickers_include_picture_and_cancel_without_changes(
    cx: &mut gpui::TestAppContext,
) {
    let (dir, host, window, id) = fixture(cx);
    let picture = dir.path().join("avatar.png");
    image::RgbaImage::from_pixel(32, 32, image::Rgba([50, 100, 200, 255]))
        .save(&picture)
        .unwrap();
    host.update(window, |h, cx| {
        let repo = h.partner_repo();
        let reference = repo.import_avatar(id, &picture).unwrap();
        repo.update(id, "知微", &reference, "迁移后继续一起工作")
            .unwrap();
        let partner = repo
            .list()
            .unwrap()
            .into_iter()
            .find(|p| p.id == id)
            .unwrap();
        h.partners_ui
            .view
            .update(cx, |view, cx| view.select_partner(&partner, cx));
        cx.notify();
    });
    window.run_until_parked();
    let file = dir.path().join("知微.glint-partner.json");
    let export = window.debug_bounds("export-partner").unwrap();
    window.simulate_click(export.center(), gpui::Modifiers::default());
    assert!(window.did_prompt_for_new_path());
    window.simulate_new_path_selection(|_| Some(file.clone()));
    window.run_until_parked();
    assert!(file.is_file());
    host.read_with(window, |h, cx| {
        assert!(h.partners_ui.view.read(cx).transfer_task.is_none())
    });
    let import = window.debug_bounds("import-partner").unwrap();
    window.simulate_click(import.center(), gpui::Modifiers::default());
    assert!(window.did_prompt_for_paths());
    window.simulate_path_prompt_response(|options| {
        assert!(options.files && !options.directories && !options.multiple);
        Some(vec![file.clone()])
    });
    window.run_until_parked();
    host.read_with(window, |h, cx| {
        let repo = h.partner_repo();
        assert_eq!(repo.list().unwrap().len(), 2);
        let imported = repo
            .list()
            .unwrap()
            .into_iter()
            .find(|p| Some(p.id) == h.partners_ui.view.read(cx).selected)
            .unwrap();
        assert_ne!(imported.id, id);
        assert_eq!(imported.name, "知微");
        assert!(repo.avatar_path(&imported.avatar).unwrap().is_file());
        assert!(
            h.partners_ui
                .view
                .read(cx)
                .notice
                .as_ref()
                .unwrap()
                .contains("已导入")
        );
        assert!(h.partners_ui.view.read(cx).transfer_task.is_none());
    });
    let import = window.debug_bounds("import-partner").unwrap();
    window.simulate_click(import.center(), gpui::Modifiers::default());
    window.simulate_path_prompt_response(|_| None);
    window.run_until_parked();
    host.update(window, |h, cx| {
        assert_eq!(h.partner_repo().list().unwrap().len(), 2);
        h.partners_ui
            .view
            .read(cx)
            .name
            .clone()
            .update(cx, |entry, cx| entry.set_value("尚未保存的名字", cx));
        let selected = h.partners_ui.view.read(cx).selected.unwrap();
        h.partners_ui
            .view
            .update(cx, |v, cx| v.export_partner_file(selected, cx));
        assert!(h.partners_ui.view.read(cx).transfer_task.is_none());
        assert!(
            h.partners_ui
                .view
                .read(cx)
                .notice
                .as_ref()
                .unwrap()
                .contains("先保存")
        );
    });
}

#[gpui::test]
fn layout_separates_settings_and_stacks_overview_at_narrow_width(cx: &mut gpui::TestAppContext) {
    let (_dir, host, window, id) = fixture(cx);
    let main = window.debug_bounds("partner-overview-main").unwrap();
    let side = window.debug_bounds("partner-overview-side").unwrap();
    assert!(side.origin.x >= main.origin.x + main.size.width);
    assert!(window.debug_bounds("partner-name-field").is_none());
    for (tab, panel) in [
        ("partner-tab-memories", "partner-memories-page"),
        ("partner-tab-wake", "partner-wakes-page"),
        ("partner-tab-settings", "partner-settings-page"),
    ] {
        let b = window.debug_bounds(tab).unwrap();
        window.simulate_click(b.center(), gpui::Modifiers::default());
        window.run_until_parked();
        assert!(window.debug_bounds(panel).is_some());
    }
    assert!(
        window
            .debug_bounds("partner-name-field")
            .unwrap()
            .size
            .height
            < px(80.)
    );
    assert_eq!(
        window
            .debug_bounds("partner-description-editor")
            .unwrap()
            .size
            .height,
        px(150.)
    );
    host.update(window, |h, cx| {
        h.partners_ui
            .view
            .read(cx)
            .name
            .clone()
            .update(cx, |e, cx| e.set_value("知微", cx));
        h.partners_ui
            .view
            .read(cx)
            .description
            .clone()
            .update(cx, |e, cx| {
                e.set_value("先验证，再动手。\n保留真实的经历。", cx)
            });
    });
    window.run_until_parked();
    host.update(window, |h, cx| {
        h.partners_ui.view.read(cx).scroll.scroll_to_bottom();
        cx.notify();
    });
    window.run_until_parked();
    let save = window.debug_bounds("save-partner-settings").unwrap();
    window.simulate_click(save.center(), gpui::Modifiers::default());
    window.run_until_parked();
    host.read_with(window, |h, _| {
        let partner = h
            .partner_repo()
            .list()
            .unwrap()
            .into_iter()
            .find(|p| p.id == id)
            .unwrap();
        assert_eq!(partner.name, "知微");
        assert!(partner.description.contains('\n'));
    });
    host.update(window, |h, cx| {
        h.partners_ui
            .view
            .update(cx, |v, cx| v.partner_tab(Tab::Overview, cx))
    });
    window.simulate_resize(size(px(840.), px(900.)));
    window.run_until_parked();
    let main = window.debug_bounds("partner-overview-main").unwrap();
    let side = window.debug_bounds("partner-overview-side").unwrap();
    assert!(side.origin.y >= main.origin.y + main.size.height);
    assert!(side.origin.x + side.size.width <= px(840.));
}
#[gpui::test]
fn picture_avatar_preview_saves_and_can_reset_to_default(cx: &mut gpui::TestAppContext) {
    let (dir, host, window, id) = fixture(cx);
    let image = dir.path().join("avatar.png");
    image::RgbaImage::from_pixel(32, 32, image::Rgba([50, 100, 200, 255]))
        .save(&image)
        .unwrap();
    let reference = host.update(window, |h, cx| {
        let reference = h.partner_repo().import_avatar(id, &image).unwrap();
        h.partners_ui
            .view
            .read(cx)
            .avatar
            .clone()
            .update(cx, |e, cx| e.set_value(reference.clone(), cx));
        h.partners_ui
            .view
            .update(cx, |v, cx| v.partner_tab(Tab::Settings, cx));
        reference
    });
    window.run_until_parked();
    assert_eq!(
        window
            .debug_bounds("partner-avatar-preview")
            .unwrap()
            .size
            .width,
        px(72.)
    );
    host.update(window, |h, cx| {
        h.partners_ui.view.read(cx).scroll.scroll_to_bottom();
        cx.notify();
    });
    window.run_until_parked();
    let save = window.debug_bounds("save-partner-settings").unwrap();
    window.simulate_click(save.center(), gpui::Modifiers::default());
    window.run_until_parked();
    host.read_with(window, |h, _| {
        assert_eq!(
            h.partner_repo()
                .list()
                .unwrap()
                .into_iter()
                .find(|p| p.id == id)
                .unwrap()
                .avatar,
            reference
        )
    });
    host.update(window, |h, cx| {
        h.partners_ui
            .view
            .read(cx)
            .scroll
            .set_offset(point(px(0.), px(0.)));
        cx.notify();
    });
    window.run_until_parked();
    let reset = window.debug_bounds("reset-partner-avatar").unwrap();
    window.simulate_click(reset.center(), gpui::Modifiers::default());
    window.run_until_parked();
    host.update(window, |h, cx| {
        h.partners_ui.view.read(cx).scroll.scroll_to_bottom();
        cx.notify();
    });
    window.run_until_parked();
    let save = window.debug_bounds("save-partner-settings").unwrap();
    window.simulate_click(save.center(), gpui::Modifiers::default());
    window.run_until_parked();
    host.read_with(window, |h, _| {
        assert_eq!(
            h.partner_repo()
                .list()
                .unwrap()
                .into_iter()
                .find(|p| p.id == id)
                .unwrap()
                .avatar,
            "◌"
        )
    });
}
#[gpui::test]
fn deletion_requires_confirmation_cancel_and_escape_preserve_data(cx: &mut gpui::TestAppContext) {
    let (_dir, host, window, id) = fixture(cx);
    host.update(window, |h, cx| {
        h.history.active_mut().partner_id = Some(id);
        h.history.preferred_partner = Some(id);
        h.history
            .active_mut()
            .push(model::Role::User, "保留这段历史会话".into());
        database::save_history(&h.path, &h.history).unwrap();
        h.save(cx);
    });
    for escape in [false, true] {
        let delete = window.debug_bounds("delete-partner").unwrap();
        window.simulate_click(delete.center(), gpui::Modifiers::default());
        window.run_until_parked();
        assert!(window.debug_bounds("confirm-delete-partner").is_some());
        host.read_with(window, |h, _| {
            assert_eq!(h.partner_repo().list().unwrap().len(), 1)
        });
        if escape {
            window.simulate_keystrokes("escape");
        } else {
            let cancel = window.debug_bounds("cancel-delete-partner").unwrap();
            window.simulate_click(cancel.center(), gpui::Modifiers::default());
        }
        window.run_until_parked();
        assert!(window.debug_bounds("confirm-delete-partner").is_none());
        host.read_with(window, |h, _| {
            assert!(h.partner_repo().list().unwrap().iter().any(|p| p.id == id))
        });
    }
    let stale = host.read_with(window, |h, _| h.history.clone());
    let delete = window.debug_bounds("delete-partner").unwrap();
    window.simulate_click(delete.center(), gpui::Modifiers::default());
    window.run_until_parked();
    let confirm = window.debug_bounds("confirm-delete-partner").unwrap();
    window.simulate_click(confirm.center(), gpui::Modifiers::default());
    window.run_until_parked();
    host.read_with(window, |h, _| {
        assert!(h.partner_repo().list().unwrap().is_empty());
        assert!(h.history.active().partner_id.is_none());
        assert!(h.history.preferred_partner.is_none());
        assert_eq!(h.history.active().messages[0].text, "保留这段历史会话");
        database::save_history(&h.path, &stale).unwrap();
        let loaded = model::History::load(&h.path).unwrap();
        assert!(loaded.active().partner_id.is_none());
        assert!(loaded.preferred_partner.is_none());
        assert_eq!(loaded.active().messages[0].text, "保留这段历史会话");
    });
}

#[gpui::test]
fn create_companion_and_start_bound_chat_in_hosted_workspace(cx: &mut gpui::TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("providers.json"),
        r#"{"providers":[],"active":null,"active_model":""}"#,
    )
    .unwrap();
    let (host, window) = cx.add_window_view(|_, cx| {
        let mut w = AgentWorkspace::with_path(dir.path().join("sessions.json"), cx);
        w.page = crate::Page::Partners;
        w
    });
    window.run_until_parked();
    let create = window.debug_bounds("create-partner").unwrap();
    window.simulate_click(create.center(), gpui::Modifiers::default());
    window.run_until_parked();
    let selected = host.read_with(window, |h, cx| {
        assert_eq!(h.partner_repo().list().unwrap().len(), 1);
        assert_eq!(
            h.partners_ui.view.read(cx).name.read(cx).value(),
            "未命名伙伴"
        );
        h.partners_ui.view.read(cx).selected.unwrap()
    });
    let chat = window.debug_bounds("chat-with-partner").unwrap();
    window.simulate_click(chat.center(), gpui::Modifiers::default());
    window.run_until_parked();
    host.read_with(window, |h, _| {
        assert_eq!(h.page, crate::Page::Chat);
        assert_eq!(h.history.active().partner_id, Some(selected));
        assert_eq!(h.history.preferred_partner, Some(selected));
        assert!(h.history.active().messages.is_empty());
    });
    assert!(window.debug_bounds("chat-partner").is_some());
}

#[gpui::test]
fn partner_settings_save_model_and_reasoning_independently_of_global_model(
    cx: &mut gpui::TestAppContext,
) {
    let (_dir, host, window, id) = fixture(cx);
    let provider = host.update(window, |h, cx| {
        let config = provider::Config {
            enabled: true,
            model: "model-a".into(),
            models: vec!["model-a".into(), "model-b".into()],
            ..Default::default()
        };
        let provider = config.id;
        h.catalog.providers.push(config);
        h.open_partner_settings(id, cx);
        h.partners_ui
            .view
            .read(cx)
            .model
            .clone()
            .update(cx, |select, cx| {
                cx.emit(SelectEvent::Changed(format!("{provider}:model-b").into()));
                select.set_selected(Some(format!("{provider}:model-b").into()), cx);
            });
        h.partners_ui
            .view
            .read(cx)
            .thinking
            .clone()
            .update(cx, |select, cx| {
                select.set_selected(Some("high".into()), cx)
            });
        cx.notify();
        provider
    });
    window.simulate_resize(size(px(1440.), px(1800.)));
    window.run_until_parked();
    assert!(window.debug_bounds("partner-model-setting").is_some());
    let save = window.debug_bounds("save-partner-settings").unwrap();
    window.simulate_click(save.center(), gpui::Modifiers::default());
    window.run_until_parked();
    host.read_with(window, |h, _| {
        let selection = &h.history.partner_models[&id];
        assert_eq!(selection.provider_id, provider);
        assert_eq!(selection.model, "model-b");
        assert_eq!(selection.thinking, "high");
        assert_ne!(h.provider.id, provider);
    });
}

#[gpui::test]
fn sidebar_selects_partner_without_rebinding_active_session(cx: &mut gpui::TestAppContext) {
    let (_dir, host, window, first) = fixture(cx);
    let (view, session) = host.read_with(window, |w, _| {
        (w.partners_ui.view.clone(), w.history.active)
    });
    let create = window.debug_bounds("create-partner").unwrap();
    window.simulate_click(create.center(), gpui::Modifiers::default());
    window.run_until_parked();
    let second = view.read_with(window, |v, _| v.selected.unwrap());
    assert_ne!(first, second);
    let selector = Box::leak(format!("partner-{first}").into_boxed_str());
    let row = window.debug_bounds(selector).unwrap();
    window.simulate_click(row.center(), gpui::Modifiers::default());
    window.run_until_parked();
    view.read_with(window, |v, _| assert_eq!(v.selected, Some(first)));
    host.read_with(window, |w, _| {
        assert_eq!(w.history.active, session);
        assert_eq!(w.history.active().partner_id, None);
    });
    view.update(window, |_, cx| cx.emit(PartnerEvent::Chat(first)));
    host.read_with(window, |w, _| {
        assert_ne!(w.history.active, session);
        assert_eq!(w.history.active().partner_id, Some(first));
    });
}

#[gpui::test]
fn stale_settings_link_never_opens_another_partner(cx: &mut gpui::TestAppContext) {
    let (_dir, host, window, first) = fixture(cx);
    host.update(window, |host, cx| {
        host.page = Page::Chat;
        host.open_partner_settings(Uuid::new_v4(), cx);
        assert_eq!(host.page, Page::Chat);
        assert_eq!(host.partners_ui.view.read(cx).selected, Some(first));
        assert!(host.provider_error.is_some());
    });
}
