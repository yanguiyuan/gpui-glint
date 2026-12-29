use super::*;

#[gpui::test]
fn websocket_draft_messages_validation_and_switch_cleanup(cx: &mut gpui::TestAppContext) {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("workspace.sqlite3");
    let (host, window) = cx.add_window_view(|_, cx| {
        let mut host = Workbench::with_store(storage::Store::open(&path).unwrap(), cx);
        host.group_edit = Some(GroupEdit::CreateCollection);
        host.group_name
            .update(cx, |entry, cx| entry.set_value("API", cx));
        host.save_group(cx);
        host.add_request(cx);
        host.load(
            &Draft {
                method: "WS".into(),
                url: "ws://localhost:1234/echo".into(),
                body: "你好".into(),
                ..Draft::default()
            },
            cx,
        );
        host.request_config
            .update(cx, |cfg, cx| cfg.set_config(3, cx));
        host
    });
    window.update(|window, _| window.refresh());
    assert!(window.debug_bounds("websocket-send-message").is_some());
    host.update(window, |host, cx| {
        assert_eq!(host.snapshot(cx).method, "WS");
        let saved = host.snapshot(cx);
        let (sender, receiver) = async_channel::bounded(16);
        host.ws.update(cx, |ws, _| {
            ws.commands = Some(sender);
            ws.connected = true;
        });
        host.send_websocket_message(cx);
        assert!(matches!(receiver.try_recv().unwrap(), websocket::Command::Text(text) if text == "你好"));
        host.disconnect_websocket(cx);
        assert!(matches!(receiver.try_recv().unwrap(), websocket::Command::Close));
        assert!(!host.ws.read(cx).connected);
        host.capture_draft(cx);
        host.persist(cx);
        host.load(&Draft::default(), cx);
        assert!(host.ws.read(cx).commands.is_none());
        assert!(receiver.is_closed());
        assert!(host.ws.read(cx).log.is_empty());
        host.load(
            &Draft {
                method: "WS".into(),
                url: "https://localhost/".into(),
                ..Draft::default()
            },
            cx,
        );
        host.send(cx);
        assert!(host.sending.is_none());
        assert!(host.error.as_ref().unwrap().contains("ws://"));
        host.load(&saved, cx);
        host.capture_draft(cx);
        host.persist(cx);
    });
    let reopened =
        window.new(|cx| Workbench::with_store(storage::Store::open(&path).unwrap(), cx));
    reopened.update(window, |host, cx| {
        assert_eq!(host.snapshot(cx).method, "WS");
        assert_eq!(host.snapshot(cx).url, "ws://localhost:1234/echo");
    });
}

#[gpui::test]
fn event_detail_formats_json_preserves_raw_and_keeps_selection(cx: &mut gpui::TestAppContext) {
    let directory = tempfile::tempdir().unwrap();
    let raw = r#"{"event":"message","data":{"text":"你好","ids":[1,2]}}"#;
    let (host, window) = cx.add_window_view(|_, cx| {
        let mut host = Workbench::with_store(
            storage::Store::open(&directory.path().join("events.sqlite3")).unwrap(),
            cx,
        );
        host.group_edit = Some(GroupEdit::CreateCollection);
        host.group_name
            .update(cx, |entry, cx| entry.set_value("WS", cx));
        host.save_group(cx);
        host.add_request(cx);
        host.load(
            &Draft {
                method: "WS".into(),
                url: "ws://localhost/echo".into(),
                ..Default::default()
            },
            cx,
        );
        host.ws_push(MessageKind::Received, raw.into(), cx);
        host.ws_push(MessageKind::Sent, "ping".into(), cx);
        host
    });
    let bounds = window.debug_bounds("websocket-event-1").unwrap();
    window.simulate_click(bounds.center(), gpui::Modifiers::default());
    host.update(window, |host, cx| {
        assert!(!host.ws.read(cx).follow);
        assert!(
            host.ws
                .read(cx)
                .output
                .read(cx)
                .content()
                .contains("\n  \"event\"")
        );
        host.ws_push(MessageKind::Received, "later".into(), cx);
        assert_eq!(host.ws.read(cx).selected, Some(1));
        assert!(host.ws.read(cx).output.read(cx).content().contains("你好"));
    });
    let list = window.debug_bounds("websocket-event-list").unwrap();
    let detail = window.debug_bounds("websocket-event-detail").unwrap();
    assert!(list.right() <= detail.left());
    let editor = window.debug_bounds("websocket-editor-area").unwrap();
    assert_eq!(editor.left(), detail.left());
    assert_eq!(editor.top(), detail.top());
    assert_eq!(editor.right(), detail.right());
    let tabs = window.debug_bounds("websocket-detail-tab").unwrap();
    assert_eq!(tabs.left(), detail.left() + px(12.));
    assert!(tabs.bottom() <= detail.top());
    assert!(tabs.top() >= list.top());
    assert!(window.debug_bounds("websocket-copy-payload").is_none());
    assert!(window.debug_bounds("websocket-clear").is_none());

    let more = window.debug_bounds("websocket-content-trigger").unwrap();
    window.simulate_click(more.center(), gpui::Modifiers::default());
    let bounds = window.debug_bounds("websocket-copy-payload").unwrap();
    window.simulate_click(bounds.center(), gpui::Modifiers::default());
    assert_eq!(window.read_from_clipboard().unwrap().text().unwrap(), raw);
    let format = host.read_with(window, |host, cx| host.ws.read(cx).format_select.clone());
    format.update(window, |_, cx| cx.emit(SelectEvent::Changed("raw".into())));
    host.update(window, |host, cx| {
        assert_eq!(host.ws.read(cx).output.read(cx).content(), raw)
    });
    let more = window.debug_bounds("websocket-content-trigger").unwrap();
    window.simulate_click(more.center(), gpui::Modifiers::default());
    let bounds = window.debug_bounds("websocket-clear").unwrap();
    window.simulate_click(bounds.center(), gpui::Modifiers::default());
    host.update(window, |host, cx| {
        let ws = host.ws.read(cx);
        assert!(ws.log.is_empty());
        assert_eq!(ws.selected, None);
        assert_eq!(ws.sequence, 3);
        assert!(ws.output.read(cx).content().is_empty());
    });
}

#[gpui::test]
fn plugin_titles_replace_previews_for_unselected_events_and_keep_raw_messages(
    cx: &mut gpui::TestAppContext,
) {
    let dir = tempfile::tempdir().unwrap();
    let (host, window) = cx.add_window_view(|_, cx| {
        Workbench::with_store(
            storage::Store::open(&dir.path().join("titles.sqlite3")).unwrap(),
            cx,
        )
    });
    host.update(window, |host, cx| {
        let raw = r#"{"encrypted_data":"cipher"}"#;
        host.ws_push(MessageKind::Received, raw.into(), cx);
        host.ws_push(MessageKind::Received, raw.into(), cx);
        let (selected, generation) = {
            let ws = host.ws.read(cx);
            (ws.selected, ws.decode_generation)
        };
        host.ws_finish_decode(
            generation,
            1,
            Ok(plugins::DecodedEvent {
                data: "{}".into(),
                title: Some("kso.app_chat · enter · 80545490".into()),
            }),
            cx,
        );
        {
            let ws = host.ws.read(cx);
            assert_eq!(
                ws.log[0].title.as_deref(),
                Some("kso.app_chat · enter · 80545490")
            );
            assert_eq!(ws.log[0].payload, raw);
            assert_eq!(ws.selected, selected);
        }
        host.ws_finish_decode(generation, 2, Ok("{}".to_string().into()), cx);
        {
            let ws = host.ws.read(cx);
            assert!(ws.log[1].title.is_none());
            assert!(ws.log[1].summary.contains("cipher"));
        }
        host.ws_invalidate_titles(cx);
        assert!(
            host.ws
                .read(cx)
                .log
                .iter()
                .all(|event| event.title.is_none() && !event.title_decoded)
        );
        host.clear_websocket_messages(cx);
        host.ws_finish_decode(
            generation,
            1,
            Ok(plugins::DecodedEvent {
                data: "{}".into(),
                title: Some("late".into()),
            }),
            cx,
        );
        assert!(host.ws.read(cx).log.is_empty());
    });
}

#[gpui::test]
fn websocket_session_history_keeps_events_across_clear_restart_and_replay(
    cx: &mut gpui::TestAppContext,
) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("ws-history.sqlite3");
    let (host, window) = cx.add_window_view(|_, cx| {
        let mut host = Workbench::with_store(storage::Store::open(&path).unwrap(), cx);
        host.group_edit = Some(GroupEdit::CreateCollection);
        host.group_name.update(cx, |e, cx| e.set_value("WS", cx));
        host.save_group(cx);
        host.add_request(cx);
        host.load(
            &Draft {
                method: "WS".into(),
                url: "ws://localhost/events".into(),
                ..Default::default()
            },
            cx,
        );
        let draft = host.snapshot(cx);
        host.ws_begin_history(&draft, cx);
        host.ws_push(MessageKind::Status, "已连接".into(), cx);
        host.ws_push(MessageKind::Received, r#"{"event":"first"}"#.into(), cx);
        host.ws_push(MessageKind::Sent, "ping".into(), cx);
        host.clear_websocket_messages(cx);
        host.ws_push(MessageKind::Received, "after clear".into(), cx);
        host.ws_finish_history("WS 已断开", cx);
        host.ws.update(cx, |ws, _| ws.history = None);
        let record = &host.workspace.entries[0].request.history[0];
        assert_eq!(record.exchange.as_ref().unwrap().websocket_events.len(), 4);
        assert_eq!(record.label, "WS 已断开");
        assert!(record.elapsed_ms.is_some());
        assert!(record.environment_name.is_some());
        host.persist(cx);
        host.show_activity = true;
        host.activity = 1;
        host
    });
    let record = window.debug_bounds("history-record-0").unwrap();
    window.simulate_click(record.center(), gpui::Modifiers::default());
    host.update(window, |host, cx| {
        {
            let ws = host.ws.read(cx);
            assert_eq!(ws.log.len(), 4);
            assert!(!ws.connected && !ws.active);
            assert!(ws.history.is_none());
            assert!(ws.log[1].payload.contains("first"));
            assert_eq!(ws.output.read(cx).content(), "after clear");
        }
        let draft = host.snapshot(cx);
        host.ws_begin_history(&draft, cx);
        host.ws_push(MessageKind::Error, "connection failed".into(), cx);
        host.ws_finish_history("WS 已断开", cx);
        assert_eq!(
            host.workspace.entries[0].request.history[0].label,
            "WS 失败"
        );
        assert_eq!(
            host.workspace.entries[0].request.history[1]
                .exchange
                .as_ref()
                .unwrap()
                .websocket_events
                .len(),
            4
        );
        host.persist(cx);
        host.workspace.entries[0].request.history.remove(0);
        host.ws_push(MessageKind::Received, "ignored deleted record".into(), cx);
        assert_eq!(host.workspace.entries[0].request.history.len(), 1);
    });
    let reopened =
        window.new(|cx| Workbench::with_store(storage::Store::open(&path).unwrap(), cx));
    reopened.update(window, |host, _| {
        assert_eq!(host.workspace.entries[0].request.history.len(), 2);
        let events = &host.workspace.entries[0].request.history[1]
            .exchange
            .as_ref()
            .unwrap()
            .websocket_events;
        assert_eq!(events.len(), 4);
        assert_eq!(events[2].kind, MessageKind::Sent);
        assert_eq!(events[2].payload, "ping");
    });
}

#[gpui::test]
fn websocket_preferences_persist_and_history_selection_only_pauses_follow(
    cx: &mut gpui::TestAppContext,
) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("preferences.sqlite3");
    let (host, window) = cx.add_window_view(|_, cx| {
        let mut host = Workbench::with_store(storage::Store::open(&path).unwrap(), cx);
        host.group_edit = Some(GroupEdit::CreateCollection);
        host.group_name.update(cx, |e, cx| e.set_value("WS", cx));
        host.save_group(cx);
        host.add_request(cx);
        host.load(
            &Draft {
                method: "WS".into(),
                ..Default::default()
            },
            cx,
        );
        host.ws_push(MessageKind::Received, "first".into(), cx);
        host.ws_push(MessageKind::Received, "second".into(), cx);
        host.request_config
            .update(cx, |cfg, cx| cfg.set_config(4, cx));
        host
    });
    let first = window.debug_bounds("websocket-event-1").unwrap();
    window.simulate_click(first.center(), gpui::Modifiers::default());
    host.update(window, |host, cx| {
        assert!(!host.ws.read(cx).follow);
        assert!(host.snapshot(cx).websocket_follow_latest);
    });
    let scroll = window.debug_bounds("request-config-scroll").unwrap();
    window.simulate_event(gpui::ScrollWheelEvent {
        position: scroll.center(),
        delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(-100.))),
        ..Default::default()
    });
    let follow = window.debug_bounds("websocket-follow-setting").unwrap();
    assert!(
        scroll.contains(&follow.center()),
        "follow {follow:?}, scroll {scroll:?}"
    );
    window.simulate_click(follow.center(), gpui::Modifiers::default());
    host.update(window, |host, cx| {
        assert!(
            !host.ws.read(cx).follow_latest,
            "follow click {follow:?}, scroll {scroll:?}"
        )
    });
    let format = window.debug_bounds("websocket-body-format").unwrap();
    window.simulate_click(format.center(), gpui::Modifiers::default());
    window.simulate_keystrokes("end");
    window.simulate_keystrokes("enter");
    host.update(window, |host, cx| {
        assert!(!host.ws.read(cx).follow_latest);
        assert!(host.ws.read(cx).raw);
        host.clear_websocket_messages(cx);
        assert!(!host.ws.read(cx).follow);
        host.persist(cx);
        let saved = host.snapshot(cx);
        host.load(&Draft::default(), cx);
        assert!(host.ws.read(cx).follow);
        assert!(!host.ws.read(cx).raw);
        host.load(&saved, cx);
        assert!(!host.ws.read(cx).follow);
        assert!(host.ws.read(cx).raw);
    });
    let reopened =
        window.new(|cx| Workbench::with_store(storage::Store::open(&path).unwrap(), cx));
    reopened.update(window, |host, cx| {
        assert!(!host.snapshot(cx).websocket_follow_latest);
        assert!(host.snapshot(cx).websocket_raw);
    });
    let mut old = serde_json::to_value(Draft::default()).unwrap();
    old.as_object_mut()
        .unwrap()
        .remove("websocket_follow_latest");
    old.as_object_mut().unwrap().remove("websocket_raw");
    let old: Draft = serde_json::from_value(old).unwrap();
    assert!(old.websocket_follow_latest);
    assert!(!old.websocket_raw);
}

#[gpui::test]
fn full_payload_retention_and_eviction_keep_stable_event_ids(cx: &mut gpui::TestAppContext) {
    let directory = tempfile::tempdir().unwrap();
    let (host, window) = cx.add_window_view(|_, cx| {
        Workbench::with_store(
            storage::Store::open(&directory.path().join("retention.sqlite3")).unwrap(),
            cx,
        )
    });
    host.update(window, |host, cx| {
        let text = "文".repeat(30_000);
        host.ws_push(MessageKind::Received, text.clone(), cx);
        {
            let ws = host.ws.read(cx);
            assert_eq!(ws.log[0].payload, text);
            assert_eq!(ws.output.read(cx).content(), text);
        }
        host.ws.update(cx, |ws, _| ws.follow = false);
        for _ in 0..500 {
            host.ws_push(MessageKind::Status, "status".into(), cx);
        }
        {
            let ws = host.ws.read(cx);
            assert_eq!(ws.log.len(), 500);
            assert_eq!(ws.log.front().unwrap().id, 2);
            assert!(ws.log.iter().any(|event| Some(event.id) == ws.selected));
        }
        host.clear_websocket_messages(cx);
        for _ in 0..9 {
            host.ws_push(MessageKind::Received, "x".repeat(1024 * 1024), cx);
        }
        let ws = host.ws.read(cx);
        assert_eq!(ws.log.len(), 8);
        assert!(
            ws.log
                .iter()
                .map(|event| event.payload.len())
                .sum::<usize>()
                <= 8 * 1024 * 1024
        );
    });
}

#[gpui::test]
fn decrypted_tab_preserves_original_ignores_stale_results_and_persists_plugin(
    cx: &mut gpui::TestAppContext,
) {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("decoder.sqlite3");
    let (host, window) = cx.add_window_view(|_, cx| {
        let mut host = Workbench::with_store(storage::Store::open(&path).unwrap(), cx);
        host.group_edit = Some(GroupEdit::CreateCollection);
        host.group_name
            .update(cx, |entry, cx| entry.set_value("WS", cx));
        host.save_group(cx);
        host.add_request(cx);
        host.load(
            &Draft {
                method: "WS".into(),
                url: "ws://localhost/".into(),
                ..Default::default()
            },
            cx,
        );
        host.ws_push(
            MessageKind::Received,
            r#"{"encrypted_data":"ciphertext"}"#.into(),
            cx,
        );
        host
    });
    // Bind through the same controlled Select event used by pointer/keyboard selection.
    let (select, value) = host.read_with(window, |host, cx| {
        (
            host.ws.read(cx).decoder_select.clone(),
            decoder_bindings(host.plugin_host.read(cx).catalog())
                .into_iter()
                .find(|(_, b, _)| b.id == "com.wps.event-decrypt")
                .unwrap()
                .0,
        )
    });
    select.update(window, |_, cx| cx.emit(SelectEvent::Changed(value.into())));
    host.update(window, |host, cx| {
        assert!(
            host.workspace.entries[0]
                .request
                .draft
                .event_decoder
                .is_some()
        );
        host.ws.update(cx, |ws, _| {
            ws.detail_tab = 1;
            ws.decrypted = Some(Ok(r#"{"message":"decrypted"}"#.into()));
        });
        host.ws_sync_detail(cx);
        assert!(
            host.ws
                .read(cx)
                .output
                .read(cx)
                .content()
                .contains("decrypted")
        );
        assert!(host.ws.read(cx).log[0].payload.contains("ciphertext"));
        let selected = host.ws.update(cx, |ws, _| {
            ws.decode_generation = 9;
            ws.detail_tab = 0;
            ws.selected.unwrap()
        });
        host.ws_sync_detail(cx);
        host.ws_finish_decode(8, selected, Ok("stale".to_string().into()), cx);
        assert!(
            host.ws
                .read(cx)
                .output
                .read(cx)
                .content()
                .contains("ciphertext")
        );
        assert!(!host.ws.read(cx).output.read(cx).content().contains("stale"));
        host.ws.update(cx, |ws, _| ws.detail_tab = 1);
        host.ws_sync_detail(cx);
        host.persist(cx);
    });
    let more = window.debug_bounds("websocket-content-trigger").unwrap();
    window.simulate_click(more.center(), gpui::Modifiers::default());
    assert!(window.debug_bounds("websocket-event-decoder").is_none());
    let bounds = window.debug_bounds("websocket-copy-payload").unwrap();
    window.simulate_click(bounds.center(), gpui::Modifiers::default());
    assert_eq!(
        window.read_from_clipboard().unwrap().text().unwrap(),
        r#"{"message":"decrypted"}"#
    );
    // Decoder selection belongs to request settings and persists with the draft.
    let settings = window.debug_bounds("request-config-4").unwrap();
    window.simulate_click(settings.center(), gpui::Modifiers::default());
    assert!(window.debug_bounds("websocket-decoder-settings").is_none());
    let decoder = window.debug_bounds("websocket-event-decoder").unwrap();
    window.simulate_click(decoder.center(), gpui::Modifiers::default());
    window.simulate_click(
        gpui::point(decoder.left() + px(40.), decoder.top() + px(58.)),
        gpui::Modifiers::default(),
    );
    host.update(window, |host, cx| {
        assert!(host.snapshot(cx).event_decoder.is_none());
        assert!(host.request_config.read(cx).config == 4);
    });
    let decoder = window.debug_bounds("websocket-event-decoder").unwrap();
    window.simulate_click(decoder.center(), gpui::Modifiers::default());
    window.simulate_keystrokes("end");
    window.simulate_keystrokes("enter");
    window.simulate_keystrokes("escape");
    host.update(window, |host, cx| {
        assert!(host.ws.read(cx).menu.is_none());
        assert!(host.snapshot(cx).event_decoder.is_some());
        host.persist(cx);
    });
    let reopened =
        window.new(|cx| Workbench::with_store(storage::Store::open(&path).unwrap(), cx));
    reopened.update(window, |host, cx| {
        assert_eq!(
            host.snapshot(cx).event_decoder.unwrap().id,
            "com.wps.event-decrypt"
        );
        assert!(host.ws.read(cx).decrypted.is_none());
        assert!(host.ws.read(cx).log.is_empty());
    });
}

#[gpui::test]
fn both_event_tabs_fold_nested_json_without_changing_copy_or_raw(
    cx: &mut gpui::TestAppContext,
) {
    let dir = tempfile::tempdir().unwrap();
    let payload = r#"{"data":{"items":[{"id":1},{"id":2}]},"ok":true}"#;
    let (host, window) = cx.add_window_view(|_, cx| {
        let mut host = Workbench::with_store(
            storage::Store::open(&dir.path().join("fold.sqlite3")).unwrap(),
            cx,
        );
        host.group_edit = Some(GroupEdit::CreateCollection);
        host.group_name.update(cx, |e, cx| e.set_value("WS", cx));
        host.save_group(cx);
        host.add_request(cx);
        host.load(
            &Draft {
                method: "WS".into(),
                url: "ws://localhost/".into(),
                ..Default::default()
            },
            cx,
        );
        host.ws_push(MessageKind::Received, payload.into(), cx);
        host
    });
    for tab in [0, 1] {
        host.update(window, |host, cx| {
            host.ws.update(cx, |ws, _| {
                ws.detail_tab = tab;
                ws.raw = false;
                ws.decrypted = Some(Ok(payload.into()));
            });
            host.ws_sync_detail(cx);
        });
        assert!(
            window.debug_bounds("json-fold-3").is_some(),
            "tab {tab}, detail {:?}",
            window.debug_bounds("websocket-event-detail")
        );
        let fold = window.debug_bounds("json-fold-2").unwrap();
        window.simulate_click(fold.center(), gpui::Modifiers::default());
        assert!(window.debug_bounds("json-fold-3").is_none());
        host.update(window, |host, cx| {
            let json: serde_json::Value =
                serde_json::from_str(host.ws.read(cx).output.read(cx).content()).unwrap();
            assert_eq!(json["data"]["items"].as_array().unwrap().len(), 2);
        });
        let more = window.debug_bounds("websocket-content-trigger").unwrap();
        window.simulate_click(more.center(), gpui::Modifiers::default());
        let copy = window.debug_bounds("websocket-copy-payload").unwrap();
        window.simulate_click(copy.center(), gpui::Modifiers::default());
        assert_eq!(
            window.read_from_clipboard().unwrap().text().unwrap(),
            payload
        );
        let fold = window.debug_bounds("json-fold-2").unwrap();
        window.simulate_click(fold.center(), gpui::Modifiers::default());
        assert!(window.debug_bounds("json-fold-3").is_some());
        let format = host.read_with(window, |host, cx| host.ws.read(cx).format_select.clone());
        format.update(window, |_, cx| cx.emit(SelectEvent::Changed("raw".into())));
        assert!(window.debug_bounds("json-fold-2").is_none());
        host.update(window, |host, cx| {
            assert_eq!(host.ws.read(cx).output.read(cx).content(), payload)
        });
    }
}
