    use super::*;
    #[gpui::test]
    fn pasted_text_survives_draft_restore_and_managed_queue_edit(cx: &mut gpui::TestAppContext) {
        cx.update(super::super::bind_prompt_editor_keys);
        let (composer, window) =
            cx.add_window_view(|_, cx| Composer::new("Message", cx).managed_queue(true));
        let content = "完整原文 including ``` fences\n".repeat(25);
        window.update(|window, cx| {
            cx.write_to_clipboard(gpui::ClipboardItem::new_string(content.clone()));
            window.focus(&composer.focus_handle(cx), cx);
        });
        window.simulate_keystrokes("ctrl-v");
        window.run_until_parked();
        composer.update(window, |composer, cx| {
            assert_eq!(composer.references.len(), 1);
            let draft = composer.value(cx).to_owned();
            let refs = composer.references.clone();
            assert!(!draft.contains("完整原文"));
            composer.set_draft(draft, Vec::new(), cx);
            composer.set_references(refs, cx);
            composer.set_busy(true, cx);
            composer.submit(cx);
            assert!(
                composer.queue[0]
                    .submission
                    .prompt_text()
                    .contains(&content)
            );
            composer.set_value("unsent draft", cx);
            composer.queue_edit(0, cx);
        });
        window.update(|window, cx| {
            let editor = composer.read(cx).queue_editor.as_ref().unwrap().1.clone();
            window.focus(&editor.focus_handle(cx), cx);
            cx.write_to_clipboard(gpui::ClipboardItem::new_string("第二份原文\n".repeat(25)));
        });
        window.simulate_keystrokes("ctrl-v");
        window.run_until_parked();
        composer.update(window, |composer, cx| {
            composer.save_queue_edit(cx);
            assert_eq!(composer.queue[0].submission.references.len(), 2);
            let prompt = composer.queue[0].submission.prompt_text();
            assert!(prompt.contains(&content));
            assert!(prompt.contains(&"第二份原文\n".repeat(25)));
            assert_eq!(composer.value(cx), "unsent draft");
            composer.queue_edit(0, cx);
            composer
                .queue_editor
                .as_ref()
                .unwrap()
                .1
                .update(cx, |editor, cx| editor.set_value("remove references", cx));
            composer.save_queue_edit(cx);
            assert!(composer.queue[0].submission.references.is_empty());
        });
    }
    #[gpui::test]
    fn managed_queue_edit_preserves_draft_attachments_and_dispatch_identity(
        cx: &mut gpui::TestAppContext,
    ) {
        use std::{cell::RefCell, rc::Rc};
        let (composer, window) =
            cx.add_window_view(|_, cx| Composer::new("Message", cx).managed_queue(true));
        let sent = Rc::new(RefCell::new(Vec::new()));
        let events = sent.clone();
        let _subscription = window.update(|_, cx| {
            cx.subscribe(&composer, move |_, event, _| {
                if let ComposerEvent::QueueSubmitted { id, submission } = event {
                    events.borrow_mut().push((*id, submission.clone()));
                }
            })
        });
        let image = PastedImage::new(gpui::ImageFormat::Png, vec![1, 2, 3]);
        let mut reference = super::super::ComposerReference::file("/project/main.rs", false);
        reference.token = "@main.rs".into();
        composer.update(window, |composer, cx| {
            composer.set_busy(true, cx);
            composer.set_draft(
                format!("original {}", reference.token),
                vec![image.clone()],
                cx,
            );
            composer.set_references(vec![reference.clone()], cx);
            composer.submit(cx);
            composer.set_value("keep my unsent draft", cx);
        });
        window.run_until_parked();
        let edit = window.debug_bounds("composer-queue-edit-1").unwrap();
        window.simulate_click(edit.center(), Default::default());
        composer.update(window, |composer, cx| {
            assert_eq!(composer.queue_len(), 1);
            assert_eq!(composer.value(cx), "keep my unsent draft");
            let editor = composer.queue_editor.as_ref().unwrap().1.clone();
            editor.update(cx, |editor, cx| {
                editor.set_value(format!("edited {}", reference.token), cx)
            });
            composer.set_busy(false, cx);
            assert_eq!(composer.queue_len(), 1, "editing must hold the FIFO head");
        });
        let save = window.debug_bounds("composer-queue-edit-save").unwrap();
        window.simulate_click(save.center(), Default::default());
        window.run_until_parked();
        assert_eq!(sent.borrow().len(), 1);
        let sent = sent.borrow();
        assert_eq!(sent[0].0, 1);
        assert_eq!(
            sent[0].1.text.as_ref(),
            format!("edited {}", reference.token)
        );
        assert_eq!(sent[0].1.images, vec![image]);
        assert_eq!(sent[0].1.references[0].path, reference.path);
        composer.read_with(window, |composer, cx| {
            assert_eq!(composer.value(cx), "keep my unsent draft");
            assert!(composer.queue_editor.is_none());
        });
    }

    #[gpui::test]
    fn restored_queues_allocate_ids_and_wait_across_scope_changes(cx: &mut gpui::TestAppContext) {
        let (composer, window) =
            cx.add_window_view(|_, cx| Composer::new("Message", cx).managed_queue(true));
        let events = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let logged = events.clone();
        let _subscription = window.update(|_, cx| {
            cx.subscribe(&composer, move |_, event, _| match event {
                ComposerEvent::QueueEdited { id, .. } => logged.borrow_mut().push((*id, 0)),
                ComposerEvent::QueueMoved { source, target } => {
                    logged.borrow_mut().push((*source, *target))
                }
                ComposerEvent::QueueAdded { id, .. } => logged.borrow_mut().push((0, *id)),
                ComposerEvent::QueueSubmitted { .. } => panic!("unexpected dispatch"),
                _ => {}
            })
        });
        composer.update(window, |c, cx| {
            let first = c.load_paused_submission("a", ComposerSubmission::text("first"), None, cx);
            let second =
                c.load_paused_submission("a", ComposerSubmission::text("second"), None, cx);
            let other = c.load_paused_submission("b", ComposerSubmission::text("other"), None, cx);
            c.set_queue_scope("b".into(), cx);
            c.set_busy(false, cx);
            c.set_queue_scope("a".into(), cx);
            c.set_busy(false, cx);
            c.submit_scoped_queue("b", cx);
            c.queue_move(second, other, cx);
            c.queue_move(second, first, cx);
            c.queue_edit(0, cx);
            c.save_queue_edit(cx);
            c.set_busy(true, cx);
            c.set_value("new", cx);
            c.submit(cx);
            assert_eq!(c.queue_len(), 4);
            assert_eq!(c.queue[0].text.as_ref(), "second");
            assert_eq!(c.queue[1].id, first);
        });
        window.run_until_parked();
        assert_eq!(*events.borrow(), vec![(2, 1), (2, 0), (0, 4)]);
    }

    #[gpui::test]
    fn paused_queue_can_return_images_and_references_to_an_empty_draft(
        cx: &mut gpui::TestAppContext,
    ) {
        let (composer, window) =
            cx.add_window_view(|_, cx| Composer::new("Message", cx).managed_queue(true));
        let image = PastedImage::new(gpui::ImageFormat::Png, vec![1, 2, 3]);
        let mut reference = super::super::ComposerReference::file("/project/main.rs", false);
        reference.token = "@main.rs".into();
        composer.update(window, |c, cx| {
            c.set_queue_scope("a".into(), cx);
            c.set_busy(true, cx);
            c.set_draft("fix @main.rs", vec![image.clone()], cx);
            c.set_references(vec![reference.clone()], cx);
            c.submit(cx);
            c.set_value("second", cx);
            c.submit(cx);
            c.pause_scoped_queue("a", "failed", cx);
            c.set_busy(false, cx);
            c.set_value("draft", cx);
            c.take_queue_head("a", cx);
            assert_eq!(c.value(cx), "draft");
            assert_eq!(c.queue_len(), 2);
            c.set_value("", cx);
        });
        window.run_until_parked();
        let take = window.debug_bounds("composer-queue-take").unwrap();
        window.simulate_click(take.center(), Default::default());
        window.run_until_parked();
        composer.read_with(window, |c, cx| {
            assert_eq!(c.value(cx), "fix @main.rs");
            assert_eq!(c.attachments(), &[image]);
            assert_eq!(c.references(cx)[0].path, reference.path);
            assert!(c.paused_queues.contains_key("a"));
            assert_eq!(c.queue_len(), 1);
        });
    }

    #[gpui::test]
    fn paused_queue_restores_attachments_and_resumes_only_the_selected_scope(
        cx: &mut gpui::TestAppContext,
    ) {
        use std::{cell::RefCell, rc::Rc};
        let (composer, window) =
            cx.add_window_view(|_, cx| Composer::new("Message", cx).managed_queue(true));
        let events = Rc::new(RefCell::new(Vec::new()));
        let sent = events.clone();
        let _subscription = window.update(|_, cx| {
            cx.subscribe(&composer, move |_, event, _| {
                if let ComposerEvent::QueueSubmitted { id, submission } = event {
                    sent.borrow_mut().push((*id, submission.clone()));
                }
            })
        });
        let image = PastedImage::new(gpui::ImageFormat::Png, vec![1, 2, 3]);
        composer.update(window, |c, cx| {
            c.set_queue_scope("a".into(), cx);
            c.set_busy(true, cx);
            c.set_draft("first", vec![image.clone()], cx);
            c.submit(cx);
            c.set_value("next", cx);
            c.submit(cx);
            c.set_queue_scope("b".into(), cx);
            c.set_value("other", cx);
            c.submit(cx);
            c.set_queue_scope("a".into(), cx);
            c.set_busy(false, cx);
        });
        let first = events.borrow()[0].1.clone();
        composer.update(window, |c, cx| {
            c.set_value("draft", cx);
            c.restore_scoped_submission("a", 1, first.clone(), "failed", cx);
            c.restore_scoped_submission("a", 1, first, "failed", cx);
            c.set_busy(false, cx);
            c.submit_scoped_queue("a", cx);
            c.submit_scoped_queue("b", cx);
            assert_eq!(c.queue_len(), 2);
            assert_eq!(c.value(cx), "draft");
        });
        assert_eq!(events.borrow()[1].0, 3);
        window.run_until_parked();
        let resume = window.debug_bounds("composer-queue-toggle").unwrap();
        window.simulate_click(resume.center(), Default::default());
        window.run_until_parked();
        assert_eq!(events.borrow().len(), 3);
        assert_eq!(events.borrow()[2].0, 1);
        assert_eq!(events.borrow()[2].1.images, vec![image]);
        composer.update(window, |c, cx| {
            c.set_busy(true, cx);
            c.pause_scoped_queue("a", "stopped", cx);
            c.set_busy(false, cx);
            assert_eq!(c.queue[0].id, 2);
            c.remove_queued(2, cx);
            assert!(c.paused_queues.is_empty());
        });
    }

    #[gpui::test]
    fn cancelling_managed_queue_edit_keeps_original_text_and_order(cx: &mut gpui::TestAppContext) {
        let (composer, window) =
            cx.add_window_view(|_, cx| Composer::new("Message", cx).managed_queue(true));
        composer.update(window, |composer, cx| {
            composer.set_busy(true, cx);
            for text in ["first", "second"] {
                composer.set_value(text, cx);
                composer.submit(cx);
            }
            composer.queue_edit(0, cx);
            composer
                .queue_editor
                .as_ref()
                .unwrap()
                .1
                .update(cx, |editor, cx| editor.set_value("unsaved", cx));
            composer.cancel_queue_edit(cx);
            assert_eq!(composer.queue[0].text.as_ref(), "first");
            assert_eq!(composer.queue[1].text.as_ref(), "second");
            assert_eq!(composer.queue[0].id, 1);
            assert!(composer.queue_editor.is_none());
        });
    }

    #[gpui::test]
    fn structured_references_stay_compact_restore_and_submit_with_exact_context(
        cx: &mut gpui::TestAppContext,
    ) {
        let composer = cx.new(|cx| Composer::new("Message", cx));
        composer.update(cx, |c, cx| {
            c.set_value("解释", cx);
            c.add_reference(
                super::super::ComposerReference::selection(
                    "/project/a/源.rs",
                    2,
                    3,
                    "short selection",
                ),
                cx,
            );
            c.add_reference(
                super::super::ComposerReference::selection(
                    "/project/b/源.rs",
                    2,
                    3,
                    "different selection",
                ),
                cx,
            );
            c.add_reference(
                super::super::ComposerReference::selection(
                    "/project/long.rs",
                    1,
                    200,
                    &"long text\n".repeat(200),
                ),
                cx,
            );
            let text = c.value(cx);
            let references = c.references(cx);
            assert!(text.len() < 160);
            assert!(!text.contains("short selection"));
            assert_eq!(references.len(), 3);
            assert_ne!(references[0].token, references[1].token);
            c.set_draft(text.clone(), Vec::new(), cx);
            c.set_references(references.clone(), cx);
            assert_eq!(c.references(cx), references);
            let submission = c.submission(text, cx);
            let prompt = submission.prompt_text();
            assert!(prompt.contains("/project/a/源.rs，行范围 2-3"));
            assert!(prompt.contains("short selection"));
            assert!(!prompt.contains("long text"));
            assert!(c.references(cx).is_empty());
            c.context_on_at = true;
            c.set_draft("查看 @main.rs", Vec::new(), cx);
            c.add_reference(
                super::super::ComposerReference::file("/project/main.rs", false),
                cx,
            );
            assert_eq!(c.value(cx).as_ref(), "查看 @main.rs ");
            assert!(!c.context_panel_open());
            let mut removed = submission.clone();
            removed.text = "删除全部引用".into();
            assert_eq!(removed.prompt_text(), "删除全部引用");
        });
    }

    #[gpui::test]
    fn managed_queue_sends_fifo_keeps_drafts_and_requires_explicit_steering_acceptance(
        cx: &mut gpui::TestAppContext,
    ) {
        use std::{cell::RefCell, rc::Rc};
        struct Preview(Entity<Composer>);
        impl Render for Preview {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                div()
                    .size_full()
                    .flex()
                    .flex_col()
                    .justify_end()
                    .child(self.0.clone())
            }
        }
        let (preview, window) = cx.add_window_view(|_, cx| {
            Preview(cx.new(|cx| {
                Composer::new("Message", cx)
                    .clear_on_submit(false)
                    .stop_on_busy(true)
                    .managed_queue(true)
            }))
        });
        let composer = preview.read_with(window, |view, _| view.0.clone());
        let dispatched = Rc::new(RefCell::new(Vec::new()));
        let steering = Rc::new(RefCell::new(Vec::new()));
        let dispatch_events = dispatched.clone();
        let steer_events = steering.clone();
        let _subscription = window.update(|_, cx| {
            cx.subscribe(&composer, move |_, event, _| {
                if let ComposerEvent::QueueSubmitted { id, submission } = event {
                    dispatch_events
                        .borrow_mut()
                        .push((*id, submission.text.to_string()));
                }
                if let ComposerEvent::QueueSteerRequested { id, .. } = event {
                    steer_events.borrow_mut().push(*id);
                }
            })
        });
        composer.update(window, |composer, cx| {
            composer.set_busy(true, cx);
            composer.set_todos(
                vec![super::super::TodoListItem {
                    content: "Active task".into(),
                    status: super::super::TodoListStatus::InProgress,
                }],
                cx,
            );
            composer.set_value("first", cx);
        });
        assert!(window.debug_bounds("composer-stop-current").is_some());
        let send = window.debug_bounds("composer-send-or-stop").unwrap();
        window.simulate_click(send.center(), gpui::Modifiers::default());
        composer.update(window, |composer, cx| {
            assert_eq!(composer.queue_len(), 1);
            assert!(composer.value(cx).is_empty());
            composer.set_value("second", cx);
            composer.submit(cx);
        });
        let (first, second) = composer.read_with(window, |composer, _| {
            (composer.queue[0].id, composer.queue[1].id)
        });
        assert_eq!(second, 2);
        let button = window.debug_bounds("composer-queue-steer-2").unwrap();
        let todo = window.debug_bounds("glass-composer-todo-panel").unwrap();
        assert!(
            todo.bottom() < button.top(),
            "todo must not cover queued prompt controls"
        );
        window.simulate_click(button.center(), gpui::Modifiers::default());
        assert_eq!(*steering.borrow(), vec![second]);
        composer.read_with(window, |composer, _| assert_eq!(composer.queue_len(), 2));
        composer.update(window, |composer, cx| {
            composer.set_value("keep this unsent draft", cx);
            composer.set_busy(false, cx);
        });
        assert_eq!(*dispatched.borrow(), vec![(first, "first".to_string())]);
        composer.update(window, |composer, cx| {
            composer.set_busy(true, cx);
            composer.set_busy(false, cx);
        });
        assert_eq!(
            *dispatched.borrow(),
            vec![(first, "first".to_string()), (second, "second".to_string())]
        );
        composer.read_with(window, |composer, cx| {
            assert_eq!(composer.queue_len(), 0);
            assert_eq!(composer.value(cx).as_ref(), "keep this unsent draft");
        });
    }

    #[gpui::test]
    fn managed_queue_offers_steering_for_image_submissions(cx: &mut gpui::TestAppContext) {
        use std::{cell::RefCell, rc::Rc};
        let (composer, window) =
            cx.add_window_view(|_, cx| Composer::new("Message", cx).managed_queue(true));
        let steered = Rc::new(RefCell::new(Vec::new()));
        let events = steered.clone();
        let _subscription = window.update(|_, cx| {
            cx.subscribe(&composer, move |_, event, _| {
                if let ComposerEvent::QueueSteerRequested { id, submission } = event {
                    events.borrow_mut().push((
                        *id,
                        submission.text.to_string(),
                        submission.images.len(),
                    ));
                }
            })
        });
        let image = PastedImage::new(gpui::ImageFormat::Png, vec![1, 2, 3]);
        composer.update(window, |composer, cx| {
            composer.set_busy(true, cx);
            composer.set_draft("看这张图", vec![image], cx);
        });
        window.run_until_parked();
        composer.update(window, |composer, cx| composer.submit(cx));
        let id = composer.read_with(window, |composer, _| composer.queue[0].id);
        // 带图消息同样出现引导按钮，点击携带原文与图片数量。
        let selector: &'static str =
            Box::leak(format!("composer-queue-steer-{id}").into_boxed_str());
        let button = window
            .debug_bounds(selector)
            .expect("image submissions must expose the steer control");
        window.simulate_click(button.center(), gpui::Modifiers::default());
        assert_eq!(
            *steered.borrow(),
            vec![(id, "看这张图".to_string(), 1usize)]
        );
        composer.read_with(window, |composer, _| assert_eq!(composer.queue_len(), 1));
    }

    #[gpui::test]
    fn todo_panel_sits_above_editor_yields_to_at_panel_and_keeps_draft(
        cx: &mut gpui::TestAppContext,
    ) {
        struct Preview(Entity<Composer>);
        impl Render for Preview {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                div()
                    .size_full()
                    .flex()
                    .flex_col()
                    .justify_end()
                    .p_4()
                    .child(self.0.clone())
            }
        }
        let (preview, window) = cx.add_window_view(|_, cx| {
            Preview(cx.new(|cx| {
                Composer::new("Message", cx).context_panel(
                    "attach",
                    "Context",
                    [ComposerContextSection::untitled([
                        ComposerContextEntry::new("file", "File"),
                    ])],
                )
            }))
        });
        let composer = preview.read_with(window, |preview, _| preview.0.clone());
        composer.update(window, |composer, cx| {
            composer.set_value("keep my draft", cx);
            composer.set_todos(
                vec![super::super::TodoListItem {
                    content: "检查实现".into(),
                    status: super::super::TodoListStatus::InProgress,
                }],
                cx,
            );
        });
        let panel = window.debug_bounds("glass-composer-todo-panel").unwrap();
        let toggle = window.debug_bounds("todo-list-toggle").unwrap();
        assert!(
            panel.bottom() < window.update(|window, _| window.viewport_size()).height - px(40.)
        );
        assert!(window.debug_bounds("todo-list-rows").is_none());
        window.simulate_click(toggle.center(), gpui::Modifiers::default());
        assert!(window.debug_bounds("todo-list-rows").is_some());
        composer.update(window, |composer, cx| {
            let mut updated = composer.todos.clone();
            updated[0].content = "验证改动".into();
            composer.set_todos(updated, cx);
        });
        assert!(window.debug_bounds("todo-list-rows").is_some());
        let toggle = window.debug_bounds("todo-list-toggle").unwrap();
        window.simulate_click(toggle.center(), gpui::Modifiers::default());
        composer.update(window, |composer, cx| {
            let mut updated = composer.todos.clone();
            updated[0].status = super::super::TodoListStatus::Pending;
            composer.set_todos(updated, cx);
        });
        assert!(window.debug_bounds("todo-list-rows").is_none());
        let toggle = window.debug_bounds("todo-list-toggle").unwrap();
        window.simulate_click(toggle.center(), gpui::Modifiers::default());
        composer.update(window, |composer, cx| composer.set_queue_scope("other".into(), cx));
        assert!(window.debug_bounds("todo-list-rows").is_none());
        composer.update(window, |composer, cx| composer.open_context_panel(cx));
        assert!(window.debug_bounds("glass-composer-todo-panel").is_none());
        composer.update(window, |composer, cx| composer.close_context_panel(cx));
        assert!(window.debug_bounds("glass-composer-todo-panel").is_some());
        let toggle = window.debug_bounds("todo-list-toggle").unwrap();
        window.simulate_click(toggle.center(), gpui::Modifiers::default());
        assert!(window.debug_bounds("todo-list-rows").is_some());
        composer.update(window, |composer, cx| {
            composer.set_todos(
                vec![super::super::TodoListItem {
                    content: "检查实现".into(),
                    status: super::super::TodoListStatus::Completed,
                }],
                cx,
            )
        });
        assert!(window.debug_bounds("todo-list-rows").is_none());
        composer.read_with(window, |composer, cx| {
            assert_eq!(composer.value(cx).as_ref(), "keep my draft")
        });
        composer.update(window, |composer, cx| composer.set_todos(Vec::new(), cx));
        assert!(window.debug_bounds("glass-composer-todo-panel").is_none());
    }

    #[test]
    fn context_queries_are_caret_scoped_and_do_not_match_email_addresses() {
        assert_eq!(
            context_query_range("检查 @wps 后续", "检查 @wp".len()),
            Some("检查 ".len().."检查 @wps".len())
        );
        assert_eq!(
            context_query_range("@文件", "@文件".len()),
            Some(0.."@文件".len())
        );
        assert_eq!(context_query_range("email@wps", 9), None);
        assert_eq!(context_query_range("@wps ", 5), None);
        assert_eq!(context_query_range("检查", 1), None);
    }

    #[gpui::test]
    fn context_filter_matches_labels_and_descriptions_and_replaces_middle_query(
        cx: &mut gpui::TestAppContext,
    ) {
        struct Preview(Entity<Composer>);
        impl Render for Preview {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                div().w(px(650.)).pt(px(300.)).child(self.0.clone())
            }
        }
        let (preview, window) = cx.add_window_view(|_, cx| {
            Preview(cx.new(|cx| {
                Composer::new("Message", cx)
                    .context_on_at(true)
                    .context_panel(
                        "attach",
                        "Context",
                        [ComposerContextSection::new(
                            "Skills",
                            [
                                ComposerContextEntry::new("wps", "wps365-skills")
                                    .description("Manage documents")
                                    .insert_mention(false),
                                ComposerContextEntry::new("review", "code-review")
                                    .description("Review code")
                                    .insert_mention(false),
                            ],
                        )],
                    )
            }))
        });
        let composer = preview.read_with(window, |preview, _| preview.0.clone());
        composer.update(window, |composer, cx| composer.set_value("@WPS", cx));
        assert!(window.debug_bounds("composer-context:wps").is_some());
        assert!(window.debug_bounds("composer-context:review").is_none());
        composer.update(window, |composer, cx| composer.set_value("@documents", cx));
        assert!(window.debug_bounds("composer-context:wps").is_some());
        composer.update(window, |composer, cx| composer.set_value("@unmatched", cx));
        assert!(window.debug_bounds("composer-context-empty").is_some());
        composer.update(window, |composer, cx| {
            composer.set_value("检查 @wp 后续", cx);
            composer.editor.update(cx, |editor, cx| {
                let caret = "检查 @wp".len();
                editor.replace_range(caret..caret, "", cx);
            });
            composer.add_context_token("$wps365-skills", 0x007aff, cx);
            assert_eq!(composer.value(cx).as_ref(), "检查 $wps365-skills 后续");
            assert_eq!(
                composer.editor.read(cx).selection_range().end,
                "检查 $wps365-skills ".len()
            );
        });
    }

    #[gpui::test]
    fn busy_stop_button_works_with_disabled_editor_and_preserves_draft(
        cx: &mut gpui::TestAppContext,
    ) {
        use std::{cell::Cell, rc::Rc};
        let (composer, window) =
            cx.add_window_view(|_, cx| Composer::new("Message", cx).stop_on_busy(true));
        let stops = Rc::new(Cell::new(0));
        let submits = Rc::new(Cell::new(0));
        let stop_count = stops.clone();
        let submit_count = submits.clone();
        let _subscription = window.update(|_, cx| {
            cx.subscribe(&composer, move |_, event, _| match event {
                ComposerEvent::StopRequested => stop_count.set(stop_count.get() + 1),
                ComposerEvent::Submitted(_) => submit_count.set(submit_count.get() + 1),
                _ => {}
            })
        });
        composer.update(window, |this, cx| {
            this.set_value("keep draft", cx);
            this.set_disabled(true, cx);
            this.set_busy(true, cx);
        });
        let button = window.debug_bounds("composer-send-or-stop").unwrap();
        window.simulate_click(button.center(), gpui::Modifiers::default());
        assert_eq!(stops.get(), 1);
        assert_eq!(submits.get(), 0);
        composer.read_with(window, |this, cx| {
            assert_eq!(this.value(cx).as_ref(), "keep draft")
        });
        composer.update(window, |this, cx| {
            this.set_busy(false, cx);
            this.set_disabled(false, cx);
        });
        let button = window.debug_bounds("composer-send-or-stop").unwrap();
        window.simulate_click(button.center(), gpui::Modifiers::default());
        assert_eq!(stops.get(), 1);
        assert_eq!(submits.get(), 1);
    }

    #[gpui::test]
    fn literal_context_tokens_replace_at_trigger_preserve_draft_and_panel_updates_stay_open(
        cx: &mut gpui::TestAppContext,
    ) {
        let composer = cx.new(|cx| {
            Composer::new("Message", cx)
                .context_panel(
                    "attach",
                    "Context",
                    [ComposerContextSection::untitled([
                        ComposerContextEntry::new("skill:review", "review").insert_mention(false),
                    ])],
                )
                .context_on_at(true)
        });
        composer.update(cx, |composer, cx| {
            composer.set_draft(
                "检查代码 @",
                vec![PastedImage::new(gpui::ImageFormat::Png, vec![1, 2, 3])],
                cx,
            );
            composer.open_context_panel(cx);
            composer.set_context_sections(
                [ComposerContextSection::new(
                    "Skills",
                    [ComposerContextEntry::new("skill:review", "review").insert_mention(false)],
                )],
                cx,
            );
            assert!(composer.context_panel_open());
            composer.add_context_token("$review", 0x007aff, cx);
            assert_eq!(composer.value(cx).as_ref(), "检查代码 $review ");
            assert_eq!(composer.attachments().len(), 1);
            composer.set_value("mail@example.com@", cx);
            composer.add_context_token("$review", 0x007aff, cx);
            assert_eq!(composer.value(cx).as_ref(), "mail@example.com@ $review ");
        });
    }

    #[gpui::test]
    fn action_context_entries_consume_only_the_at_query(cx: &mut gpui::TestAppContext) {
        let composer = cx.new(|cx| Composer::new("Message", cx).context_on_at(true));
        composer.update(cx, |c, cx| {
            c.set_draft(
                "检查代码 @知微",
                vec![PastedImage::new(gpui::ImageFormat::Png, vec![1, 2, 3])],
                cx,
            );
            c.clear_context_query(cx);
            assert_eq!(c.value(cx).as_ref(), "检查代码 ");
            assert_eq!(c.attachments().len(), 1);
            c.set_value("mail@example.com", cx);
            c.clear_context_query(cx);
            assert_eq!(c.value(cx).as_ref(), "mail@example.com");
            c.set_value("没有提及的草稿", cx);
            c.clear_context_query(cx);
            assert_eq!(c.value(cx).as_ref(), "没有提及的草稿");
        });
    }

    #[test]
    fn context_usage_clamps_remaining_and_handles_unknown_capacity() {
        let usage = ComposerContextUsage::new(32000, 128000);
        assert_eq!(usage.remaining_tokens(), 96000);
        assert_eq!(usage.remaining_percent(), 75);
        assert_eq!(usage.used_ratio(), 0.25);
        let full = ComposerContextUsage::new(200000, 128000);
        assert_eq!(full.remaining_tokens(), 0);
        assert_eq!(full.used_ratio(), 1.);
        assert_eq!(ComposerContextUsage::new(0, 0).remaining_percent(), 0);
        assert_eq!(
            ComposerContextUsage::new(u64::MAX, u64::MAX).remaining_tokens(),
            0
        );
    }

    #[gpui::test]
    fn context_usage_is_optional_and_updates_without_changing_the_prompt(
        cx: &mut gpui::TestAppContext,
    ) {
        let (composer, window) = cx.add_window_view(|_, cx| Composer::new("Message", cx));
        composer.update(window, |composer, cx| composer.set_value("keep draft", cx));
        assert!(window.debug_bounds("composer-context-usage").is_none());
        composer.update(window, |composer, cx| {
            composer.set_context_state(
                Some(ComposerContextState::Unknown {
                    used_tokens: None,
                    capacity_tokens: Some(128000),
                }),
                cx,
            )
        });
        assert!(window.debug_bounds("composer-context-usage").is_some());
        composer.update(window, |composer, cx| {
            composer.set_context_usage(Some(ComposerContextUsage::new(32000, 128000)), cx)
        });
        assert!(window.debug_bounds("composer-context-usage").is_some());
        composer.read_with(window, |composer, cx| {
            assert_eq!(composer.value(cx).as_ref(), "keep draft")
        });
        composer.update(window, |composer, cx| composer.set_context_usage(None, cx));
        assert!(window.debug_bounds("composer-context-usage").is_none());
    }

    #[gpui::test]
    fn restoring_drafts_isolates_images_and_nontext_notifications_do_not_emit_changed(
        cx: &mut gpui::TestAppContext,
    ) {
        use std::{cell::Cell, rc::Rc};
        let composer = cx.new(|cx| Composer::new("Message", cx));
        let changes = Rc::new(Cell::new(0));
        let received = changes.clone();
        let _observer = cx.new(|cx: &mut Context<()>| {
            cx.subscribe(&composer, move |_, _, event: &ComposerEvent, _| {
                if matches!(event, ComposerEvent::Changed(_)) {
                    received.set(received.get() + 1);
                }
            })
            .detach();
        });
        let image = PastedImage::new(gpui::ImageFormat::Png, vec![1, 2, 3]);
        composer.update(cx, |composer, cx| {
            composer.set_draft("A", vec![image.clone()], cx)
        });
        cx.run_until_parked();
        let editor = composer.read_with(cx, |composer, _| composer.editor.clone());
        editor.update(cx, |_, cx| cx.notify());
        cx.run_until_parked();
        assert_eq!(changes.get(), 0);
        composer.update(cx, |composer, cx| composer.set_draft("B", Vec::new(), cx));
        cx.run_until_parked();
        composer.read_with(cx, |composer, cx| {
            assert!(composer.attachments().is_empty());
            assert_eq!(composer.value(cx).as_ref(), "B");
        });
        composer.update(cx, |composer, cx| composer.set_draft("A", vec![image], cx));
        cx.run_until_parked();
        composer.read_with(cx, |composer, _| {
            assert_eq!(composer.attachments()[0].bytes(), &[1, 2, 3])
        });
        editor.update(cx, |editor, cx| editor.set_value("edited", cx));
        cx.run_until_parked();
        assert_eq!(changes.get(), 1);
        editor.update(cx, |_, cx| cx.notify());
        cx.run_until_parked();
        assert_eq!(changes.get(), 1);
    }

    #[gpui::test]
    fn at_trigger_opens_context_and_selected_path_replaces_the_trigger(
        cx: &mut gpui::TestAppContext,
    ) {
        let composer = cx.new(|cx| {
            Composer::new("Message", cx)
                .context_panel(
                    "attach",
                    "添加",
                    [ComposerContextSection::untitled([
                        ComposerContextEntry::new("file", "文件").insert_mention(false),
                    ])],
                )
                .context_on_at(true)
        });
        composer.update(cx, |composer, cx| composer.set_value("查看 @", cx));
        cx.run_until_parked();
        composer.update(cx, |composer, cx| {
            assert!(composer.context_panel_open());
            composer.close_context_panel(cx);
            composer.add_mention("src/main.rs", 0x007aff, cx);
            assert_eq!(composer.value(cx).as_ref(), "查看 @src/main.rs ");
        });
        cx.run_until_parked();
        composer.update(cx, |composer, cx| {
            composer.set_value("user@example.com", cx)
        });
        cx.run_until_parked();
        composer.read_with(cx, |composer, _| assert!(!composer.context_panel_open()));
    }

    #[gpui::test]
    fn refreshing_model_options_preserves_prompt_queue_and_valid_selection(
        cx: &mut gpui::TestAppContext,
    ) {
        let composer = cx.new(|cx| {
            Composer::new("Message", cx)
                .menu_chip(ComposerChip::new("model").option("a", "A").option("b", "B"))
        });
        composer.update(cx, |composer, cx| {
            composer.set_value("未发送的内容\n第二行", cx);
            composer
                .queue
                .push(ComposerSubmission::text("排队中的内容").into());
            composer.chip_values.insert("model".into(), "b".into());
            composer.set_menu_chip(
                ComposerChip::new("model").option("b", "B").option("c", "C"),
                cx,
            );
            assert_eq!(composer.value(cx).as_ref(), "未发送的内容\n第二行");
            assert_eq!(composer.queue_len(), 1);
            assert_eq!(composer.chip_values["model"].as_ref(), "b");
            assert_eq!(composer.menu_chips.len(), 1);
            composer.set_menu_chip(ComposerChip::new("model").option("c", "C"), cx);
            assert_eq!(composer.chip_values["model"].as_ref(), "c");
        });
    }

    #[gpui::test]
    fn toolbar_refresh_keeps_model_menu_open_until_options_are_removed(
        cx: &mut gpui::TestAppContext,
    ) {
        let composer = cx.new(|cx| {
            Composer::new("Message", cx).menu_chip(ComposerChip::new("model").option("a", "A"))
        });
        composer.update(cx, |composer, cx| {
            composer.open_chip = Some("model".into());
            composer.set_menu_chip(ComposerChip::new("partner").option("none", "None"), cx);
            assert_eq!(composer.open_chip.as_deref(), Some("model"));
            composer.set_menu_chip(ComposerChip::new("model").option("b", "B"), cx);
            assert_eq!(composer.open_chip.as_deref(), Some("model"));
            assert_eq!(composer.chip_values["model"].as_ref(), "b");
            composer.set_menu_chip(ComposerChip::new("model"), cx);
            assert!(composer.open_chip.is_none());
        });
    }

    #[gpui::test]
    fn grouped_options_render_group_headers_and_prefix_chip_label(cx: &mut gpui::TestAppContext) {
        struct Host(Entity<Composer>);
        impl Render for Host {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                div().size_full().child(self.0.clone())
            }
        }
        let (_host, window) = cx.add_window_view(|_, cx| {
            let composer = cx.new(|cx| {
                Composer::new("Message", cx).menu_chip(
                    ComposerChip::new("model")
                        .grouped_option("Zhipu", "glm5", "glm-5.3")
                        .grouped_option("Zhipu", "glm5f", "glm-5.3-flashx")
                        .grouped_option("ChatGPT", "gpt6", "gpt-6-luna")
                        .default_selected("glm5"),
                )
            });
            composer.update(cx, |c, _| {
                c.open_chip = Some("model".into());
            });
            Host(composer)
        });
        window.run_until_parked();

        // Check group headers are rendered
        assert!(
            window
                .debug_bounds("composer-option-group:model:Zhipu")
                .is_some()
        );
        assert!(
            window
                .debug_bounds("composer-option-group:model:ChatGPT")
                .is_some()
        );

        // Check option labels exist
        assert!(window.debug_bounds("composer-option:model:glm5").is_some());
        assert!(window.debug_bounds("composer-option:model:glm5f").is_some());
        assert!(window.debug_bounds("composer-option:model:gpt6").is_some());
    }

    #[gpui::test]
    fn at_panel_closes_with_trigger_and_supports_keyboard_selection_without_submitting(
        cx: &mut gpui::TestAppContext,
    ) {
        cx.update(bind_composer_keys);
        cx.update(super::super::bind_prompt_editor_keys);
        struct Preview(Entity<Composer>);
        impl Render for Preview {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                div()
                    .size_full()
                    .flex()
                    .flex_col()
                    .justify_end()
                    .child(self.0.clone())
            }
        }
        let (preview, window) = cx.add_window_view(|_, cx| {
            Preview(cx.new(|cx| {
                Composer::new("Message", cx)
                    .context_on_at(true)
                    .context_panel(
                        "attach",
                        "Context",
                        [ComposerContextSection::untitled([
                            ComposerContextEntry::new("first", "First"),
                            ComposerContextEntry::new("second", "Second"),
                        ])],
                    )
            }))
        });
        let composer = preview.read_with(window, |p, _| p.0.clone());
        let submitted = std::rc::Rc::new(std::cell::Cell::new(0));
        let count = submitted.clone();
        let _subscription = window.update(|_, cx| {
            cx.subscribe(&composer, move |_, event, _| {
                if matches!(event, ComposerEvent::Submitted(_)) {
                    count.set(count.get() + 1);
                }
            })
        });
        composer.update(window, |c, cx| c.set_value("@", cx));
        window.run_until_parked();
        window.update(|window, cx| window.focus(&composer.read(cx).editor.focus_handle(cx), cx));
        window.simulate_keystrokes("down enter");
        window.run_until_parked();
        composer.read_with(window, |c, cx| {
            assert!(!c.context_open);
            assert!(c.value(cx).contains("@Second"), "{}", c.value(cx));
        });
        assert_eq!(submitted.get(), 0);
        composer.update(window, |c, cx| c.set_value("@", cx));
        window.run_until_parked();
        window.simulate_keystrokes("backspace");
        window.run_until_parked();
        composer.read_with(window, |c, _| assert!(!c.context_open));
        composer.update(window, |c, cx| c.set_value("@no-match", cx));
        window.run_until_parked();
        window.simulate_keystrokes("enter");
        assert_eq!(
            submitted.get(),
            0,
            "empty suggestions must not send a message"
        );
    }

    #[gpui::test]
    fn access_menu_survives_toolbar_refresh_while_hovering_between_options(
        cx: &mut gpui::TestAppContext,
    ) {
        struct Preview(Entity<Composer>);
        impl Render for Preview {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                div()
                    .size_full()
                    .flex()
                    .flex_col()
                    .justify_end()
                    .child(self.0.clone())
            }
        }
        let (preview, window) = cx.add_window_view(|_, cx| {
            Preview(cx.new(|cx| {
                Composer::new("Message", cx)
                    .chip(
                        ComposerChip::new("access")
                            .option("ask", "请求批准")
                            .option("auto", "自动批准")
                            .option("full", "完全访问权限"),
                    )
                    .menu_chip(ComposerChip::new("model").option("a", "A"))
            }))
        });
        let composer = preview.read_with(window, |preview, _| preview.0.clone());
        composer.update(window, |composer, cx| {
            composer.open_chip = Some("access".into());
            cx.notify();
        });
        window.run_until_parked();
        for value in ["ask", "auto", "full", "auto", "ask"] {
            let selector = Box::leak(format!("composer-option:access:{value}").into_boxed_str());
            let row = window.debug_bounds(selector).unwrap();
            window.simulate_mouse_move(row.center(), None, Default::default());
            composer.update(window, |composer, cx| {
                composer.set_menu_chip(ComposerChip::new("model").option("a", "A"), cx);
                composer.set_menu_chip(ComposerChip::new("partner").option("none", "None"), cx);
                assert_eq!(composer.open_chip.as_deref(), Some("access"));
            });
            window.run_until_parked();
            assert!(window.debug_bounds("composer-chip-menu").is_some());
        }
    }

    #[gpui::test]
    fn hovering_between_model_rows_keeps_menu_open(cx: &mut gpui::TestAppContext) {
        let (composer, window) = cx.add_window_view(|_, cx| {
            Composer::new("Message", cx).menu_chip(
                ComposerChip::new("model")
                    .option("a", "A")
                    .option("b", "B")
                    .option("c", "C"),
            )
        });
        composer.update(window, |composer, cx| {
            composer.open_chip = Some("model".into());
            cx.notify();
        });
        for selector in [
            "composer-option:model:a",
            "composer-option:model:b",
            "composer-option:model:c",
            "composer-option:model:b",
            "composer-option:model:a",
        ] {
            let row = window.debug_bounds(selector).unwrap();
            window.simulate_mouse_move(row.center(), None, Default::default());
            window.run_until_parked();
            composer.read_with(window, |composer, _| {
                assert_eq!(composer.open_chip.as_deref(), Some("model"));
            });
            assert!(window.debug_bounds("composer-chip-menu").is_some());
        }
    }

    #[gpui::test]
    fn long_model_labels_stay_inside_the_menu_and_leave_room_for_the_check(
        cx: &mut gpui::TestAppContext,
    ) {
        let (composer, window) = cx.add_window_view(|_, cx| {
            Composer::new("Message", cx).menu_chip(ComposerChip::new("model").option(
                "long",
                "DeepSeek · a-very-long-model-name-that-must-not-overflow-the-menu",
            ))
        });
        composer.update(window, |composer, cx| {
            composer.open_chip = Some("model".into());
            cx.notify();
        });
        let menu = window.debug_bounds("composer-chip-menu").unwrap();
        let label = window.debug_bounds("composer-option-label-0").unwrap();
        let check = window.debug_bounds("composer-option-check-0").unwrap();
        assert!(menu.size.width <= px(360.));
        assert!(label.left() >= menu.left());
        assert!(label.right() < check.left());
        assert!(check.right() < menu.right());
    }

    #[gpui::test]
    fn pasted_images_attach_submit_with_the_prompt_and_clear(cx: &mut gpui::TestAppContext) {
        let composer = cx.new(|cx| Composer::new("Message", cx));
        let editor = composer.read_with(cx, |composer, _| composer.editor.clone());
        let image = PastedImage::new(gpui::ImageFormat::Png, vec![1, 2, 3]);

        // The editor emits ImagePasted when the clipboard holds an image.
        editor.update(cx, |_, cx| {
            cx.emit(PromptEditorEvent::ImagePasted(vec![image]));
        });
        cx.run_until_parked();
        composer.read_with(cx, |composer, cx| {
            assert_eq!(composer.attachments().len(), 1);
            assert!(composer.sendable(cx));
        });

        composer.update(cx, |composer, cx| {
            composer.busy = true;
            composer.submit(cx);
        });
        composer.read_with(cx, |composer, _| {
            assert!(composer.attachments().is_empty());
            assert_eq!(composer.queue_len(), 1);
            let queued = &composer.queue[0];
            assert_eq!(queued.text.as_ref(), "");
            assert_eq!(queued.images.len(), 1);
            assert_eq!(queued.images[0].bytes(), &[1, 2, 3]);
        });
    }

    #[gpui::test]
    fn btw_prefix_and_side_mode_bypass_queue_while_busy(cx: &mut gpui::TestAppContext) {
        let composer = cx.new(|cx| {
            Composer::new("Message", cx)
                .managed_queue(true)
                .side_question(true)
        });
        let side_questions = std::rc::Rc::new(std::cell::RefCell::new(Vec::<String>::new()));
        let captured = side_questions.clone();
        let _sub = cx.update(|cx| {
            cx.subscribe(&composer, move |_, event: &ComposerEvent, _| {
                if let ComposerEvent::SideQuestion(submission) = event {
                    captured.borrow_mut().push(submission.text.to_string());
                }
            })
        });

        composer.update(cx, |composer, cx| {
            composer.set_busy(true, cx);
            composer.set_value("/btw 当前进展如何了", cx);
            composer.submit(cx);
        });
        cx.run_until_parked();
        composer.read_with(cx, |composer, cx| {
            assert_eq!(composer.queue_len(), 0);
            assert_eq!(composer.value(cx), "");
        });
        assert_eq!(side_questions.borrow().as_slice(), &["当前进展如何了"]);

        composer.update(cx, |composer, cx| {
            composer.set_side_mode(true, cx);
            composer.set_value("卡在哪一步了", cx);
            composer.submit(cx);
        });
        cx.run_until_parked();
        composer.read_with(cx, |composer, cx| {
            assert_eq!(composer.queue_len(), 0);
            assert_eq!(composer.value(cx), "");
        });
        assert_eq!(
            side_questions.borrow().as_slice(),
            &["当前进展如何了", "卡在哪一步了"]
        );

        // Disabling side mode restores normal queueing while busy.
        composer.update(cx, |composer, cx| {
            composer.set_side_mode(false, cx);
            composer.set_value("后续任务", cx);
            composer.submit(cx);
        });
        cx.run_until_parked();
        composer.read_with(cx, |composer, _| {
            assert_eq!(composer.queue_len(), 1);
            assert_eq!(composer.queue[0].text.as_ref(), "后续任务");
        });
    }
