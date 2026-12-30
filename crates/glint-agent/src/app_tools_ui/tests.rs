#[cfg(test)]
mod tests {
    use super::super::*;
    use generation::ContentBlock::{Text, Thinking};

    #[test]
    fn group_process_by_todo_groups_steps_and_auto_collapses_completed_stages() {
        let todo_record = |id: &str, todos: serde_json::Value| {
            generation::ContentBlock::ToolResult(tools::ToolRecord {
                call: tools::ToolCall {
                    id: id.into(),
                    name: "todo_write".into(),
                    arguments: serde_json::json!({ "todos": todos }),
                },
                result: "ok".into(),
                success: true,
                elapsed_ms: 10,
                live_output: None,
                nested_tools: Default::default(),
                subagent: None,
                change: None,
            })
        };
        let cmd_record = |id: &str, elapsed_ms: u64| {
            generation::ContentBlock::ToolResult(tools::ToolRecord {
                call: tools::ToolCall {
                    id: id.into(),
                    name: "run_command".into(),
                    arguments: serde_json::json!({ "program": "echo" }),
                },
                result: "ok".into(),
                success: true,
                elapsed_ms,
                live_output: None,
                nested_tools: Default::default(),
                subagent: None,
                change: None,
            })
        };

        // Without todo_write or inherited active todo -> returns None (flat rendering preserved).
        assert!(group_process_by_todo(&[cmd_record("c0", 100)], false, None).is_none());

        // Cross-turn continuation: no todo_write in this turn, but session already has an in_progress todo.
        let continued = group_process_by_todo(
            &[cmd_record("c0", 500), cmd_record("c1", 700)],
            false,
            Some("分段抓包 IM 核心接口"),
        )
        .expect("should inherit session in_progress todo");
        assert_eq!(continued.len(), 1);
        let TodoProcessSegment::Group(cg) = &continued[0] else {
            panic!("expected inherited todo group");
        };
        assert_eq!(cg.title, "分段抓包 IM 核心接口");
        assert_eq!(cg.status, crate::todo::Status::InProgress);
        assert_eq!(cg.tool_count, 2);
        assert_eq!(cg.elapsed_ms, 1200);
        assert!(cg.active);

        let blocks = vec![
            Thinking("初始探索".into()),
            todo_record(
                "t1",
                serde_json::json!([
                    {"content": "抓取建群接口", "status": "in_progress"},
                    {"content": "排查加人接口", "status": "pending"}
                ]),
            ),
            cmd_record("c1", 1200),
            cmd_record("c2", 800),
            todo_record(
                "t2",
                serde_json::json!([
                    {"content": "抓取建群接口", "status": "completed"},
                    {"content": "排查加人接口", "status": "in_progress"}
                ]),
            ),
            cmd_record("c3", 500),
        ];

        // While running: stage 1 is Completed (collapsed), stage 2 is InProgress (expanded).
        let live = group_process_by_todo(&blocks, false, None).expect("should group by todo");
        assert_eq!(live.len(), 3);
        assert_eq!(live[0], TodoProcessSegment::Ungrouped(vec![0]));
        let TodoProcessSegment::Group(g1) = &live[1] else {
            panic!("expected stage 1 group");
        };
        assert_eq!(g1.title, "抓取建群接口");
        assert_eq!(g1.status, crate::todo::Status::Completed);
        assert_eq!(g1.tool_count, 2);
        assert_eq!(g1.elapsed_ms, 2000);
        assert!(!g1.active);

        let TodoProcessSegment::Group(g2) = &live[2] else {
            panic!("expected stage 2 group");
        };
        assert_eq!(g2.title, "排查加人接口");
        assert_eq!(g2.status, crate::todo::Status::InProgress);
        assert_eq!(g2.tool_count, 1);
        assert!(g2.active);

        // Once turn completes: all stages collapse by default.
        let done = group_process_by_todo(&blocks, true, None).expect("should group completed turn");
        let TodoProcessSegment::Group(g2_done) = &done[2] else {
            panic!("expected stage 2 group");
        };
        assert!(!g2_done.active);
    }

    #[gpui::test]
    fn thinking_toggle_survives_a_stream_update_during_click(cx: &mut gpui::TestAppContext) {
        struct Preview {
            host: Entity<AgentWorkspace>,
            blocks: Vec<generation::ContentBlock>,
        }
        impl Render for Preview {
            fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
                div().w(px(800.)).child(self.host.update(cx, |host, cx| {
                    host.response_view(
                        "stream-click",
                        &self.blocks,
                        None,
                        &Default::default(),
                        false,
                        cx,
                    )
                }))
            }
        }
        let directory = tempfile::tempdir().unwrap();
        std::fs::write(
            directory.path().join("providers.json"),
            r#"{"providers":[],"active":null,"active_model":""}"#,
        )
        .unwrap();
        let (preview, window) = cx.add_window_view(|_, cx| Preview {
            host: cx
                .new(|cx| AgentWorkspace::with_path(directory.path().join("sessions.json"), cx)),
            blocks: vec![Thinking("检查文件".into())],
        });
        window.run_until_parked();
        let host = preview.read_with(window, |view, _| view.host.clone());
        let panel = host.read_with(window, |host, _| {
            host.tool_panels.borrow()["stream-click:0:thinking"]
                .panel
                .clone()
        });
        panel.read_with(window, |panel, _| {
            assert!(panel.is_expanded(), "the latest action starts expanded")
        });
        panel.update(window, |panel, cx| panel.set_expanded(true, cx));
        window.run_until_parked();
        let position = window.debug_bounds("streaming-summary").unwrap().center();
        window.simulate_mouse_down(position, gpui::MouseButton::Left, Default::default());
        preview.update(window, |view, cx| {
            view.blocks[0] = Thinking("继续检查文件".into());
            cx.notify();
        });
        window.run_until_parked();
        window.simulate_mouse_up(position, gpui::MouseButton::Left, Default::default());
        window.run_until_parked();
        panel.read_with(window, |panel, _| {
            assert!(
                !panel.is_expanded(),
                "streaming must preserve the pending click"
            )
        });
        preview.update(window, |view, cx| {
            view.blocks[0] = Thinking("继续检查文件，保留手动折叠".into());
            cx.notify();
        });
        window.run_until_parked();
        panel.read_with(window, |panel, _| assert!(!panel.is_expanded()));
        let call = tools::ToolCall {
            id: "next-command".into(),
            name: "run_command".into(),
            arguments: serde_json::json!({"program":"cargo","args":["check"]}),
        };
        preview.update(window, |view, cx| {
            view.blocks
                .push(generation::ContentBlock::ToolCall(call.clone()));
            cx.notify();
        });
        window.run_until_parked();
        let command = host.read_with(window, |host, _| {
            host.tool_panels.borrow()["stream-click:tool:next-command"]
                .panel
                .clone()
        });
        command.read_with(window, |panel, _| assert!(panel.is_expanded()));
        preview.update(window, |view, cx| {
            view.blocks
                .push(generation::ContentBlock::ToolResult(tools::rejected(
                    call,
                    "finished".into(),
                )));
            cx.notify();
        });
        window.run_until_parked();
        command.read_with(window, |panel, _| {
            assert!(
                panel.is_expanded(),
                "keep the result visible until the next action"
            )
        });
        preview.update(window, |view, cx| {
            view.blocks.push(Thinking("检查结果".into()));
            cx.notify();
        });
        window.run_until_parked();
        command.read_with(window, |panel, _| assert!(!panel.is_expanded()));
        host.read_with(window, |host, cx| {
            assert!(
                host.tool_panels.borrow()["stream-click:3:thinking"]
                    .panel
                    .read(cx)
                    .is_expanded()
            )
        });
    }

    #[gpui::test]
    fn streaming_thinking_body_follows_its_newest_line(cx: &mut gpui::TestAppContext) {
        struct Preview {
            host: Entity<AgentWorkspace>,
            blocks: Vec<generation::ContentBlock>,
        }
        impl Render for Preview {
            fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
                div().w(px(800.)).child(self.host.update(cx, |host, cx| {
                    host.response_view(
                        "stream-follow",
                        &self.blocks,
                        None,
                        &Default::default(),
                        false,
                        cx,
                    )
                }))
            }
        }
        let directory = tempfile::tempdir().unwrap();
        std::fs::write(
            directory.path().join("providers.json"),
            r#"{"providers":[],"active":null,"active_model":""}"#,
        )
        .unwrap();
        let reasoning = |count: usize| {
            (0..count)
                .map(|index| format!("第 {index} 步：核对文件与依赖"))
                .collect::<Vec<_>>()
                .join("\n\n")
        };
        let (preview, window) = cx.add_window_view(|_, cx| Preview {
            host: cx
                .new(|cx| AgentWorkspace::with_path(directory.path().join("sessions.json"), cx)),
            blocks: vec![Thinking(reasoning(4))],
        });
        window.simulate_resize(gpui::size(px(900.), px(600.)));
        window.run_until_parked();
        for count in [16, 32, 48] {
            preview.update(window, |view, cx| {
                view.blocks = vec![Thinking(reasoning(count))];
                cx.notify();
            });
            window.run_until_parked();
            let editor = preview.read_with(window, |view, cx| {
                view.host.read(cx).markdown_views.borrow()["stream-follow:0:thinking"]
                    .editor
                    .clone()
            });
            editor.read_with(window, |editor, _| {
                let scroll = editor.preview_scroll();
                assert!(
                    scroll.max_offset().y > px(0.),
                    "the thinking body must have its own scroll range"
                );
                assert!(
                    scroll.max_offset().y + scroll.offset().y <= px(2.),
                    "the newest reasoning line must stay visible"
                );
            });
        }
    }

    #[gpui::test]
    fn command_output_scrolls_before_the_outer_conversation(cx: &mut gpui::TestAppContext) {
        struct Preview {
            host: Entity<AgentWorkspace>,
            panel: Entity<gpui_glint::components::CollapsePanel>,
            outer: ScrollHandle,
        }
        impl Render for Preview {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                div()
                    .id("command-scroll-outer")
                    .h(px(400.))
                    .w(px(600.))
                    .overflow_y_scroll()
                    .track_scroll(&self.outer)
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .child(div().h(px(300.)).flex_shrink_0())
                            .child(self.panel.clone())
                            .child(div().h(px(500.)).flex_shrink_0()),
                    )
            }
        }
        let directory = tempfile::tempdir().unwrap();
        std::fs::write(
            directory.path().join("providers.json"),
            r#"{"providers":[],"active":null,"active_model":""}"#,
        )
        .unwrap();
        let (preview, window) = cx.add_window_view(|_, cx| {
            let host =
                cx.new(|cx| AgentWorkspace::with_path(directory.path().join("sessions.json"), cx));
            let record = tools::rejected(
                tools::ToolCall {
                    id: "scroll".into(),
                    name: "run_command".into(),
                    arguments: serde_json::json!({"program":"cargo"}),
                },
                "\x1b[32mChecking crate\x1b[0m\n".repeat(100),
            );
            let panel = host.update(cx, |host, cx| host.tool_panel("scroll", &record, cx));
            panel.update(cx, |panel, cx| panel.set_expanded(true, cx));
            Preview {
                host,
                panel,
                outer: ScrollHandle::new(),
            }
        });
        preview.update(window, |view, cx| {
            view.outer.set_offset(point(px(0.), px(-250.)));
            cx.notify();
        });
        window.run_until_parked();
        let (outer, inner) = preview.read_with(window, |view, cx| {
            (
                view.outer.clone(),
                view.host.read(cx).tool_panels.borrow()["scroll:tool:scroll"]
                    .output_scroll
                    .clone(),
            )
        });
        let bounds = window.debug_bounds("tool-output").unwrap();
        assert!(bounds.size.height <= px(320.));
        let position = point(bounds.left() + px(10.), bounds.top() + px(10.));
        let before = outer.offset().y;
        window.simulate_event(gpui::ScrollWheelEvent {
            position,
            delta: gpui::ScrollDelta::Pixels(point(px(0.), px(-80.))),
            ..Default::default()
        });
        window.run_until_parked();
        assert!(inner.offset().y < px(0.));
        assert_eq!(
            outer.offset().y,
            before,
            "one wheel event must move only the output"
        );
        preview.update(window, |_, cx| {
            inner.scroll_to_bottom();
            cx.notify();
        });
        window.run_until_parked();
        window.simulate_event(gpui::ScrollWheelEvent {
            position,
            delta: gpui::ScrollDelta::Pixels(point(px(0.), px(-80.))),
            ..Default::default()
        });
        window.run_until_parked();
        assert!(
            outer.offset().y < before,
            "at the output boundary the conversation can take over"
        );
    }

    #[gpui::test]
    fn dragging_command_output_scrollbar_scrolls_without_moving_outer_conversation(
        cx: &mut gpui::TestAppContext,
    ) {
        struct Preview {
            host: Entity<AgentWorkspace>,
            panel: Entity<gpui_glint::components::CollapsePanel>,
            outer: ScrollHandle,
        }
        impl Render for Preview {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                div()
                    .id("command-scrollbar-outer")
                    .h(px(400.))
                    .w(px(600.))
                    .overflow_y_scroll()
                    .track_scroll(&self.outer)
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .child(div().h(px(300.)).flex_shrink_0())
                            .child(self.panel.clone())
                            .child(div().h(px(500.)).flex_shrink_0()),
                    )
            }
        }
        let directory = tempfile::tempdir().unwrap();
        std::fs::write(
            directory.path().join("providers.json"),
            r#"{"providers":[],"active":null,"active_model":""}"#,
        )
        .unwrap();
        let (preview, window) = cx.add_window_view(|_, cx| {
            let host =
                cx.new(|cx| AgentWorkspace::with_path(directory.path().join("sessions.json"), cx));
            let record = tools::rejected(
                tools::ToolCall {
                    id: "scrollbar".into(),
                    name: "run_command".into(),
                    arguments: serde_json::json!({"program":"cargo"}),
                },
                "\x1b[32mChecking crate\x1b[0m\n".repeat(100),
            );
            let panel = host.update(cx, |host, cx| host.tool_panel("scrollbar", &record, cx));
            panel.update(cx, |panel, cx| panel.set_expanded(true, cx));
            Preview {
                host,
                panel,
                outer: ScrollHandle::new(),
            }
        });
        preview.update(window, |view, cx| {
            view.outer.set_offset(point(px(0.), px(-250.)));
            cx.notify();
        });
        window.run_until_parked();
        let (outer, inner) = preview.read_with(window, |view, cx| {
            (
                view.outer.clone(),
                view.host.read(cx).tool_panels.borrow()["scrollbar:tool:scrollbar"]
                    .output_scroll
                    .clone(),
            )
        });
        let rail = window
            .debug_bounds("tool-output-scrollbar")
            .expect("command output scrollbar rail");
        let before_outer = outer.offset().y;
        assert_eq!(inner.offset().y, px(0.));
        let start = point(rail.center().x, rail.top() + px(12.));
        let end = point(rail.center().x, rail.bottom() - px(12.));
        window.simulate_mouse_down(start, gpui::MouseButton::Left, Default::default());
        window.simulate_mouse_move(end, Some(gpui::MouseButton::Left), Default::default());
        window.simulate_mouse_up(end, gpui::MouseButton::Left, Default::default());
        window.run_until_parked();
        assert!(
            inner.offset().y < px(0.),
            "dragging the scrollbar must scroll the command output: {:?}",
            inner.offset()
        );
        assert_eq!(
            outer.offset().y,
            before_outer,
            "dragging the command output scrollbar must not scroll the outer conversation"
        );
    }

    #[gpui::test]
    fn long_questions_scroll_without_displacing_the_composer(cx: &mut gpui::TestAppContext) {
        struct Preview {
            host: Entity<AgentWorkspace>,
            _subscription: Subscription,
        }
        impl Render for Preview {
            fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
                self.host.update(cx, |host, cx| host.content(cx))
            }
        }
        cx.executor().allow_parking();
        cx.update(crate::initialize);
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("providers.json"),
            r#"{"providers":[],"active":null,"active_model":""}"#,
        )
        .unwrap();
        let (respond, mut response) = tokio::sync::oneshot::channel();
        let id = Uuid::new_v4();
        let submit_selector: &'static str =
            Box::leak(format!("question-submit-{id}").into_boxed_str());
        let (preview, window) = cx.add_window_view(|_, cx| {
            let host = cx.new(|cx| AgentWorkspace::with_path(dir.path().join("sessions.json"), cx));
            host.update(cx, |host, cx| {
                host.history
                    .active_mut()
                    .push(Role::User, "请选择目标文件".into());
                let session = host.history.active;
                let input = cx.new(|cx| TextEntry::new(cx, "输入回答…", "自定义目标"));
                host.run_mut(session).questions.push(Question {
                    request: crate::ask_question::Request {
                        id,
                        agent_id: None,
                        question: "具体要覆盖哪个文件？".repeat(20),
                        options: (0..6)
                            .map(|index| {
                                format!(
                                    "{index}：覆盖 xidl/apis/spec/open/im/api_chat_control.xidl {}",
                                    "请确认目标文件及写入范围。".repeat(12)
                                )
                            })
                            .collect(),
                        respond,
                    },
                    input,
                });
            });
            let subscription = cx.observe(&host, |_, _, cx| cx.notify());
            Preview {
                host,
                _subscription: subscription,
            }
        });
        let host = preview.read_with(window, |preview, _| preview.host.clone());
        for (width, height) in [(520., 420.), (1440., 900.), (900., 480.)] {
            window.simulate_resize(size(px(width), px(height)));
            preview.update(window, |_, cx| cx.notify());
            window.run_until_parked();
            host.update(window, |host, cx| {
                host.layout.scroll.scroll_to_bottom();
                cx.notify();
            });
            preview.update(window, |_, cx| cx.notify());
            window.run_until_parked();
            let composer = window.debug_bounds("agent-composer-panel").unwrap();
            let conversation = window.debug_bounds("agent-chat-conversation").unwrap();
            let submit = window.debug_bounds(submit_selector).unwrap();
            assert!(composer.top() >= px(0.) && composer.bottom() <= px(height));
            assert!(composer.size.height > px(60.));
            assert!(conversation.size.height > px(0.) && conversation.bottom() <= composer.top());
            assert!(
                submit.top() >= conversation.top() && submit.bottom() <= conversation.bottom(),
                "{width}x{height}: submit={submit:?}, conversation={conversation:?}, composer={composer:?}"
            );
        }
        let submit = window.debug_bounds(submit_selector).unwrap();
        window.simulate_click(submit.center(), Default::default());
        assert_eq!(response.try_recv().unwrap(), Some("自定义目标".into()));
    }

    #[gpui::test]
    fn question_answers_are_scoped_and_preserve_other_pending_questions(
        cx: &mut gpui::TestAppContext,
    ) {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("providers.json"),
            r#"{"providers":[],"active":null,"active_model":""}"#,
        )
        .unwrap();
        let host = cx.new(|cx| AgentWorkspace::with_path(dir.path().join("sessions.json"), cx));
        let (respond, mut response) = tokio::sync::oneshot::channel();
        let (other, mut other_response) = tokio::sync::oneshot::channel();
        host.update(cx, |host, cx| {
            let session = host.history.active;
            let id = Uuid::new_v4();
            for (question_id, sender) in [(id, respond), (Uuid::new_v4(), other)] {
                let input = cx.new(|cx| TextEntry::new(cx, "回答", ""));
                host.run_mut(session).questions.push(Question {
                    request: crate::ask_question::Request {
                        id: question_id,
                        agent_id: None,
                        question: "问题".into(),
                        options: vec![],
                        respond: sender,
                    },
                    input,
                });
            }
            host.answer_question(Uuid::new_v4(), id, Some("错误会话".into()), cx);
            assert!(response.try_recv().is_err());
            host.answer_question(session, id, Some("用户回答".into()), cx);
            assert_eq!(response.try_recv().unwrap(), Some("用户回答".into()));
            assert_eq!(host.run(session).questions.len(), 1);
            assert!(other_response.try_recv().is_err());
            let remaining = host.run(session).questions[0].request.id;
            host.answer_question(session, remaining, None, cx);
            assert_eq!(other_response.try_recv().unwrap(), None);
        });
    }

    #[gpui::test]
    fn running_command_stop_button_does_not_toggle_tool_details(cx: &mut gpui::TestAppContext) {
        struct Preview {
            _host: Entity<AgentWorkspace>,
            panel: Entity<gpui_glint::components::CollapsePanel>,
        }
        impl Render for Preview {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                div().w(px(600.)).child(self.panel.clone())
            }
        }
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("providers.json"),
            r#"{"providers":[],"active":null,"active_model":""}"#,
        )
        .unwrap();
        let (preview, window) = cx.add_window_view(|_, cx| {
            let host = cx.new(|cx| AgentWorkspace::with_path(dir.path().join("sessions.json"), cx));
            let record = tools::rejected(
                tools::ToolCall {
                    id: "stop-test".into(),
                    name: "run_command".into(),
                    arguments: serde_json::json!({"program":"rg","args":["search"]}),
                },
                "执行中…".into(),
            );
            let panel = host.update(cx, |host, cx| host.tool_panel("stop-test", &record, cx));
            Preview { _host: host, panel }
        });
        let button = window
            .debug_bounds("stop-running-command")
            .expect("active command stop button");
        window.simulate_click(button.center(), Default::default());
        preview.read_with(window, |preview, cx| {
            assert!(!preview.panel.read(cx).is_expanded())
        });
    }

    #[gpui::test]
    fn orchestration_output_scroll_chains_at_its_boundary(cx: &mut gpui::TestAppContext) {
        struct Nested {
            outer: ScrollHandle,
            inner: ScrollHandle,
        }
        impl Render for Nested {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                let cards = (0..12)
                    .map(|i| (Some(format!("section {i}")), None, 50.))
                    .collect::<Vec<_>>();
                div()
                    .id("outer-output")
                    .h(px(400.))
                    .w(px(400.))
                    .track_scroll(&self.outer)
                    .overflow_y_scroll()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .child(div().h(px(300.)).flex_shrink_0())
                            .child(code_mode_result_view(
                                &cards,
                                ThemePreset::default(),
                                &self.inner,
                            ))
                            .child(div().h(px(500.)).flex_shrink_0()),
                    )
            }
        }
        let (host, window) = cx.add_window_view(|_, _| Nested {
            outer: ScrollHandle::new(),
            inner: ScrollHandle::new(),
        });
        host.update(window, |host, cx| {
            host.outer.set_offset(point(px(0.), px(-250.)));
            cx.notify();
        });
        window.run_until_parked();
        let bounds = window.debug_bounds("code-mode-result").unwrap();
        let position = point(bounds.left() + px(8.), bounds.top() + px(8.));
        let initial = host.read_with(window, |host, _| host.outer.offset().y);
        window.simulate_event(gpui::ScrollWheelEvent {
            position,
            delta: gpui::ScrollDelta::Pixels(point(px(0.), px(-80.))),
            ..Default::default()
        });
        window.run_until_parked();
        host.read_with(window, |host, _| {
            assert!(host.inner.offset().y < px(0.));
            assert_eq!(host.outer.offset().y, initial);
        });
        host.update(window, |host, cx| {
            host.inner.scroll_to_bottom();
            cx.notify();
        });
        window.run_until_parked();
        window.simulate_event(gpui::ScrollWheelEvent {
            position,
            delta: gpui::ScrollDelta::Pixels(point(px(0.), px(-80.))),
            ..Default::default()
        });
        window.run_until_parked();
        assert!(
            host.read_with(window, |host, _| host.outer.offset().y) < initial,
            "exhausted output must release the outer conversation"
        );
    }

    #[gpui::test]
    fn tool_file_name_opens_preview_without_toggling_panel(cx: &mut gpui::TestAppContext) {
        struct Root {
            host: Entity<AgentWorkspace>,
            panel: Entity<gpui_glint::components::CollapsePanel>,
        }
        impl Render for Root {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                div().size_full().child(self.panel.clone())
            }
        }
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("providers.json"),
            r#"{"providers":[],"active":null,"active_model":""}"#,
        )
        .unwrap();
        let path = dir.path().join("test.md");
        std::fs::write(&path, "# Preview").unwrap();
        let record: tools::ToolRecord = serde_json::from_value(serde_json::json!({
            "call": {"id":"preview", "name":"write_file", "arguments":{"path":"test.md"}},
            "result":"written", "success":true, "elapsed_ms":10,
            "change": {"id":uuid::Uuid::new_v4(), "path":path, "label":"test.md", "before":"", "after":"# Preview", "added":1, "removed":0}
        })).unwrap();
        let (root, window) = cx.add_window_view(|_, cx| {
            let host = cx.new(|cx| {
                let mut host = AgentWorkspace::with_path(dir.path().join("sessions.json"), cx);
                host.history.active_mut().project = Some(dir.path().to_path_buf());
                host
            });
            let panel = host.update(cx, |host, cx| host.tool_panel("test", &record, cx));
            Root { host, panel }
        });
        window.run_until_parked();
        let link = window.debug_bounds("tool-file-preview-link").unwrap();
        window.simulate_click(link.center(), Default::default());
        window.run_until_parked();
        root.read_with(window, |root, cx| {
            assert!(!root.panel.read(cx).is_expanded());
            assert!(!root.panel.read(cx).is_expandable());
            assert!(root.host.read(cx).file_preview.open);
            assert!(!root.host.read(cx).edits_ui.open);
        });

        let diff_link = window.debug_bounds("tool-file-diff-link").unwrap();
        window.simulate_click(diff_link.center(), Default::default());
        window.run_until_parked();
        root.read_with(window, |root, cx| {
            assert!(!root.panel.read(cx).is_expanded());
            assert!(!root.host.read(cx).file_preview.open);
            assert!(root.host.read(cx).edits_ui.open);
            assert_eq!(
                root.host.read(cx).edits_ui.selected.as_deref(),
                Some(path.as_path())
            );
        });
    }

    #[gpui::test]
    fn read_file_tool_panel_opens_preview_at_line_anchor(cx: &mut gpui::TestAppContext) {
        struct Root {
            host: Entity<AgentWorkspace>,
            panel: Entity<gpui_glint::components::CollapsePanel>,
        }
        impl Render for Root {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                div().size_full().child(self.panel.clone())
            }
        }
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("providers.json"),
            r#"{"providers":[],"active":null,"active_model":""}"#,
        )
        .unwrap();
        let path = dir.path().join("test.rs");
        std::fs::write(&path, "line1\nline2\nline3\n").unwrap();
        let record: tools::ToolRecord = serde_json::from_value(serde_json::json!({
            "call": {"id":"read1", "name":"read_file", "arguments":{"path":"test.rs","start_line":2,"lines":2}},
            "result": serde_json::json!({"start_line":2,"content":"2: line2\n3: line3","total_lines":3}).to_string(),
            "success":true, "elapsed_ms":10,
        })).unwrap();
        let (root, window) = cx.add_window_view(|_, cx| {
            let host = cx.new(|cx| {
                let mut host = AgentWorkspace::with_path(dir.path().join("sessions.json"), cx);
                host.history.active_mut().project = Some(dir.path().to_path_buf());
                host
            });
            let panel = host.update(cx, |host, cx| host.tool_panel("test", &record, cx));
            Root { host, panel }
        });
        window.run_until_parked();
        root.read_with(window, |root, cx| {
            assert!(!root.panel.read(cx).is_expandable());
            assert!(!root.panel.read(cx).is_expanded());
        });
        let link = window.debug_bounds("tool-file-read-link").unwrap();
        window.simulate_click(link.center(), Default::default());
        window.run_until_parked();
        root.read_with(window, |root, cx| {
            assert!(root.host.read(cx).file_preview.open);
            let target = root.host.read(cx).file_preview.target.as_ref().unwrap();
            assert_eq!(target.line, Some(2));
        });
    }

    #[test]
    fn orchestration_outputs_decode_string_values_without_corrupting_literal_escapes() {
        let raw = serde_json::json!({"status":"completed","value":{
            "library":"170 GB\t/Library\n60 GB\t/Library/Containers",
            "literal":r"keep\nunchanged",
            "nested":{"count":2},
        }})
        .to_string();
        let sections = code_mode_output_sections(&raw);
        let library = sections
            .iter()
            .find(|(key, _, _)| key.as_deref() == Some("library"))
            .unwrap();
        assert_eq!(library.1, "170 GB\t/Library\n60 GB\t/Library/Containers");
        assert_eq!(library.2, "text");
        assert!(
            sections
                .iter()
                .any(|(key, text, _)| key.as_deref() == Some("literal")
                    && text == r"keep\nunchanged")
        );
        let nested = sections
            .iter()
            .find(|(key, _, _)| key.as_deref() == Some("nested"))
            .unwrap();
        assert_eq!(nested.2, "json");
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&nested.1).unwrap(),
            serde_json::json!({"count":2})
        );
        for value in [
            serde_json::json!(null),
            serde_json::json!([]),
            serde_json::json!({}),
            serde_json::json!(42),
        ] {
            let sections = code_mode_output_sections(
                &serde_json::json!({"status":"completed","value":value}).to_string(),
            );
            assert_eq!(
                serde_json::from_str::<serde_json::Value>(&sections[0].1).unwrap(),
                value
            );
        }
        assert_eq!(code_mode_output_sections("执行中…")[0].1, "执行中…");
        assert_eq!(
            code_mode_output_sections(r#"{"status":"failed","error":"失败原因"}"#)[0].1,
            "失败原因"
        );
    }

    #[gpui::test]
    fn expanded_memory_search_keeps_waiting_below_the_live_response(cx: &mut gpui::TestAppContext) {
        let directory = tempfile::tempdir().unwrap();
        std::fs::write(
            directory.path().join("providers.json"),
            r#"{"providers":[],"active":null,"active_model":""}"#,
        )
        .unwrap();
        let (host, window) = cx.add_window_view(|_, cx| {
            let mut host = AgentWorkspace::with_path(directory.path().join("sessions.json"), cx);
            host.history
                .active_mut()
                .push(Role::User, "查询记录".into());
            let mut memory = tools::rejected(
                tools::ToolCall {
                    id: "memory-overlap".into(),
                    name: "memory_search".into(),
                    arguments: serde_json::json!({"query": "查询记录"}),
                },
                serde_json::json!({"matches": vec!["很长的记忆结果。".repeat(30); 20]}).to_string(),
            );
            memory.success = true;
            host.run_mut(host.history.active).transcript =
                vec![generation::ContentBlock::ToolResult(memory)];
            host.run_mut(host.history.active)
                .transcript
                .extend((0..6).map(|_| Thinking("继续查询".into())));
            host.run_mut(host.history.active).pending = Some((
                host.history.active,
                cx.spawn(async move |_, _| std::future::pending::<()>().await),
            ));
            host
        });
        window.simulate_resize(size(px(1200.), px(700.)));
        window.run_until_parked();
        let panel = host.read_with(window, |host, _| {
            host.tool_panels
                .borrow()
                .iter()
                .find(|(key, _)| key.ends_with(":tool:memory-overlap"))
                .unwrap()
                .1
                .panel
                .clone()
        });
        let before = window.debug_bounds("live-response").unwrap();
        panel.update(window, |panel, cx| panel.set_expanded(true, cx));
        window.run_until_parked();
        let live = window.debug_bounds("live-response").unwrap();
        assert!(window.debug_bounds("waiting-for-model").is_none());
        assert!(
            live.size.height >= before.size.height,
            "{live:?} should grow or hold height after expansion: {before:?}"
        );
    }

    #[gpui::test]
    fn expanded_skill_read_keeps_waiting_below_the_live_response(cx: &mut gpui::TestAppContext) {
        let directory = tempfile::tempdir().unwrap();
        std::fs::write(
            directory.path().join("providers.json"),
            r#"{"providers":[],"active":null,"active_model":""}"#,
        )
        .unwrap();
        let (host, window) = cx.add_window_view(|_, cx| {
            let mut host = AgentWorkspace::with_path(directory.path().join("sessions.json"), cx);
            host.history
                .active_mut()
                .push(Role::User, "用 ego-browser 查页面".into());
            let guide = "1: ---\n2: name: ego-browser\n3: description: browse pages\n".repeat(160);
            let mut skill = tools::rejected(
                tools::ToolCall {
                    id: "skill-overlap".into(),
                    name: "skill_read".into(),
                    arguments: serde_json::json!({"name": "ego-browser"}),
                },
                serde_json::json!({"name": "ego-browser", "content": guide}).to_string(),
            );
            skill.success = true;
            let mut command = tools::rejected(
                tools::ToolCall {
                    id: "skill-overlap-command".into(),
                    name: "run_command".into(),
                    arguments: serde_json::json!({"program": "ego-browser", "args": ["skill"]}),
                },
                "usage guide output".into(),
            );
            command.success = true;
            host.run_mut(host.history.active).transcript =
                vec![generation::ContentBlock::ToolResult(skill)];
            host.run_mut(host.history.active)
                .transcript
                .push(generation::ContentBlock::Thinking("继续读取".into()));
            host.run_mut(host.history.active)
                .transcript
                .push(generation::ContentBlock::ToolResult(command));
            host.run_mut(host.history.active).pending = Some((
                host.history.active,
                cx.spawn(async move |_, _| std::future::pending::<()>().await),
            ));
            host
        });
        window.simulate_resize(size(px(1200.), px(700.)));
        window.run_until_parked();
        let panel = host.read_with(window, |host, _| {
            host.tool_panels
                .borrow()
                .iter()
                .find(|(key, _)| key.ends_with(":tool:skill-overlap"))
                .expect("skill panel")
                .1
                .panel
                .clone()
        });
        panel.update(window, |panel, cx| panel.set_expanded(true, cx));
        window.run_until_parked();
        if host.read_with(window, |host, _| host.layout.scroll.offset().y) != px(0.) {
            host.update(window, |host, cx| {
                host.layout.scroll.scroll_to_bottom();
                cx.notify();
            });
            window.run_until_parked();
        }
        let live = window.debug_bounds("live-response").unwrap();
        let output = window.debug_bounds("tool-output").unwrap();
        assert!(
            output.size.height <= px(320.),
            "expanded tool output must clamp to its scroll viewport: {output:?}"
        );
        assert!(
            output.bottom() <= live.bottom() + px(1.),
            "expanded tool output escapes the live response: {output:?}, {live:?}"
        );
        // A running command row that settles while the skill panel stays expanded
        // must still remain inside live-response.
        host.update(window, |host, cx| {
            let run = host.run_mut(host.history.active);
            if let Some(generation::ContentBlock::ToolResult(r)) = run
                .transcript
                .iter_mut()
                .find(|block| matches!(block, generation::ContentBlock::ToolResult(r) if r.call.id == "skill-overlap-command"))
            {
                r.result = "exit: 0".into();
                r.success = true;
                r.elapsed_ms = 600;
            }
            cx.notify();
        });
        window.run_until_parked();
        host.update(window, |host, cx| {
            host.layout.scroll.scroll_to_bottom();
            cx.notify();
        });
        window.run_until_parked();
        let live = window.debug_bounds("live-response").unwrap();
        assert!(live.size.height > px(0.));
    }

    #[gpui::test]
    fn clicking_a_message_image_opens_the_viewer_and_escape_closes_it(
        cx: &mut gpui::TestAppContext,
    ) {
        use base64::Engine as _;
        let directory = tempfile::tempdir().unwrap();
        std::fs::write(
            directory.path().join("providers.json"),
            r#"{"providers":[],"active":null,"active_model":""}"#,
        )
        .unwrap();
        // 300x200: the 160x120 thumbnail crops it, the viewer must not.
        let mut png = Vec::new();
        image::RgbaImage::from_pixel(300, 200, image::Rgba([40, 90, 160, 255]))
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        let data: std::sync::Arc<str> = base64::engine::general_purpose::STANDARD
            .encode(&png)
            .into();
        let (host, window) = cx.add_window_view(|_, cx| {
            let mut host = AgentWorkspace::with_path(directory.path().join("sessions.json"), cx);
            host.history.active_mut().push_message(
                Role::User,
                "看看这张图".into(),
                vec![crate::model::MessageImage {
                    media_type: "image/png".into(),
                    data,
                    file: None,
                }],
            );
            host
        });
        window.simulate_resize(size(px(1000.), px(760.)));
        window.run_until_parked();
        assert!(
            window.debug_bounds("agent-image-lightbox").is_none(),
            "the viewer must stay closed until the image is clicked"
        );
        let thumbnail = window
            .debug_bounds("message-image:0:0")
            .expect("message image thumbnail");
        window.simulate_click(thumbnail.center(), Default::default());
        window.run_until_parked();
        let viewer = window
            .debug_bounds("agent-image-lightbox")
            .expect("image viewer after click");
        assert!(
            viewer.size.width >= px(990.) && viewer.size.height >= px(750.),
            "the viewer must cover the window: {viewer:?}"
        );
        assert!(host.read_with(window, |host, cx| host.image_preview.read(cx).is_open()));
        // The source is 300x200; the viewer must show it whole (the 160x120
        // thumbnail crops it), hence both sides grow and the 3:2 ratio holds.
        let shown = window
            .debug_bounds("agent-image-viewer")
            .expect("viewer image bounds");
        assert!(
            shown.size.width > px(280.) && shown.size.height > px(180.),
            "the viewer must enlarge the image: {shown:?}"
        );
        let ratio = f32::from(shown.size.width) / f32::from(shown.size.height);
        assert!(
            (ratio - 1.5).abs() < 0.05,
            "the viewer must preserve the aspect ratio: {shown:?}"
        );
        window.simulate_keystrokes("escape");
        window.run_until_parked();
        assert!(
            window.debug_bounds("agent-image-lightbox").is_none(),
            "Escape must close the viewer"
        );
        assert!(host.read_with(window, |host, cx| !host.image_preview.read(cx).is_open()));
        // Reopening and clicking the scrim also dismisses it.
        window.simulate_click(thumbnail.center(), Default::default());
        window.run_until_parked();
        assert!(window.debug_bounds("agent-image-lightbox").is_some());
        window.simulate_click(point(px(8.), px(8.)), Default::default());
        window.run_until_parked();
        assert!(
            window.debug_bounds("agent-image-lightbox").is_none(),
            "clicking the scrim must close the viewer"
        );
    }

    #[gpui::test]
    fn user_rich_markdown_bubble_does_not_collapse_and_broken_image_shows_card(
        cx: &mut gpui::TestAppContext,
    ) {
        let directory = tempfile::tempdir().unwrap();
        std::fs::write(
            directory.path().join("providers.json"),
            r#"{"providers":[],"active":null,"active_model":""}"#,
        )
        .unwrap();
        let (host, window) = cx.add_window_view(|_, cx| {
            let mut host = AgentWorkspace::with_path(directory.path().join("sessions.json"), cx);
            host.history.active_mut().push_message(
                Role::User,
                "请看这段 `example` 说明文字\n第二行内容".into(),
                vec![crate::model::MessageImage {
                    media_type: "image/png".into(),
                    data: "not-valid-base64!".into(),
                    file: None,
                }],
            );
            host
        });
        let _ = &host;
        window.simulate_resize(size(px(1000.), px(760.)));
        window.run_until_parked();
        let image_card = window
            .debug_bounds("message-image:0:0")
            .expect("broken image must still render a fallback card");
        assert!(image_card.size.width >= px(150.));
        assert!(image_card.size.height >= px(110.));
        let bubble = window
            .debug_bounds("user-message-bubble:0")
            .expect("user message bubble");
        assert!(
            bubble.size.width > px(100.),
            "rich markdown bubble must not collapse to an empty pill: {bubble:?}"
        );
    }

    #[gpui::test]
    fn expanded_orchestration_stays_above_waiting_indicator(cx: &mut gpui::TestAppContext) {
        let directory = tempfile::tempdir().unwrap();
        std::fs::write(
            directory.path().join("providers.json"),
            r#"{"providers":[],"active":null,"active_model":""}"#,
        )
        .unwrap();
        let (host, window) = cx.add_window_view(|_, cx| {
            let mut host = AgentWorkspace::with_path(directory.path().join("sessions.json"), cx);
            host.history.active_mut().push(Role::User, "检查磁盘".into());
            let mut record = tools::rejected(tools::ToolCall {
                id: "overlap-test".into(), name: "code_mode".into(),
                arguments: serde_json::json!({"code":"const result = await tools.run_command({program: 'df', args: ['-h']});\nreturn result;"}),
            }, "长输出内容。".repeat(1000));
            record.result = serde_json::json!({"status":"completed","value":{
                "library":"170 GB\t/Library\n60 GB\t/Library/Containers\n".repeat(40),
                "workspace":"510 GB\t/Workspace\n".repeat(20),
            }}).to_string();
            record.nested_tools = vec![tools::rejected(tools::ToolCall {
                id: "nested-command".into(), name: "run_command".into(), arguments: serde_json::json!({"program":"df","args":["-h"]}),
            }, "输出".into())].into();
            host.run_mut(host.history.active).transcript = vec![generation::ContentBlock::ToolResult(record)];
            for _ in 0..18 {
                host.run_mut(host.history.active).transcript.push(Thinking("继续检查".into()));
            }
            host.run_mut(host.history.active).pending = Some((host.history.active, cx.spawn(async move |_, _| std::future::pending::<()>().await)));
            host
        });
        window.simulate_resize(size(px(1200.), px(700.)));
        window.run_until_parked();
        let panel = host.read_with(window, |host, _| {
            host.tool_panels
                .borrow()
                .iter()
                .find(|(key, _)| key.ends_with(":tool:overlap-test"))
                .unwrap()
                .1
                .panel
                .clone()
        });
        panel.update(window, |panel, cx| panel.set_expanded(true, cx));
        window.run_until_parked();
        assert!(
            window.debug_bounds("code-mode-result").is_none(),
            "return value starts collapsed"
        );
        host.update(window, |host, cx| {
            host.layout.message_layout.pin = None;
            host.layout.scroll.scroll_to_top_of_item(1);
            cx.notify();
        });
        window.run_until_parked();
        let toggle = window.debug_bounds("code-mode-result-toggle").unwrap();
        window.simulate_click(toggle.center(), gpui::Modifiers::default());
        window.run_until_parked();
        host.update(window, |host, cx| {
            host.layout.scroll.scroll_to_bottom();
            cx.notify();
        });
        window.run_until_parked();
        let live = window.debug_bounds("live-response").unwrap();
        let viewport = host.read_with(window, |host, _| host.layout.scroll.bounds());
        let composer = window.debug_bounds("agent-composer-panel").unwrap();
        assert!(
            live.bottom() <= viewport.bottom() + px(1.),
            "the live response must be reachable at the true scroll bottom: {live:?}, {viewport:?}"
        );
        assert!(
            viewport.bottom() <= composer.top() + px(1.),
            "the composer must not cover the chat viewport"
        );
        // The newest thinking row now opens automatically. The older tool may
        // be outside the virtualized viewport at the bottom; scroll back to it.
        host.update(window, |host, cx| {
            host.layout.scroll.scroll_to_top_of_item(1);
            cx.notify();
        });
        window.run_until_parked();
        let live = window.debug_bounds("live-response").unwrap();
        let output = window.debug_bounds("code-mode-result").unwrap();
        let source = window.debug_bounds("code-mode-source").unwrap();
        assert!(
            output.top() >= source.bottom() + px(12.),
            "source and output must have a full gap between them"
        );
        assert!(
            output.size.height > px(40.),
            "output cards must reserve visible height"
        );
        assert!(
            live.bottom() >= output.bottom(),
            "expanded tool output escapes live response bounds"
        );
        panel.update(window, |panel, cx| panel.set_expanded(false, cx));
        window.run_until_parked();
        panel.update(window, |panel, cx| panel.set_expanded(true, cx));
        window.run_until_parked();
        assert!(
            window.debug_bounds("code-mode-result").is_some(),
            "outer toggle preserves return-value expansion"
        );
        let output_panel = host.read_with(window, |host, _| {
            host.tool_panels
                .borrow()
                .iter()
                .find(|(key, _)| key.ends_with(":tool:overlap-test"))
                .unwrap()
                .1
                .output_panel
                .clone()
                .unwrap()
        });
        output_panel.update(window, |panel, cx| panel.set_expanded(false, cx));
        window.run_until_parked();
        assert!(window.debug_bounds("code-mode-result").is_none());
        assert!(window.debug_bounds("code-mode-source").is_some());
    }

    #[gpui::test]
    fn collapsing_live_process_keeps_only_the_latest_answer_visible(cx: &mut gpui::TestAppContext) {
        cx.executor().allow_parking();
        let dir = tempfile::tempdir().unwrap();
        let (host, window) = cx.add_window_view(|_, cx| {
            let mut host = AgentWorkspace::with_path(dir.path().join("sessions.json"), cx);
            let id = host.history.active;
            host.history.active_mut().push(Role::User, "开始".into());
            let run = host.run_mut(id);
            run.pending = Some((id, cx.spawn(async move |_, _| std::future::pending::<()>().await)));
            run.transcript = vec![
                Text("中间结论".into()),
                Thinking("核对".into()),
                Text("最终答复".into()),
            ];
            host
        });
        window.run_until_parked();
        let panel = host.read_with(window, |host, _| {
            host.process_panels.borrow()[&format!("{}:1", host.history.active)].panel.clone()
        });
        let response = window.debug_bounds("live-response").unwrap();
        let first_row = window.debug_bounds("history-row-0").unwrap();
        assert_eq!(
            first_row.left() - response.left(),
            px(10.),
            "work log rows should align with the header without a guide gutter"
        );
        assert!(window.debug_bounds("collapsed-live-answer-2").is_none());
        panel.update(window, |panel, cx| panel.toggle(cx));
        window.run_until_parked();
        assert!(window.debug_bounds("collapsed-live-answer-0").is_none());
        assert!(window.debug_bounds("collapsed-live-answer-2").is_some());
        panel.update(window, |panel, cx| panel.toggle(cx));
        window.run_until_parked();
        assert!(window.debug_bounds("collapsed-live-answer-2").is_none());
    }

    #[gpui::test]
    fn sticky_working_header_pins_when_scrolled_past_live_response(cx: &mut gpui::TestAppContext) {
        let directory = tempfile::tempdir().unwrap();
        std::fs::write(
            directory.path().join("providers.json"),
            r#"{"providers":[],"active":null,"active_model":""}"#,
        )
        .unwrap();
        let (host, window) = cx.add_window_view(|_, cx| {
            let mut host = AgentWorkspace::with_path(directory.path().join("sessions.json"), cx);
            let session = host.history.active;
            host.history
                .active_mut()
                .push_message(Role::User, "开始任务".into(), vec![]);
            let task = cx.spawn(async move |_, _| std::future::pending::<()>().await);
            let run = host.run_mut(session);
            run.pending = Some((session, task));
            run.transcript = vec![
                generation::ContentBlock::Thinking("分析中".into()),
                generation::ContentBlock::Text("输出\n".repeat(80)),
            ];
            host
        });
        window.simulate_resize(size(px(1000.), px(640.)));
        window.run_until_parked();
        host.update(window, |host, cx| {
            host.layout.scroll.scroll_to_top_of_item(1);
            cx.notify();
        });
        window.run_until_parked();
        assert!(
            window.debug_bounds("sticky-working-header").is_none(),
            "sticky header must stay hidden while live-response top is visible"
        );
        host.update(window, |host, cx| {
            host.layout.scroll.scroll_to_bottom();
            cx.notify();
        });
        window.run_until_parked();
        let sticky = window
            .debug_bounds("sticky-working-header")
            .expect("sticky header must appear when scrolled past live-response top");
        let viewport = host.read_with(window, |host, _| host.layout.scroll.bounds());
        assert!(sticky.top() <= viewport.top() + px(2.));
        host.update(window, |host, cx| {
            host.layout.scroll.scroll_to_top_of_item(1);
            cx.notify();
        });
        window.run_until_parked();
        assert!(
            window.debug_bounds("sticky-working-header").is_none(),
            "sticky header must disappear again when scrolled back up"
        );
    }

    #[gpui::test]
    fn markdown_cache_is_bounded_and_preserves_recent_editors(cx: &mut gpui::TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("providers.json"),
            r#"{"providers":[],"active":null,"active_model":""}"#,
        )
        .unwrap();
        let (host, window) = cx.add_window_view(|_, cx| {
            AgentWorkspace::with_path(dir.path().join("sessions.json"), cx)
        });
        host.update(window, |h, cx| {
            for i in 0..300 {
                h.markdown_preview(format!("bounded-{i}"), "A cached message", false, cx);
            }
            let last = h.markdown_preview("bounded-299".into(), "A cached message", false, cx);
            let cache = h.markdown_views.borrow();
            assert_eq!(cache.len(), 256);
            assert!(!cache.contains_key("bounded-0"));
            assert_eq!(cache["bounded-299"].editor.entity_id(), last.entity_id());
        });
    }
    #[gpui::test]
    fn background_project_streams_and_stops_independently(cx: &mut gpui::TestAppContext) {
        let directory = tempfile::tempdir().unwrap();
        let first_project = directory.path().join("first");
        let second_project = directory.path().join("second");
        std::fs::create_dir(&first_project).unwrap();
        std::fs::create_dir(&second_project).unwrap();
        std::fs::write(
            directory.path().join("providers.json"),
            r#"{"providers":[],"active":null,"active_model":""}"#,
        )
        .unwrap();
        let (first_sender, first_receiver) = async_channel::unbounded();
        let (second_sender, second_receiver) = async_channel::unbounded();
        let (workspace, window) = cx.add_window_view(|_, cx| {
            let mut workspace =
                AgentWorkspace::with_path(directory.path().join("sessions.json"), cx);
            // Keep the GPUI test scheduler independent of disk writes.
            workspace.storage_readable = false;
            workspace
        });
        let (first, second) = workspace.update(window, |workspace, cx| {
            workspace.history.active_mut().project = Some(first_project);
            let first = workspace.history.active;
            workspace.run_mut(first).pending = Some((
                first,
                cx.spawn(async move |_, _| std::future::pending::<()>().await),
            ));
            workspace.watch_tools(first, first_receiver, cx);

            let mut session = model::Session::new();
            session.project = Some(second_project);
            let second = session.id;
            workspace.history.sessions.insert(0, session);
            workspace.switch(second, cx);
            assert!(workspace.session_busy(first));
            assert!(!workspace.session_busy(second));

            workspace.run_mut(second).pending = Some((
                second,
                cx.spawn(async move |_, _| std::future::pending::<()>().await),
            ));
            workspace.watch_tools(second, second_receiver, cx);
            (first, second)
        });

        first_sender
            .try_send(tools::ToolEvent::Transcript(vec![
                generation::ContentBlock::Text("first".into()),
            ]))
            .unwrap();
        second_sender
            .try_send(tools::ToolEvent::Transcript(vec![
                generation::ContentBlock::Text("second".into()),
            ]))
            .unwrap();
        window.run_until_parked();
        workspace.update(window, |workspace, cx| {
            assert!(matches!(
                workspace.active_run().transcript.as_slice(),
                [generation::ContentBlock::Text(text)] if text == "second"
            ));
            workspace.stop(cx);
            assert!(!workspace.session_busy(second));
            assert!(workspace.session_busy(first));
            workspace.switch(first, cx);
            assert!(matches!(
                workspace.active_run().transcript.as_slice(),
                [generation::ContentBlock::Text(text)] if text == "first"
            ));
        });
    }

    #[gpui::test]
    fn streaming_follows_the_end_detaches_on_wheel_and_resumes_when_reader_returns(
        cx: &mut gpui::TestAppContext,
    ) {
        let directory = tempfile::tempdir().unwrap();
        std::fs::write(
            directory.path().join("providers.json"),
            r#"{"providers":[],"active":null,"active_model":""}"#,
        )
        .unwrap();
        let (sender, receiver) = async_channel::unbounded();
        let (workspace, window) = cx.add_window_view(|_, cx| {
            let mut workspace =
                AgentWorkspace::with_path(directory.path().join("sessions.json"), cx);
            for index in 0..20 {
                workspace.history.active_mut().push(
                    Role::User,
                    format!("历史记录 {index}，阅读时不应被新回复打断。\n\n").repeat(8),
                );
            }
            workspace.run_mut(workspace.history.active).pending = Some((
                workspace.history.active,
                cx.spawn(async move |_, _| std::future::pending::<()>().await),
            ));
            workspace.watch_tools(workspace.history.active, receiver, cx);
            workspace
        });
        window.simulate_resize(size(px(1440.), px(900.)));
        workspace.update(window, |workspace, cx| {
            workspace.layout.scroll.scroll_to_bottom();
            cx.notify();
        });
        window.run_until_parked();
        let scroll = workspace.read_with(window, |workspace, _| workspace.layout.scroll.clone());
        let at_bottom = || scroll.max_offset().y + scroll.offset().y <= px(2.);
        assert!(scroll.max_offset().y > px(400.));
        assert!(at_bottom());
        assert!(
            window.debug_bounds("message-spacer-0").is_some(),
            "distant messages should keep only a measured spacer"
        );
        let measured_height = scroll.max_offset().y;
        workspace.update(window, |_, cx| cx.notify());
        window.run_until_parked();
        assert_eq!(
            scroll.max_offset().y,
            measured_height,
            "replacing history with spacers must preserve scroll geometry"
        );
        let update = |paragraphs| {
            tools::ToolEvent::Transcript(vec![Text("正在输出结果。\n\n".repeat(paragraphs))])
        };
        let old_max = scroll.max_offset().y;
        sender.try_send(update(20)).unwrap();
        window.run_until_parked();
        assert!(scroll.max_offset().y > old_max);
        assert!(
            at_bottom(),
            "new content should stay pinned while reading the end"
        );

        // Use the conversation's left padding so nested Markdown controls cannot consume the wheel.
        let wheel_position = gpui::point(
            scroll.bounds().left() + px(8.),
            scroll.bounds().top() + px(80.),
        );
        window.simulate_event(gpui::ScrollWheelEvent {
            position: wheel_position,
            delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(360.))),
            ..Default::default()
        });
        window.run_until_parked();
        assert!(
            !at_bottom(),
            "the reader must be able to scroll back during generation"
        );
        let reading_offset = scroll.offset();
        sender.try_send(update(50)).unwrap();
        window.run_until_parked();
        assert_eq!(
            scroll.offset(),
            reading_offset,
            "streaming must preserve the history position"
        );

        window.simulate_event(gpui::ScrollWheelEvent {
            position: wheel_position,
            delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(-100000.))),
            ..Default::default()
        });
        window.run_until_parked();
        assert!(at_bottom());
        let old_max = scroll.max_offset().y;
        sender.try_send(update(80)).unwrap();
        window.run_until_parked();
        assert!(scroll.max_offset().y > old_max);
        assert!(
            at_bottom(),
            "returning to the bottom should resume following automatically"
        );

        window.simulate_event(gpui::ScrollWheelEvent {
            position: wheel_position,
            delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(360.))),
            ..Default::default()
        });
        window.run_until_parked();
        let reading_offset = scroll.offset();
        workspace.update(window, |workspace, cx| {
            let blocks =
                std::mem::take(&mut workspace.run_mut(workspace.history.active).transcript);
            workspace
                .history
                .active_mut()
                .push(Role::Agent, "正在输出结果。\n\n".repeat(80));
            workspace
                .history
                .active_mut()
                .messages
                .last_mut()
                .unwrap()
                .blocks = blocks;
            workspace.runs.remove(&workspace.history.active);
            scroll_follow::follow_if_at_bottom(&workspace.layout.scroll);
            cx.notify();
        });
        window.run_until_parked();
        assert_eq!(
            scroll.offset(),
            reading_offset,
            "finishing the reply must not pull the reader down"
        );
    }

    #[gpui::test]
    fn expanded_history_process_culls_rows_after_scroll_and_session_switch(
        cx: &mut gpui::TestAppContext,
    ) {
        let directory = tempfile::tempdir().unwrap();
        std::fs::write(
            directory.path().join("providers.json"),
            r#"{"providers":[],"active":null,"active_model":""}"#,
        )
        .unwrap();
        let (workspace, window) = cx.add_window_view(|_, cx| {
            let mut workspace =
                AgentWorkspace::with_path(directory.path().join("sessions.json"), cx);
            workspace
                .history
                .active_mut()
                .push(Role::Agent, "done".into());
            workspace.history.active_mut().messages[0].blocks = (0..300)
                .map(|i| {
                    let record = tools::rejected(
                        tools::ToolCall {
                            id: format!("row-{i}"),
                            name: "read_file".into(),
                            arguments: serde_json::json!({"path":format!("file-{i}.rs")}),
                        },
                        "example output".into(),
                    );
                    generation::ContentBlock::ToolResult(record)
                })
                .collect();
            workspace
        });
        window.simulate_resize(size(px(1440.), px(900.)));
        window.run_until_parked();
        let original = workspace.read_with(window, |workspace, _| workspace.history.active);
        let key = format!("{original}:0");
        workspace.update(window, |workspace, cx| {
            workspace.process_panels.borrow()[&key]
                .panel
                .update(cx, |panel, cx| panel.set_expanded(true, cx));
            // Explicitly read the top; opening a process otherwise follows the end.
            workspace.layout.message_layout.pin = None;
            workspace.layout.scroll.scroll_to_top_of_item(0);
            cx.notify();
        });
        window.run_until_parked();
        assert!(window.debug_bounds("history-row-0").is_some());
        assert!(window.debug_bounds("history-spacer-299").is_some());
        let height = workspace.read_with(window, |w, _| w.layout.scroll.max_offset().y);
        workspace.update(window, |w, cx| {
            w.layout.scroll.scroll_to_bottom();
            cx.notify();
        });
        window.run_until_parked();
        assert!(window.debug_bounds("history-spacer-0").is_some());
        assert!(window.debug_bounds("history-row-299").is_some());
        workspace.read_with(window, |w, _| {
            assert_eq!(w.layout.scroll.max_offset().y, height)
        });
        workspace.update(window, |w, cx| {
            w.history.new_session_for(None);
            w.switch(w.history.active, cx);
        });
        window.run_until_parked();
        workspace.update(window, |w, cx| w.switch(original, cx));
        window.run_until_parked();
        assert!(window.debug_bounds("history-spacer-0").is_some());
        assert!(window.debug_bounds("history-row-299").is_some());
        window.simulate_resize(size(px(1000.), px(700.)));
        window.run_until_parked();
        assert!(window.debug_bounds("history-row-299").is_some());
    }

    #[gpui::test]
    fn measured_history_reappears_after_jump_resize_and_session_switch(
        cx: &mut gpui::TestAppContext,
    ) {
        let directory = tempfile::tempdir().unwrap();
        std::fs::write(
            directory.path().join("providers.json"),
            r#"{"providers":[],"active":null,"active_model":""}"#,
        )
        .unwrap();
        let (workspace, window) = cx.add_window_view(|_, cx| {
            let mut workspace =
                AgentWorkspace::with_path(directory.path().join("sessions.json"), cx);
            for index in 0..30 {
                workspace.history.active_mut().push(
                    Role::User,
                    format!("History {index} with variable wrapping and paragraphs.\n\n").repeat(6),
                );
            }
            workspace
        });
        window.simulate_resize(size(px(1440.), px(900.)));
        workspace.update(window, |this, cx| {
            this.layout.scroll.scroll_to_bottom();
            cx.notify();
        });
        window.run_until_parked();
        assert!(window.debug_bounds("message-spacer-0").is_some());
        workspace.update(window, |this, cx| {
            this.layout.scroll.scroll_to_top_of_item(0);
            cx.notify();
        });
        window.run_until_parked();
        assert!(window.debug_bounds("message-spacer-0").is_none());
        let before = workspace.read_with(window, |this, _| this.layout.scroll.max_offset().y);
        window.simulate_resize(size(px(1000.), px(700.)));
        window.run_until_parked();
        workspace.read_with(window, |this, _| {
            assert_eq!(this.layout.message_layout.measure_passes, 0);
            assert_eq!(
                this.layout.message_layout.width,
                this.layout.scroll.bounds().size.width
            );
            assert!(this.layout.scroll.max_offset().y > before);
        });
        let original = workspace.read_with(window, |this, _| this.history.active);
        workspace.update(window, |this, cx| {
            this.history.new_session_for(None);
            let id = this.history.active;
            this.history
                .active_mut()
                .push(Role::User, "short session".into());
            this.switch(id, cx);
        });
        window.run_until_parked();
        workspace.read_with(window, |this, _| {
            assert_eq!(this.layout.scroll.max_offset().y, px(0.))
        });
        workspace.update(window, |this, cx| {
            this.switch(original, cx);
            assert_eq!(
                this.layout.message_layout.context.unwrap().0,
                original,
                "warm switch must reuse measured geometry before its first frame"
            );
            assert_eq!(this.layout.message_layout.measure_passes, 0);
            assert!(this.layout.scroll.bounds_for_item(0).is_some());
            assert!(this.layout.scroll.max_offset().y > px(400.));
        });
        window.run_until_parked();
        workspace.read_with(window, |this, _| {
            assert!(this.layout.scroll.max_offset().y > px(400.))
        });
    }

    #[gpui::test]
    fn switching_to_a_conversation_opens_it_at_the_latest_message(cx: &mut gpui::TestAppContext) {
        let directory = tempfile::tempdir().unwrap();
        std::fs::write(
            directory.path().join("providers.json"),
            r#"{"providers":[],"active":null,"active_model":""}"#,
        )
        .unwrap();
        let (workspace, window) = cx.add_window_view(|_, cx| {
            let mut workspace =
                AgentWorkspace::with_path(directory.path().join("sessions.json"), cx);
            // Keep the GPUI test scheduler independent of disk writes.
            workspace.storage_readable = false;
            for index in 0..30 {
                workspace.history.active_mut().push(
                    Role::User,
                    format!("History {index} with variable wrapping and paragraphs.\n\n").repeat(6),
                );
            }
            workspace
        });
        let view = workspace.clone();
        let assert_at_latest = move |window: &mut gpui::VisualTestContext| {
            view.read_with(window, |this, _| {
                assert!(
                    this.layout.scroll.max_offset().y > px(400.),
                    "the conversation needs more history than the viewport"
                );
                assert!(
                    this.layout.scroll.max_offset().y + this.layout.scroll.offset().y <= px(2.),
                    "a conversation must open at its newest message, not its first task row"
                );
            });
        };

        // The session restored on launch opens at its newest message.
        window.simulate_resize(size(px(1000.), px(700.)));
        window.run_until_parked();
        assert_at_latest(window);
        assert!(
            window.debug_bounds("message-spacer-0").is_some(),
            "the oldest rows should stay virtualized above the newest message"
        );

        let second = workspace.update(window, |this, _| {
            let mut session = model::Session::new();
            for index in 0..30 {
                session.push(
                    Role::User,
                    format!("Second {index} with variable wrapping and paragraphs.\n\n").repeat(6),
                );
            }
            let second = session.id;
            this.history.sessions.insert(0, session);
            second
        });
        let first = workspace.read_with(window, |this, _| this.history.active);
        workspace.update(window, |this, cx| this.switch(second, cx));
        window.run_until_parked();
        assert_at_latest(window);

        // Scrolling away keeps the reader's position instead of pulling them
        // back to the end.
        let viewport = workspace.read_with(window, |this, _| this.layout.scroll.bounds());
        window.simulate_event(gpui::ScrollWheelEvent {
            position: viewport.center(),
            delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(600.))),
            ..Default::default()
        });
        window.run_until_parked();
        workspace.read_with(window, |this, _| {
            assert!(
                this.layout.message_layout.pin.is_none(),
                "scrolling cancels the pin"
            );
            assert!(
                this.layout.scroll.max_offset().y + this.layout.scroll.offset().y > px(2.),
                "the reader must keep the position they scrolled to"
            );
        });

        // Reading the top of a session and then switching away must not leak
        // that position into the next conversation.
        workspace.update(window, |this, cx| {
            this.layout.scroll.scroll_to_top_of_item(0);
            cx.notify();
        });
        window.run_until_parked();
        workspace.read_with(window, |this, _| {
            assert!(
                this.layout.scroll.max_offset().y + this.layout.scroll.offset().y > px(400.),
                "the reader is at the top of the conversation"
            );
        });
        workspace.update(window, |this, cx| this.switch(first, cx));
        window.run_until_parked();
        assert_at_latest(window);

        // A new, still empty session has nothing to scroll and must not drag
        // the conversation that is opened next.
        workspace.update(window, |this, cx| {
            this.history.new_session_for(None);
            let id = this.history.active;
            this.switch(id, cx);
        });
        window.run_until_parked();
        workspace.read_with(window, |this, _| {
            assert_eq!(
                this.layout.scroll.max_offset().y,
                px(0.),
                "an empty session has nothing to scroll"
            );
        });
        workspace.update(window, |this, cx| this.switch(second, cx));
        window.run_until_parked();
        assert_at_latest(window);
    }

    #[test]
    fn historical_call_without_result_is_closed_while_streaming_call_is_pending() {
        let call = tools::ToolCall {
            id: "orphan".into(),
            name: "run_command".into(),
            arguments: serde_json::json!({}),
        };
        let pending = tool_presentation(&unresolved_tool_record(&call, false));
        assert_eq!(pending.summary, "正在生成参数 run_command");
        let ended = tool_presentation(&unresolved_tool_record(&call, true));
        assert_eq!(ended.summary, "调用已中断 run_command");
        assert!(!ended.body.contains("等待工具返回结果"));
    }

    #[test]
    fn generating_rejected_and_interrupted_tools_never_present_as_running() {
        for (result, label) in [
            ("正在生成参数…", "正在生成参数"),
            ("未执行：JSON 错误", "未执行"),
            ("调用已中断：结果未知", "调用已中断"),
        ] {
            let record = tools::rejected(
                tools::ToolCall {
                    id: "test".into(),
                    name: "run_command".into(),
                    arguments: serde_json::json!({}),
                },
                result.into(),
            );
            let presentation = tool_presentation(&record);
            assert!(presentation.summary.starts_with(label));
            assert!(!presentation.body.contains("等待工具返回结果"));
        }
    }

    #[test]
    fn process_cache_tracks_live_output_timings_and_tool_results() {
        use generation::ContentBlock::{ToolCall, ToolResult};
        let mut record = tools::ToolRecord {
            call: tools::ToolCall {
                id: "command".into(),
                name: "run_command".into(),
                arguments: serde_json::json!({"program":"cargo", "args":["test"]}),
            },
            result: "执行中…".into(),
            success: false,
            elapsed_ms: 0,
            live_output: None,
            nested_tools: Default::default(),
            subagent: None,
            change: None,
        };
        let blocks = vec![Thinking("checking".into()), ToolCall(record.call.clone())];
        let mut timings = std::collections::BTreeMap::new();
        let signature = process_signature(&blocks, &timings, "正在工作…", &[record.clone()]);
        assert_eq!(
            signature,
            process_signature(&blocks.clone(), &timings, "正在工作…", &[record.clone()])
        );
        record.live_output = Some("Compiling".into());
        assert_ne!(
            signature,
            process_signature(&blocks, &timings, "正在工作…", &[record.clone()])
        );
        let signature = process_signature(&blocks, &timings, "正在工作…", &[record.clone()]);
        timings.insert(0, 1234);
        assert_ne!(
            signature,
            process_signature(&blocks, &timings, "正在工作…", &[record.clone()])
        );
        record.result = "exit: 0\ntest passed".into();
        record.success = true;
        record.live_output = None;
        let mut completed = blocks;
        completed.push(ToolResult(record));
        let signature = process_signature(&completed, &timings, "工作过程", &[]);
        if let Some(ToolResult(record)) = completed.last_mut() {
            record.result.push_str("\nextra output");
        }
        assert_ne!(
            signature,
            process_signature(&completed, &timings, "工作过程", &[])
        );
    }
    #[test]
    fn thinking_summary_follows_latest_nonempty_line_then_shows_duration() {
        assert_eq!(
            thinking_summary("第一步\n正在检查文件\n  ", true, Some(1200)),
            "正在检查文件"
        );
        assert_eq!(
            thinking_summary("第一步\n新的内容持续到达", true, Some(1500)),
            "新的内容持续到达"
        );
        assert_eq!(thinking_summary("", true, None), "正在思考…");
        assert_eq!(
            thinking_summary("不再展示预览", false, Some(12345)),
            "已思考 12.3 s"
        );
        assert_eq!(thinking_summary("旧历史", false, None), "已思考");
    }
    #[test]
    fn latest_working_action_label_tracks_latest_block() {
        use generation::ContentBlock::{Text, Thinking, ToolCall, ToolResult};
        assert_eq!(latest_working_action_label(&[], &[]), "正在工作…");
        assert_eq!(
            latest_working_action_label(&[Thinking("分析中".into())], &[]),
            "正在思考…"
        );

        let read_call = tools::ToolCall {
            id: "read-1".into(),
            name: "read_file".into(),
            arguments: serde_json::json!({"path": "src/main.rs"}),
        };
        let read_record = tools::ToolRecord {
            call: read_call.clone(),
            result: "执行中…".into(),
            success: true,
            elapsed_ms: 0,
            live_output: None,
            change: None,
            subagent: None,
            nested_tools: Vec::new().into(),
        };
        assert_eq!(
            latest_working_action_label(
                &[Thinking("分析中".into()), ToolCall(read_call.clone())],
                &[read_record],
            ),
            "正在分析 main.rs"
        );

        let cmd_call = tools::ToolCall {
            id: "cmd-1".into(),
            name: "run_command".into(),
            arguments: serde_json::json!({"program": "cargo", "args": ["test"]}),
        };
        let cmd_record = tools::ToolRecord {
            call: cmd_call.clone(),
            result: "执行中…".into(),
            success: true,
            elapsed_ms: 0,
            live_output: None,
            change: None,
            subagent: None,
            nested_tools: Vec::new().into(),
        };
        assert_eq!(
            latest_working_action_label(&[ToolCall(cmd_call)], &[cmd_record]),
            "正在运行 cargo test"
        );

        let finished_read = tools::ToolRecord {
            call: read_call,
            result: "fn main() {}".into(),
            success: true,
            elapsed_ms: 12,
            live_output: None,
            change: None,
            subagent: None,
            nested_tools: Vec::new().into(),
        };
        assert_eq!(
            latest_working_action_label(&[ToolResult(finished_read), Text("  ".into())], &[]),
            "已分析 main.rs"
        );
        assert_eq!(
            latest_working_action_label(&[Thinking("分析中".into()), Text("开始输出".into())], &[]),
            "正在回复…"
        );
    }
    #[test]
    fn builtin_summaries_describe_commands_and_files_and_bodies_are_only_results() {
        let mut record = tools::ToolRecord {
            call: tools::ToolCall {
                id: "one".into(),
                name: "run_command".into(),
                arguments: serde_json::json!({"program":"git","args":["diff","--cached","--name-status"]}),
            },
            result: "exit: 0\nM src/main.rs".into(),
            success: true,
            elapsed_ms: 1200,
            live_output: None,
            nested_tools: Default::default(),
            subagent: None,
            change: None,
        };
        let view = tool_presentation(&record);
        assert_eq!(
            view.summary,
            "已运行 git diff --cached --name-status · 1.2s"
        );
        assert_eq!(view.body, record.result);
        record.result = "执行中…".into();
        assert_eq!(tool_presentation(&record).body, "等待工具返回结果…");
        let signature = tool_signature(&record);
        record.live_output = Some("Compiling glint-agent\ntest in progress".into());
        assert_ne!(tool_signature(&record), signature);
        assert_eq!(
            tool_presentation(&record).body,
            "Compiling glint-agent\ntest in progress"
        );
        assert!(
            tool_presentation(&record)
                .summary
                .starts_with("正在运行 git diff")
        );
        record.result = "exit: 2\nerror".into();
        record.live_output = None;
        assert!(tool_presentation(&record).summary.starts_with("命令失败"));
        record.call.name = "read_file".into();
        record.call.arguments = serde_json::json!({"path":"src/main.rs","start_line":1});
        record.result = "1: fn main() {}".into();
        assert_eq!(tool_presentation(&record).summary, "已读取 src/main.rs");
        assert_eq!(tool_presentation(&record).body, "1: fn main() {}");
        record.success = false;
        assert_eq!(tool_presentation(&record).summary, "读取失败 src/main.rs");
        record.call.arguments =
            serde_json::json!({"program":"sh","args":["-c","printf '%s' hello"]});
        assert_eq!(
            command_summary(&record.call),
            "sh -c 'printf '\\''%s'\\'' hello'"
        );
        record.result = "x".repeat(12000);
        assert_eq!(tool_presentation(&record).body.len(), 12000);
    }

    #[test]
    fn folding_preserves_intermediate_text_and_only_exposes_the_final_answer() {
        let blocks = vec![
            Thinking("plan".into()),
            Text("before tool".into()),
            Thinking("next".into()),
            Text("**answer**".into()),
        ];
        assert_eq!(process_prefix_len(&blocks, false), 4);
        assert_eq!(process_prefix_len(&blocks, true), 3);
        assert_eq!(process_prefix_len(&[Text("answer".into())], true), 0);
    }

    #[gpui::test]
    fn command_panel_header_and_body_and_description_compatibility(cx: &mut gpui::TestAppContext) {
        // 1. Description in arguments
        let mut with_desc = tools::ToolRecord {
            call: tools::ToolCall {
                id: "c1".into(),
                name: "run_command".into(),
                arguments: serde_json::json!({
                    "program": "cargo",
                    "args": ["test", "--features", "webview", "grouped_options"],
                    "description": "run grouped_options test",
                    "cwd": "/Users/ygy/Workspace/gpui-glint"
                }),
            },
            result: "running 1 test\ntest ok".into(),
            success: true,
            elapsed_ms: 200,
            live_output: None,
            nested_tools: Default::default(),
            subagent: None,
            change: None,
        };
        let view = tool_presentation(&with_desc);
        assert_eq!(view.summary, "已运行 run grouped_options test · 0.2s");

        // 2. Running state with description
        with_desc.result = "执行中…".into();
        let running_view = tool_presentation(&with_desc);
        assert_eq!(running_view.summary, "正在运行 run grouped_options test");

        // 3. toolSummary alias
        let with_tool_summary = tools::ToolRecord {
            call: tools::ToolCall {
                id: "c2".into(),
                name: "run_command".into(),
                arguments: serde_json::json!({
                    "program": "git",
                    "args": ["status"],
                    "toolSummary": "check git status"
                }),
            },
            result: "On branch main".into(),
            success: true,
            elapsed_ms: 100,
            live_output: None,
            nested_tools: Default::default(),
            subagent: None,
            change: None,
        };
        assert_eq!(
            tool_presentation(&with_tool_summary).summary,
            "已运行 check git status · 0.1s"
        );

        // 4. Historical data without description falls back to command_summary
        let historical = tools::ToolRecord {
            call: tools::ToolCall {
                id: "c3".into(),
                name: "run_command".into(),
                arguments: serde_json::json!({
                    "program": "cargo",
                    "args": ["check", "-p", "glint-agent"]
                }),
            },
            result: "Finished dev".into(),
            success: true,
            elapsed_ms: 500,
            live_output: None,
            nested_tools: Default::default(),
            subagent: None,
            change: None,
        };
        assert_eq!(
            tool_presentation(&historical).summary,
            "已运行 cargo check -p glint-agent · 0.5s"
        );

        // 5. CommandLine / command compatibility
        let cmd_line_record = tools::ToolRecord {
            call: tools::ToolCall {
                id: "c4".into(),
                name: "run_command".into(),
                arguments: serde_json::json!({
                    "CommandLine": "git diff --stat"
                }),
            },
            result: "1 file changed".into(),
            success: true,
            elapsed_ms: 150,
            live_output: None,
            nested_tools: Default::default(),
            subagent: None,
            change: None,
        };
        assert_eq!(
            tool_presentation(&cmd_line_record).summary,
            "已运行 git diff --stat · 0.1s"
        );
        assert_eq!(command_text(&cmd_line_record.call), "git diff --stat");

        // 6. UI rendering: Command Card with header, copy button and body
        struct CommandPreview {
            _host: Entity<AgentWorkspace>,
            panel: Entity<gpui_glint::components::CollapsePanel>,
        }
        impl Render for CommandPreview {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                div().size_full().child(self.panel.clone())
            }
        }
        let directory = tempfile::tempdir().unwrap();
        std::fs::write(
            directory.path().join("providers.json"),
            r#"{"providers":[],"active":null,"active_model":""}"#,
        )
        .unwrap();
        let project_dir = directory.path().join("gpui-glint");
        std::fs::create_dir(&project_dir).unwrap();
        with_desc.result = "running 1 test\ntest ok".into();
        let (_preview, window) = cx.add_window_view(|_, cx| {
            let host = cx.new(|cx| {
                let mut host =
                    AgentWorkspace::with_path(directory.path().join("sessions.json"), cx);
                host.history.active_mut().project = Some(project_dir.clone());
                host
            });
            let panel = host.update(cx, |h, cx| h.tool_panel("test-key", &with_desc, cx));
            panel.update(cx, |p, cx| p.set_expanded(true, cx));
            CommandPreview { _host: host, panel }
        });
        window.run_until_parked();

        assert!(window.debug_bounds("command-card").is_some());
        assert!(window.debug_bounds("command-card-header").is_some());
        assert!(window.debug_bounds("command-card-copy-btn").is_some());
        assert!(window.debug_bounds("tool-output").is_some());

        // 7. Prompt formatting
        let prompt = format_command_prompt(&with_desc.call, Some(&project_dir));
        assert_eq!(prompt, "~/.../gpui-glint $ ");

        // 8. Copy button click
        let copy_btn = window.debug_bounds("command-card-copy-btn").unwrap();
        window.simulate_click(copy_btn.center(), Default::default());
        window.run_until_parked();
        let clipboard = cx.read_from_clipboard().and_then(|item| item.text());
        assert_eq!(
            clipboard.as_deref(),
            Some("cargo test --features webview grouped_options")
        );
    }

    #[gpui::test]
    fn many_expanded_tool_panels_still_scroll_to_bottom_and_reveal_last_row(
        cx: &mut gpui::TestAppContext,
    ) {
        let directory = tempfile::tempdir().unwrap();
        std::fs::write(
            directory.path().join("providers.json"),
            r#"{"providers":[],"active":null,"active_model":""}"#,
        )
        .unwrap();
        let (workspace, window) = cx.add_window_view(|_, cx| {
            let mut workspace =
                AgentWorkspace::with_path(directory.path().join("sessions.json"), cx);
            workspace.history.active_mut().push(Role::User, "排查慢日志".into());
            let mut blocks = Vec::new();
            let mut records = Vec::new();
            for i in 0..30 {
                let record = tools::ToolRecord {
                    nested_tools: Default::default(),
                    change: None,
                    subagent: None,
                    call: tools::ToolCall {
                        id: format!("cmd-{i}"),
                        name: "run_command".into(),
                        arguments: serde_json::json!({
                            "description": format!("核查慢日志步骤 {i}"),
                            "command": format!("curl -k -s -H 'Authorization: Bearer token' --data-urlencode 'query=step-{i}' https://10.13.54.251:8081/grafana/api/datasources/proxy/uid/dg59xwz08tgcgb/select/logsql/query --extra-flag-for-wrapping-lines-{i}")
                        }),
                    },
                    result: (0..18)
                        .map(|line| format!("{{\"time\":\"2026-12-09T11:42:{line:02}.000+0800\",\"step\":{i}}}"))
                        .collect::<Vec<_>>()
                        .join("\n"),
                    success: true,
                    elapsed_ms: 400,
                    live_output: None,
                };
                blocks.push(generation::ContentBlock::ToolResult(record.clone()));
                records.push(record);
            }
            let session_id = workspace.history.active;
            workspace.run_mut(session_id).pending = Some((
                session_id,
                cx.spawn(async move |_, _| std::future::pending::<()>().await),
            ));
            workspace.run_mut(session_id).transcript = blocks;
            workspace.run_mut(session_id).tool_activity = records;
            workspace
        });
        window.simulate_resize(size(px(1200.), px(800.)));
        window.run_until_parked();

        // Expand 10 tool panels spread across the 30 rows, then let animations finish.
        workspace.update(window, |workspace, cx| {
            let session_id = workspace.history.active;
            let key = format!("{session_id}:1");
            for i in [2, 5, 8, 11, 14, 17, 20, 23, 25, 27] {
                let panel_key = format!("{key}:tool:cmd-{i}");
                if let Some(entry) = workspace.tool_panels.borrow().get(&panel_key) {
                    entry.panel.update(cx, |panel, cx| panel.set_expanded(true, cx));
                }
            }
            cx.notify();
        });
        std::thread::sleep(std::time::Duration::from_millis(260));
        workspace.update(window, |_, cx| cx.notify());
        window.run_until_parked();

        let scroll = workspace.read_with(window, |w, _| w.layout.scroll.clone());
        let viewport = scroll.bounds();

        // Scroll to top, then wheel down OVER the first visible expanded command card header (row 2).
        workspace.update(window, |w, cx| {
            w.layout.message_layout.pin = None;
            w.layout.scroll.set_offset(gpui::point(px(0.), px(0.)));
            cx.notify();
        });
        window.run_until_parked();

        let row2 = window
            .debug_bounds("history-row-2")
            .expect("expanded row 2 should be visible near top");
        assert!(
            row2.top() >= viewport.top() && row2.top() + px(48.) <= viewport.bottom(),
            "row 2 header should be inside viewport: row2={row2:?}, viewport={viewport:?}"
        );
        let before_offset = scroll.offset().y;
        // Target inside the command-card-cmd-scroll header area of row 2 (below the 30px collapse trigger).
        let cmd_header_pos = gpui::point(row2.center().x, row2.top() + px(54.));
        window.simulate_event(gpui::ScrollWheelEvent {
            position: cmd_header_pos,
            delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(-240.))),
            ..Default::default()
        });
        window.run_until_parked();
        let after_header_wheel = scroll.offset().y;

        let wheel_pos = gpui::point(viewport.center().x, viewport.center().y);
        for _ in 0..80 {
            window.simulate_event(gpui::ScrollWheelEvent {
                position: wheel_pos,
                delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(-240.))),
                ..Default::default()
            });
            window.run_until_parked();
        }

        let live_bounds = window
            .debug_bounds("live-response")
            .expect("live-response should have bounds");
        let last_row = window
            .debug_bounds("history-row-29")
            .expect("last history row should be mounted at bottom");
        let offset_y = scroll.offset().y;
        let max_y = scroll.max_offset().y;
        assert!(
            after_header_wheel < before_offset,
            "wheeling over command-card-header should scroll the conversation: before={before_offset:?}, after={after_header_wheel:?}"
        );
        assert!(
            max_y + offset_y <= px(2.),
            "should reach scroll bottom: offset_y={offset_y:?}, max_y={max_y:?}"
        );
        assert!(
            last_row.bottom() <= viewport.bottom() + px(2.),
            "last row should not be occluded below viewport: last_row={last_row:?}, viewport={viewport:?}, live_bounds={live_bounds:?}, offset_y={offset_y:?}, max_y={max_y:?}"
        );
    }

    #[gpui::test]
    fn reply_pending_never_overlaps_live_response_and_keeps_bottom_breathing_room(
        cx: &mut gpui::TestAppContext,
    ) {
        let directory = tempfile::tempdir().unwrap();
        std::fs::write(
            directory.path().join("providers.json"),
            r#"{"providers":[],"active":null,"active_model":""}"#,
        )
        .unwrap();
        let (host, window) = cx.add_window_view(|_, cx| {
            let mut host = AgentWorkspace::with_path(directory.path().join("sessions.json"), cx);
            let session = host.history.active;
            host.history
                .active_mut()
                .push_message(Role::User, "排查创建群聊接口的 type 分支".into(), vec![]);
            let task = cx.spawn(async move |_, _| std::future::pending::<()>().await);
            let run = host.run_mut(session);
            run.pending = Some((session, task));
            run.transcript = (0..12)
                .flat_map(|i| {
                    let call = tools::ToolCall {
                        id: format!("read-{i}"),
                        name: "read_file".into(),
                        arguments: serde_json::json!({
                            "path": format!("woa-im-api/handle_v1_chat_{i}.go"),
                            "start_line": 270,
                            "lines": 140
                        }),
                    };
                    vec![
                        generation::ContentBlock::Thinking(format!("思考步骤 {i}")),
                        generation::ContentBlock::Text(format!(
                            "接下来我会读取 woa-im-api 的 handle_v1_chat_{i}.go 第 270 行起的创建群聊处理逻辑，确认接口层对 type 字段的解析与分支走向。"
                        )),
                        generation::ContentBlock::ToolResult(tools::ToolRecord {
                            call,
                            result: "ok".into(),
                            success: true,
                            elapsed_ms: 18,
                            change: None,
                            subagent: None,
                            live_output: None,
                            nested_tools: Default::default(),
                        }),
                    ]
                })
                .collect();
            host
        });
        window.simulate_resize(size(px(1100.), px(760.)));
        window.run_until_parked();
        host.update(window, |host, cx| {
            host.layout.scroll.scroll_to_bottom();
            cx.notify();
        });
        window.run_until_parked();

        let live = window
            .debug_bounds("live-response")
            .expect("live-response should render");
        let pending = window
            .debug_bounds("reply-pending")
            .expect("reply-pending should render");
        let composer = window
            .debug_bounds("agent-composer-panel")
            .expect("composer should render");

        assert!(
            pending.top() >= live.bottom(),
            "reply-pending must sit strictly below live-response without overlap: live={live:?}, pending={pending:?}"
        );
        assert!(
            composer.top() - pending.bottom() >= px(120.),
            "latest streaming block should keep generous breathing room above composer: pending={pending:?}, composer={composer:?}"
        );
    }

    #[gpui::test]
    fn reply_pending_never_overlaps_expanded_command_card_with_wrapped_output(
        cx: &mut gpui::TestAppContext,
    ) {
        let directory = tempfile::tempdir().unwrap();
        std::fs::write(
            directory.path().join("providers.json"),
            r#"{"providers":[],"active":null,"active_model":""}"#,
        )
        .unwrap();
        let long_cmd = "python -c 'with open(r\"C:\\Users\\WPS\\AppData\\Roaming\\Glint Agent\\command-runs\\da9e25a8-228c-4551-8d5f-d1f36081a870\\stdout.log\", encoding=\"utf-8\") as f: lines = f.readlines() for idx, line in enumerate(lines, 1): if line.startswith(\"# 2026-12-23\") or line.startswith(\"# 2026-12-16\"): print(idx, line.strip()) elif \"颜圭源\" in line and idx < 200: print(idx, line.strip()[:120])'";
        let wrapped_out = [
            "13 # 2026-12-23@李川",
            "43 @颜圭源",
            "50 | \\#2483190 【服务端】【开放】群聊管控后台接口开放-建群规模策略api (新建、修改、排序、删除) (第二期) <br>[https://ones.dig.kso.net/project/\\#/team/MuZLKcYe/task/",
            "114 # 2026-12-16@韦浩",
            "152 @颜圭源",
            "159 | \\#2483190 【服务端】【开放】群聊管控后台接口开放-建群规模策略api (新建、修改、排序、删除) (第二期) <br>[https://ones.dig.kso.net/project/\\#/team/MuZLKcYe/task/",
        ]
        .join("\n");
        let (host, window) = cx.add_window_view(|_, cx| {
            let mut host = AgentWorkspace::with_path(directory.path().join("sessions.json"), cx);
            let session = host.history.active;
            host.history
                .active_mut()
                .push_message(Role::User, "查看周报".into(), vec![]);
            let task = cx.spawn(async move |_, _| std::future::pending::<()>().await);
            let run = host.run_mut(session);
            run.pending = Some((session, task));
            run.transcript = vec![
                generation::ContentBlock::ToolResult(tools::ToolRecord {
                    call: tools::ToolCall {
                        id: "cmd-0".into(),
                        name: "run_command".into(),
                        arguments: serde_json::json!({
                            "description": "获取文件元信息确认文档类型与名称",
                            "command": "python -c 'print(1)'",
                        }),
                    },
                    result: "ok".into(),
                    success: true,
                    elapsed_ms: 1200,
                    change: None,
                    subagent: None,
                    live_output: None,
                    nested_tools: Default::default(),
                }),
                generation::ContentBlock::ToolCall(tools::ToolCall {
                    id: "cmd-1".into(),
                    name: "run_command".into(),
                    arguments: serde_json::json!({
                        "description": "读取文档正文内容",
                        "command": long_cmd,
                    }),
                }),
            ];
            host
        });
        window.simulate_resize(size(px(1100.), px(760.)));
        window.run_until_parked();
        // cmd-1 finishes (stays expanded), then 4 more tools finish, then cmd-2 starts
        host.update(window, |host, cx| {
            let session = host.history.active;
            let t = &mut host.run_mut(session).transcript;
            t.push(generation::ContentBlock::ToolResult(tools::ToolRecord {
                call: tools::ToolCall {
                    id: "cmd-1".into(),
                    name: "run_command".into(),
                    arguments: serde_json::json!({
                        "description": "读取文档正文内容",
                        "command": long_cmd,
                    }),
                },
                result: (0..40)
                    .map(|i| format!("line {i}: 群会话信息接口 v4 按钮优化测试行 https://ones.dig.kso.net/project/team/MuZLKcYe/task/{i}"))
                    .collect::<Vec<_>>()
                    .join("\n"),
                success: true,
                elapsed_ms: 8700,
                change: None,
                subagent: None,
                live_output: None,
                nested_tools: Default::default(),
            }));
            for (id, name, args) in [
                ("r1", "read_file", serde_json::json!({"path": "stdout.log", "offset": 1, "limit": 120})),
                ("g1", "search_files", serde_json::json!({"query": "^# 2026-12-23|颜圭源"})),
                ("r2", "read_file", serde_json::json!({"path": "stdout.log", "offset": 42, "limit": 100})),
                ("r3", "read_file", serde_json::json!({"path": "stdout.log", "offset": 12, "limit": 120})),
            ] {
                t.push(generation::ContentBlock::ToolResult(tools::ToolRecord {
                    call: tools::ToolCall {
                        id: id.into(),
                        name: name.into(),
                        arguments: args,
                    },
                    result: "ok".into(),
                    success: true,
                    elapsed_ms: 50,
                    change: None,
                    subagent: None,
                    live_output: None,
                    nested_tools: Default::default(),
                }));
            }
            t.push(generation::ContentBlock::ToolCall(tools::ToolCall {
                id: "cmd-2".into(),
                name: "run_command".into(),
                arguments: serde_json::json!({
                    "description": "核对 2026-12-23 节范围与颜圭源出现位置",
                    "command": long_cmd,
                }),
            }));
            host.layout.scroll.scroll_to_bottom();
            cx.notify();
        });
        // Manually expand cmd-1 (like in the user's screenshot where both cmd-1 and cmd-2 are expanded)
        host.update(window, |host, cx| {
            let panels: Vec<_> = host
                .tool_panels
                .borrow()
                .iter()
                .filter(|(k, _)| k.ends_with(":tool:cmd-1"))
                .map(|(_, v)| v.panel.clone())
                .collect();
            for p in panels {
                p.update(cx, |panel, cx| panel.set_expanded(true, cx));
            }
            host.layout.scroll.scroll_to_bottom();
            cx.notify();
        });
        window.run_until_parked();
        // Now cmd-2 finishes
        host.update(window, |host, cx| {
            let session = host.history.active;
            host.run_mut(session).transcript.push(
                generation::ContentBlock::ToolResult(tools::ToolRecord {
                    call: tools::ToolCall {
                        id: "cmd-2".into(),
                        name: "run_command".into(),
                        arguments: serde_json::json!({
                            "description": "核对 2026-12-23 节范围与颜圭源出现位置",
                            "command": long_cmd,
                        }),
                    },
                    result: wrapped_out.clone(),
                    success: true,
                    elapsed_ms: 200,
                    change: None,
                    subagent: None,
                    live_output: None,
                    nested_tools: Default::default(),
                }),
            );
            host.layout.scroll.scroll_to_bottom();
            cx.notify();
        });
        let _ = window.refresh();
        window.run_until_parked();

        for (label, w, h) in [
            ("wide-1400x900", 1400., 900.),
            ("narrow-900x760", 900., 760.),
            ("screenshot-1280x960", 1280., 960.),
        ] {
            window.simulate_resize(size(px(w), px(h)));
            let _ = window.refresh();
            let live_r = window.debug_bounds("live-response").unwrap();
            let pending_r = window.debug_bounds("reply-pending").unwrap();
            let card_r = window.debug_bounds("command-card").unwrap();
            assert!(
                live_r.bottom() >= card_r.bottom(),
                "[{label} REFRESH] command-card overflows live-response: live={live_r:?}, card={card_r:?}"
            );
            assert!(
                pending_r.top() >= card_r.bottom(),
                "[{label} REFRESH] pending overlaps card: live={live_r:?}, card={card_r:?}, pending={pending_r:?}"
            );
            window.run_until_parked();
            let live_p = window.debug_bounds("live-response").unwrap();
            let pending_p = window.debug_bounds("reply-pending").unwrap();
            let card_p = window.debug_bounds("command-card").unwrap();
            assert!(
                live_p.bottom() >= card_p.bottom(),
                "[{label} PARKED] command-card overflows live-response: live={live_p:?}, card={card_p:?}"
            );
            assert!(
                pending_p.top() >= card_p.bottom(),
                "[{label} PARKED] pending overlaps card: live={live_p:?}, card={card_p:?}, pending={pending_p:?}"
            );
        }
    }
}

#[cfg(test)]
mod event_burst_tests {
    use super::super::*;
    #[test]
    fn rollback_supersedes_old_deltas_and_preserves_later_appends() {
        use tools::ToolEvent::{Transcript, TranscriptAppend};
        let append = |s: &str| TranscriptAppend {
            index: 0,
            suffix: s.into(),
        };
        let events = coalesce_tool_snapshots(vec![
            Transcript(vec![]),
            append("failed"),
            Transcript(vec![]),
            append("a"),
            append("b"),
        ]);
        assert!(
            matches!(&events[..],[Transcript(_),TranscriptAppend{suffix:a,..},TranscriptAppend{suffix:b,..}] if a=="a" && b=="b")
        );
    }
    #[test]
    fn tool_burst_keeps_lifecycle_and_latest_full_transcript() {
        let mut events = vec![];
        for i in 0..1000 {
            events.push(tools::ToolEvent::Transcript(vec![
                generation::ContentBlock::Text(i.to_string()),
            ]));
            events.push(tools::ToolEvent::Started(tools::ToolCall {
                id: i.to_string(),
                name: "read_file".into(),
                arguments: serde_json::json!({}),
            }));
        }
        for i in 0..1000 {
            events.push(tools::ToolEvent::Output {
                call_id: "command".into(),
                output: i.to_string(),
            });
        }
        let events = coalesce_tool_snapshots(events);
        assert_eq!(events.len(), 1002);
        assert!(matches!(events.last(),Some(tools::ToolEvent::Output{output,..}) if output=="999"));
        assert_eq!(
            events
                .iter()
                .filter(|e| matches!(e, tools::ToolEvent::Started(_)))
                .count(),
            1000
        );
        assert!(events.iter().any(|e|matches!(e,tools::ToolEvent::Transcript(blocks) if matches!(&blocks[0],generation::ContentBlock::Text(text) if text=="999"))));
    }

    #[test]
    fn web_search_presentation_formats_running_success_and_failure() {
        let mut record = tools::ToolRecord {
            call: tools::ToolCall {
                id: "ws-1".into(),
                name: "web_search".into(),
                arguments: serde_json::json!({"query": "DeepSeek Search API"}),
            },
            result: "执行中…".into(),
            success: false,
            elapsed_ms: 0,
            live_output: None,
            nested_tools: Default::default(),
            subagent: None,
            change: None,
        };
        let running = tool_presentation(&record);
        assert_eq!(running.summary, "正在联网搜索 DeepSeek Search API");

        record.success = true;
        record.result = serde_json::json!({
            "type": "text",
            "total": 1,
            "results": [{
                "title": "网页搜索指南",
                "url": "https://api-docs.deepseek.com/zh-cn/guides/search",
                "site_name": "DeepSeek Docs",
                "date": "2026-12-30T10:00:00+08:00",
                "snippet": "支持文本搜索与图片搜索。"
            }]
        })
        .to_string();
        let done = tool_presentation(&record);
        assert_eq!(done.summary, "已联网搜索 DeepSeek Search API · 1 条结果");
        assert!(done.body.contains("1. 网页搜索指南（DeepSeek Docs · 2026-12-30）"));
        assert!(done.body.contains("https://api-docs.deepseek.com/zh-cn/guides/search"));
        assert!(done.body.contains("支持文本搜索与图片搜索。"));

        record.success = false;
        record.result = "网页搜索认证失败（HTTP 401）".into();
        let failed = tool_presentation(&record);
        assert_eq!(failed.summary, "联网搜索失败 DeepSeek Search API");
        assert_eq!(failed.body, "网页搜索认证失败（HTTP 401）");
    }

    #[test]
    fn web_fetch_presentation_formats_running_success_and_failure() {
        let mut record = tools::ToolRecord {
            call: tools::ToolCall {
                id: "wf-1".into(),
                name: "web_fetch".into(),
                arguments: serde_json::json!({"url": "https://api-docs.deepseek.com/zh-cn/guides/fetch/"}),
            },
            result: "执行中…".into(),
            success: false,
            elapsed_ms: 0,
            live_output: None,
            nested_tools: Default::default(),
            subagent: None,
            change: None,
        };
        assert_eq!(
            tool_presentation(&record).summary,
            "正在抓取网页 https://api-docs.deepseek.com/zh-cn/guides/fetch/"
        );

        record.success = true;
        record.result = serde_json::json!({
            "url": "https://api-docs.deepseek.com/zh-cn/guides/fetch/",
            "title": "网页抓取指南",
            "content": "# 网页抓取\n正文内容",
            "total_chars": 100,
            "offset": 0,
            "truncated": true,
            "next_offset": 10
        })
        .to_string();
        let done = tool_presentation(&record);
        assert_eq!(done.summary, "已抓取网页 网页抓取指南");
        assert!(done.body.contains("网页抓取指南"));
        assert!(done.body.contains("https://api-docs.deepseek.com/zh-cn/guides/fetch/"));
        assert!(done.body.contains("# 网页抓取\n正文内容"));
        assert!(done.body.contains("offset=10"));

        record.success = false;
        record.result = "网页抓取被安全策略拒绝（HTTP 403）".into();
        let failed = tool_presentation(&record);
        assert_eq!(
            failed.summary,
            "抓取网页失败 https://api-docs.deepseek.com/zh-cn/guides/fetch/"
        );
        assert_eq!(failed.body, "网页抓取被安全策略拒绝（HTTP 403）");
    }
}

