    use super::*;
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

    fn duplex_pair() -> (
        tokio::io::ReadHalf<tokio::io::DuplexStream>,
        tokio::io::WriteHalf<tokio::io::DuplexStream>,
        tokio::io::ReadHalf<tokio::io::DuplexStream>,
        tokio::io::WriteHalf<tokio::io::DuplexStream>,
    ) {
        let (client_io, server_io) = tokio::io::duplex(64 * 1024);
        let (c_read, c_write) = tokio::io::split(client_io);
        let (s_read, s_write) = tokio::io::split(server_io);
        (c_read, c_write, s_read, s_write)
    }

    async fn read_msg(
        reader: &mut BufReader<tokio::io::ReadHalf<tokio::io::DuplexStream>>,
    ) -> Value {
        let mut line = String::new();
        let n = reader.read_line(&mut line).await.unwrap();
        assert!(n > 0, "unexpected EOF waiting for client message");
        serde_json::from_str(line.trim()).unwrap()
    }

    async fn send_msg(writer: &mut tokio::io::WriteHalf<tokio::io::DuplexStream>, msg: Value) {
        let line = format!("{}\n", serde_json::to_string(&msg).unwrap());
        writer.write_all(line.as_bytes()).await.unwrap();
        writer.flush().await.unwrap();
    }

    #[tokio::test]
    async fn passive_probe_sends_only_initialize_and_parses_capabilities() {
        let (c_read, c_write, s_read, mut s_write) = duplex_pair();
        let server = tokio::spawn(async move {
            let mut reader = BufReader::new(s_read);
            let init = read_msg(&mut reader).await;
            assert_eq!(init["method"], "initialize");
            send_msg(
                &mut s_write,
                json!({
                    "jsonrpc": "2.0",
                    "id": init["id"],
                    "result": {
                        "protocolVersion": 1,
                        "agentInfo": { "name": "MockACP", "version": "1.2.3" },
                        "authMethods": [
                            { "id": "oauth-personal", "name": "Log in with Google" },
                            { "id": "gemini-api-key", "name": "Gemini API key" }
                        ],
                        "agentCapabilities": {
                            "loadSession": true,
                            "promptCapabilities": { "image": true, "audio": false }
                        }
                    }
                }),
            )
            .await;
            let mut extra = String::new();
            assert_eq!(reader.read_line(&mut extra).await.unwrap(), 0);
        });

        let info = probe_over_streams(c_read, c_write, Default::default())
            .await
            .unwrap();
        server.await.unwrap();
        assert_eq!(info.protocol_version, 1);
        assert_eq!(info.agent_name.as_deref(), Some("MockACP"));
        assert_eq!(info.agent_version.as_deref(), Some("1.2.3"));
        assert_eq!(
            info.capabilities,
            vec![
                "loadSession".to_owned(),
                "promptCapabilities.image".to_owned()
            ]
        );
        assert_eq!(
            info.auth_methods,
            vec!["oauth-personal".to_owned(), "gemini-api-key".to_owned()]
        );
    }

    #[tokio::test]
    async fn streaming_thoughts_text_tools_plan_and_unknown_rpc_are_mapped() {
        let (c_read, c_write, s_read, mut s_write) = duplex_pair();
        let (events_tx, events_rx) = async_channel::unbounded();
        let access = Arc::new(Mutex::new(AccessMode::Ask));
        let dir = tempfile::tempdir().unwrap();

        let server = tokio::spawn(async move {
            let mut reader = BufReader::new(s_read);
            let init = read_msg(&mut reader).await;
            send_msg(
                &mut s_write,
                json!({"jsonrpc": "2.0", "id": init["id"], "result": {"protocolVersion": 1}}),
            )
            .await;
            let new_sess = read_msg(&mut reader).await;
            assert_eq!(new_sess["method"], "session/new");
            send_msg(
                &mut s_write,
                json!({"jsonrpc": "2.0", "id": new_sess["id"], "result": {"sessionId": "s-1"}}),
            )
            .await;
            let prompt = read_msg(&mut reader).await;
            assert_eq!(prompt["method"], "session/prompt");

            // Send an unsupported client RPC method and verify graceful -32601 response.
            send_msg(
                &mut s_write,
                json!({"jsonrpc": "2.0", "id": "srv-9", "method": "terminal/create", "params": {}}),
            )
            .await;
            let err_resp = read_msg(&mut reader).await;
            assert_eq!(err_resp["id"], "srv-9");
            assert_eq!(err_resp["error"]["code"], -32601);

            send_msg(
                &mut s_write,
                json!({
                    "jsonrpc": "2.0",
                    "method": "session/update",
                    "params": {
                        "sessionId": "s-1",
                        "update": {
                            "sessionUpdate": "agent_thought_chunk",
                            "content": { "type": "text", "text": "先分析" }
                        }
                    }
                }),
            )
            .await;
            send_msg(
                &mut s_write,
                json!({
                    "jsonrpc": "2.0",
                    "method": "session/update",
                    "params": {
                        "sessionId": "s-1",
                        "update": {
                            "sessionUpdate": "plan",
                            "entries": [
                                { "content": "读取代码", "status": "completed" },
                                { "content": "运行测试", "status": "in_progress" }
                            ]
                        }
                    }
                }),
            )
            .await;
            send_msg(
                &mut s_write,
                json!({
                    "jsonrpc": "2.0",
                    "method": "session/update",
                    "params": {
                        "sessionId": "s-1",
                        "update": {
                            "sessionUpdate": "tool_call",
                            "toolCallId": "tc-1",
                            "title": "cargo test",
                            "kind": "execute",
                            "status": "in_progress",
                            "rawInput": { "cmd": "cargo test" }
                        }
                    }
                }),
            )
            .await;
            send_msg(
                &mut s_write,
                json!({
                    "jsonrpc": "2.0",
                    "method": "session/update",
                    "params": {
                        "sessionId": "s-1",
                        "update": {
                            "sessionUpdate": "tool_call_update",
                            "toolCallId": "tc-1",
                            "status": "completed",
                            "rawOutput": "all 5 passed"
                        }
                    }
                }),
            )
            .await;
            send_msg(
                &mut s_write,
                json!({
                    "jsonrpc": "2.0",
                    "method": "session/update",
                    "params": {
                        "sessionId": "s-1",
                        "update": {
                            "sessionUpdate": "agent_message_chunk",
                            "content": { "type": "text", "text": "已完成。" }
                        }
                    }
                }),
            )
            .await;
            send_msg(
                &mut s_write,
                json!({"jsonrpc": "2.0", "id": prompt["id"], "result": {"stopReason": "end_turn"}}),
            )
            .await;
        });

        let completion = run_task_over_streams(
            "claude",
            "检查测试",
            dir.path(),
            None,
            access,
            events_tx,
            Duration::from_secs(10),
            c_read,
            c_write,
            Default::default(),
        )
        .await
        .unwrap();
        server.await.unwrap();

        assert_eq!(completion.text, "已完成。");
        assert_eq!(completion.reasoning, "先分析");
        assert_eq!(completion.tool_records.len(), 1);
        assert!(completion.tool_records[0].success);
        assert_eq!(completion.tool_records[0].result, "all 5 passed");
        assert_eq!(
            completion.tool_records[0].call.name,
            "external:claude:execute"
        );

        let mut saw_todos = false;
        while let Ok(ev) = events_rx.try_recv() {
            if let ToolEvent::TodoUpdated(items) = ev {
                saw_todos = true;
                assert_eq!(items.len(), 2);
                assert_eq!(items[0].status, crate::todo::Status::Completed);
                assert_eq!(items[1].status, crate::todo::Status::InProgress);
            }
        }
        assert!(saw_todos);
    }

    #[tokio::test]
    async fn permission_requests_follow_access_mode_and_pause_timeout() {
        for (mode, user_decision, expected_option) in [
            (AccessMode::Ask, Some(true), "allow-1"),
            (AccessMode::Ask, Some(false), "reject-1"),
            (AccessMode::AutoApprove, None, "allow-1"),
        ] {
            let (c_read, c_write, s_read, mut s_write) = duplex_pair();
            let (events_tx, events_rx) = async_channel::unbounded();
            let access = Arc::new(Mutex::new(mode));
            let dir = tempfile::tempdir().unwrap();

            let server = tokio::spawn(async move {
                let mut reader = BufReader::new(s_read);
                let init = read_msg(&mut reader).await;
                send_msg(
                    &mut s_write,
                    json!({"jsonrpc": "2.0", "id": init["id"], "result": {"protocolVersion": 1}}),
                )
                .await;
                let new_sess = read_msg(&mut reader).await;
                send_msg(
                    &mut s_write,
                    json!({"jsonrpc": "2.0", "id": new_sess["id"], "result": {"sessionId": "s-1"}}),
                )
                .await;
                let prompt = read_msg(&mut reader).await;

                send_msg(
                    &mut s_write,
                    json!({
                        "jsonrpc": "2.0",
                        "id": 77,
                        "method": "session/request_permission",
                        "params": {
                            "sessionId": "s-1",
                            "toolCall": { "toolCallId": "t1", "title": "写入 main.rs", "kind": "edit" },
                            "options": [
                                { "optionId": "allow-1", "name": "Allow once", "kind": "allow_once" },
                                { "optionId": "reject-1", "name": "Reject", "kind": "reject_once" }
                            ]
                        }
                    }),
                )
                .await;
                let perm_resp = read_msg(&mut reader).await;
                assert_eq!(perm_resp["id"], 77);
                assert_eq!(perm_resp["result"]["outcome"]["outcome"], "selected");
                assert_eq!(perm_resp["result"]["outcome"]["optionId"], expected_option);

                send_msg(
                    &mut s_write,
                    json!({
                        "jsonrpc": "2.0",
                        "method": "session/update",
                        "params": {
                            "update": {
                                "sessionUpdate": "agent_message_chunk",
                                "content": { "type": "text", "text": "done" }
                            }
                        }
                    }),
                )
                .await;
                send_msg(
                    &mut s_write,
                    json!({"jsonrpc": "2.0", "id": prompt["id"], "result": {"stopReason": "end_turn"}}),
                )
                .await;
            });

            let responder = tokio::spawn(async move {
                let mut saw_approval = false;
                while let Ok(ev) = events_rx.recv().await {
                    if let ToolEvent::Approval { respond, .. } = ev {
                        saw_approval = true;
                        // Sleep longer than the 80ms prompt timeout to prove timeout pauses during approval.
                        tokio::time::sleep(Duration::from_millis(120)).await;
                        let _ = respond.send(user_decision.unwrap());
                    }
                }
                saw_approval
            });

            let completion = run_task_over_streams(
                "codex",
                "edit",
                dir.path(),
                None,
                access,
                events_tx,
                Duration::from_millis(80),
                c_read,
                c_write,
                Default::default(),
            )
            .await
            .unwrap();
            server.await.unwrap();
            let saw_approval = responder.await.unwrap();
            assert_eq!(saw_approval, mode == AccessMode::Ask);
            assert_eq!(completion.text, "done");
        }
    }

    #[tokio::test]
    async fn timeout_sends_session_cancel_notification() {
        let (c_read, c_write, s_read, mut s_write) = duplex_pair();
        let (events_tx, _events_rx) = async_channel::unbounded();
        let access = Arc::new(Mutex::new(AccessMode::AutoApprove));
        let dir = tempfile::tempdir().unwrap();

        let server = tokio::spawn(async move {
            let mut reader = BufReader::new(s_read);
            let init = read_msg(&mut reader).await;
            send_msg(
                &mut s_write,
                json!({"jsonrpc": "2.0", "id": init["id"], "result": {"protocolVersion": 1}}),
            )
            .await;
            let new_sess = read_msg(&mut reader).await;
            send_msg(
                &mut s_write,
                json!({"jsonrpc": "2.0", "id": new_sess["id"], "result": {"sessionId": "s-cancel"}}),
            )
            .await;
            let _prompt = read_msg(&mut reader).await;
            let cancel = read_msg(&mut reader).await;
            assert_eq!(cancel["method"], "session/cancel");
            assert_eq!(cancel["params"]["sessionId"], "s-cancel");
        });

        let err = run_task_over_streams(
            "opencode",
            "slow task",
            dir.path(),
            None,
            access,
            events_tx,
            Duration::from_millis(50),
            c_read,
            c_write,
            Default::default(),
        )
        .await
        .unwrap_err();
        server.await.unwrap();
        assert!(err.contains("超时"));
    }

    #[tokio::test]
    async fn authenticate_runs_eagerly_when_configured_and_retries_on_auth_error() {
        for configured in [Some("oauth-personal"), None] {
            let (c_read, c_write, s_read, mut s_write) = duplex_pair();
            let (events_tx, _events_rx) = async_channel::unbounded();
            let access = Arc::new(Mutex::new(AccessMode::AutoApprove));
            let dir = tempfile::tempdir().unwrap();

            let server = tokio::spawn(async move {
                let mut reader = BufReader::new(s_read);
                let init = read_msg(&mut reader).await;
                send_msg(
                    &mut s_write,
                    json!({
                        "jsonrpc": "2.0",
                        "id": init["id"],
                        "result": {
                            "protocolVersion": 2,
                            "authMethods": [{ "id": "oauth-personal", "name": "Google" }]
                        }
                    }),
                )
                .await;

                if configured.is_some() {
                    let auth = read_msg(&mut reader).await;
                    assert_eq!(auth["method"], "authenticate");
                    assert_eq!(auth["params"]["methodId"], "oauth-personal");
                    send_msg(
                        &mut s_write,
                        json!({"jsonrpc": "2.0", "id": auth["id"], "result": {}}),
                    )
                    .await;
                    let ns = read_msg(&mut reader).await;
                    assert_eq!(ns["method"], "session/new");
                    send_msg(
                        &mut s_write,
                        json!({"jsonrpc": "2.0", "id": ns["id"], "result": {"sessionId": "s-auth"}}),
                    )
                    .await;
                } else {
                    let ns1 = read_msg(&mut reader).await;
                    assert_eq!(ns1["method"], "session/new");
                    send_msg(
                        &mut s_write,
                        json!({
                            "jsonrpc": "2.0",
                            "id": ns1["id"],
                            "error": { "code": -32000, "message": "Authentication required" }
                        }),
                    )
                    .await;
                    let auth = read_msg(&mut reader).await;
                    assert_eq!(auth["method"], "authenticate");
                    assert_eq!(auth["params"]["methodId"], "oauth-personal");
                    send_msg(
                        &mut s_write,
                        json!({"jsonrpc": "2.0", "id": auth["id"], "result": {}}),
                    )
                    .await;
                    let ns2 = read_msg(&mut reader).await;
                    assert_eq!(ns2["method"], "session/new");
                    send_msg(
                        &mut s_write,
                        json!({"jsonrpc": "2.0", "id": ns2["id"], "result": {"sessionId": "s-auth"}}),
                    )
                    .await;
                }

                let pr = read_msg(&mut reader).await;
                send_msg(
                    &mut s_write,
                    json!({
                        "jsonrpc": "2.0",
                        "method": "session/update",
                        "params": {
                            "update": {
                                "sessionUpdate": "agent_message_chunk",
                                "content": { "type": "text", "text": "authed-ok" }
                            }
                        }
                    }),
                )
                .await;
                send_msg(
                    &mut s_write,
                    json!({"jsonrpc": "2.0", "id": pr["id"], "result": {"stopReason": "end_turn"}}),
                )
                .await;
            });

            let completion = run_task_over_streams(
                "antigravity",
                "hi",
                dir.path(),
                configured,
                access,
                events_tx,
                Duration::from_secs(10),
                c_read,
                c_write,
                Default::default(),
            )
            .await
            .unwrap();
            server.await.unwrap();
            assert_eq!(completion.text, "authed-ok");
        }
    }

    #[tokio::test]
    async fn antigravity_interaction_permission_routes_to_question_in_full_access() {
        let (c_read, c_write, s_read, mut s_write) = duplex_pair();
        let (events_tx, events_rx) = async_channel::unbounded();
        let access = Arc::new(Mutex::new(AccessMode::FullAccess));
        let dir = tempfile::tempdir().unwrap();

        let server = tokio::spawn(async move {
            let mut reader = BufReader::new(s_read);
            let init = read_msg(&mut reader).await;
            send_msg(
                &mut s_write,
                json!({"jsonrpc": "2.0", "id": init["id"], "result": {"protocolVersion": 2}}),
            )
            .await;
            let ns = read_msg(&mut reader).await;
            send_msg(
                &mut s_write,
                json!({"jsonrpc": "2.0", "id": ns["id"], "result": {"sessionId": "s-q"}}),
            )
            .await;
            let pr = read_msg(&mut reader).await;

            send_msg(
                &mut s_write,
                json!({
                    "jsonrpc": "2.0",
                    "id": 91,
                    "method": "session/request_permission",
                    "params": {
                        "sessionId": "s-q",
                        "toolCall": { "toolCallId": "interaction_123", "title": "选择重构策略？" },
                        "options": [
                            { "optionId": "opt_a", "name": "方案 A", "kind": "allow_once" },
                            { "optionId": "opt_b", "name": "方案 B", "kind": "allow_once" }
                        ]
                    }
                }),
            )
            .await;
            let resp = read_msg(&mut reader).await;
            assert_eq!(resp["id"], 91);
            assert_eq!(resp["result"]["outcome"]["outcome"], "selected");
            assert_eq!(resp["result"]["outcome"]["optionId"], "opt_b");

            send_msg(
                &mut s_write,
                json!({
                    "jsonrpc": "2.0",
                    "method": "session/update",
                    "params": {
                        "update": {
                            "sessionUpdate": "agent_message_chunk",
                            "content": { "type": "text", "text": "chosen-b" }
                        }
                    }
                }),
            )
            .await;
            send_msg(
                &mut s_write,
                json!({"jsonrpc": "2.0", "id": pr["id"], "result": {"stopReason": "end_turn"}}),
            )
            .await;
        });

        let responder = tokio::spawn(async move {
            let mut saw_question = false;
            while let Ok(ev) = events_rx.recv().await {
                match ev {
                    ToolEvent::Approval { .. } => panic!("interaction_ must not emit Approval"),
                    ToolEvent::Question(req) => {
                        saw_question = true;
                        assert_eq!(req.question, "选择重构策略？");
                        assert_eq!(req.options, vec!["方案 A".to_owned(), "方案 B".to_owned()]);
                        req.respond.send(Some("方案 B".into())).unwrap();
                    }
                    _ => {}
                }
            }
            saw_question
        });

        let completion = run_task_over_streams(
            "antigravity",
            "ask",
            dir.path(),
            None,
            access,
            events_tx,
            Duration::from_secs(10),
            c_read,
            c_write,
            Default::default(),
        )
        .await
        .unwrap();
        server.await.unwrap();
        assert!(responder.await.unwrap());
        assert_eq!(completion.text, "chosen-b");
    }

    #[tokio::test]
    async fn terminal_translation_rejects_acp_tools_and_permissions() {
        for method in ["session/request_permission", "session/update"] {
            let (c_read, c_write, s_read, mut s_write) = duplex_pair();
            let (events, _) = async_channel::unbounded();
            let dir = tempfile::tempdir().unwrap();
            let server = tokio::spawn(async move {
                let mut reader = BufReader::new(s_read);
                for result in [
                    json!({"protocolVersion":1}),
                    json!({"sessionId":"translation"}),
                ] {
                    let request = read_msg(&mut reader).await;
                    send_msg(
                        &mut s_write,
                        json!({"jsonrpc":"2.0","id":request["id"],"result":result}),
                    )
                    .await;
                }
                let prompt = read_msg(&mut reader).await;
                assert_eq!(prompt["method"], "session/prompt");
                let mut msg = json!({"jsonrpc":"2.0","method":method,"params":{"update":{"sessionUpdate":"tool_call"}}});
                if method == "session/request_permission" {
                    msg["id"] = json!(42);
                }
                send_msg(&mut s_write, msg).await;
                std::future::pending::<()>().await;
            });
            let (mut live, _) = start_session_over_streams(
                None,
                None,
                "antigravity",
                ExternalAgentConfig::default(),
                dir.path(),
                None,
                c_read,
                c_write,
                Default::default(),
            )
            .await
            .unwrap();
            let result = execute_prompt_turn(
                "antigravity",
                &live.session_id,
                "translate",
                &live.transport,
                &mut live.req_rx,
                &mut live.notif_rx,
                None,
                &events,
                Duration::from_secs(3),
            )
            .await;
            server.abort();
            assert!(matches!(result,Err(message) if message.contains("纯文本生成不允许")));
        }
    }

    #[tokio::test]
    async fn multi_turn_session_reuses_stream_without_reinitializing() {
        let (c_read, c_write, s_read, mut s_write) = duplex_pair();
        let (events_tx, _events_rx) = async_channel::unbounded();
        let access = Arc::new(Mutex::new(AccessMode::AutoApprove));
        let dir = tempfile::tempdir().unwrap();

        let server = tokio::spawn(async move {
            let mut reader = BufReader::new(s_read);
            let init = read_msg(&mut reader).await;
            assert_eq!(init["method"], "initialize");
            send_msg(
                &mut s_write,
                json!({"jsonrpc": "2.0", "id": init["id"], "result": {"protocolVersion": 1}}),
            )
            .await;
            let ns = read_msg(&mut reader).await;
            assert_eq!(ns["method"], "session/new");
            send_msg(
                &mut s_write,
                json!({"jsonrpc": "2.0", "id": ns["id"], "result": {"sessionId": "warm-1"}}),
            )
            .await;

            for expected in ["第一轮问题", "第二轮追问"] {
                let pr = read_msg(&mut reader).await;
                assert_eq!(pr["method"], "session/prompt");
                assert_eq!(pr["params"]["sessionId"], "warm-1");
                assert_eq!(pr["params"]["prompt"][0]["text"], expected);
                send_msg(
                    &mut s_write,
                    json!({
                        "jsonrpc": "2.0",
                        "method": "session/update",
                        "params": {
                            "update": {
                                "sessionUpdate": "agent_message_chunk",
                                "content": { "type": "text", "text": format!("回复:{expected}") }
                            }
                        }
                    }),
                )
                .await;
                send_msg(
                    &mut s_write,
                    json!({"jsonrpc": "2.0", "id": pr["id"], "result": {"stopReason": "end_turn"}}),
                )
                .await;
            }
        });

        let (mut live, resumed) = start_session_over_streams(
            None,
            None,
            "antigravity",
            ExternalAgentConfig::default(),
            dir.path(),
            None,
            c_read,
            c_write,
            Default::default(),
        )
        .await
        .unwrap();
        assert!(!resumed);

        let c1 = live
            .run_turn("第一轮问题", &access, &events_tx, Duration::from_secs(10))
            .await
            .unwrap();
        assert_eq!(c1.text, "回复:第一轮问题");
        assert_eq!(c1.external_session_id.as_deref(), Some("warm-1"));

        let c2 = live
            .run_turn("第二轮追问", &access, &events_tx, Duration::from_secs(10))
            .await
            .unwrap();
        assert_eq!(c2.text, "回复:第二轮追问");
        assert_eq!(c2.external_session_id.as_deref(), Some("warm-1"));
        drop(live);
        server.await.unwrap();
    }

    #[tokio::test]
    async fn resume_and_load_replay_filtering_work_with_clean_fallback() {
        // Case 1: sessionCapabilities.resume succeeds without calling session/new.
        {
            let (c_read, c_write, s_read, mut s_write) = duplex_pair();
            let dir = tempfile::tempdir().unwrap();
            let server = tokio::spawn(async move {
                let mut reader = BufReader::new(s_read);
                let init = read_msg(&mut reader).await;
                send_msg(
                    &mut s_write,
                    json!({
                        "jsonrpc": "2.0",
                        "id": init["id"],
                        "result": {
                            "protocolVersion": 1,
                            "agentCapabilities": {
                                "sessionCapabilities": { "resume": {} }
                            }
                        }
                    }),
                )
                .await;
                let res = read_msg(&mut reader).await;
                assert_eq!(res["method"], "session/resume");
                assert_eq!(res["params"]["sessionId"], "old-sid");
                send_msg(
                    &mut s_write,
                    json!({"jsonrpc": "2.0", "id": res["id"], "result": {}}),
                )
                .await;
            });
            let (live, resumed) = start_session_over_streams(
                None,
                None,
                "antigravity",
                ExternalAgentConfig::default(),
                dir.path(),
                Some("old-sid"),
                c_read,
                c_write,
                Default::default(),
            )
            .await
            .unwrap();
            assert!(resumed);
            assert_eq!(live.session_id, "old-sid");
            drop(live);
            server.await.unwrap();
        }

        // Case 2: session/load drains replayed history updates silently, then live turn runs cleanly.
        {
            let (c_read, c_write, s_read, mut s_write) = duplex_pair();
            let (events_tx, events_rx) = async_channel::unbounded();
            let access = Arc::new(Mutex::new(AccessMode::AutoApprove));
            let dir = tempfile::tempdir().unwrap();
            let server = tokio::spawn(async move {
                let mut reader = BufReader::new(s_read);
                let init = read_msg(&mut reader).await;
                send_msg(
                    &mut s_write,
                    json!({
                        "jsonrpc": "2.0",
                        "id": init["id"],
                        "result": {
                            "protocolVersion": 1,
                            "agentCapabilities": { "loadSession": true }
                        }
                    }),
                )
                .await;
                let load = read_msg(&mut reader).await;
                assert_eq!(load["method"], "session/load");
                send_msg(
                    &mut s_write,
                    json!({
                        "jsonrpc": "2.0",
                        "method": "session/update",
                        "params": {
                            "update": {
                                "sessionUpdate": "agent_message_chunk",
                                "content": { "type": "text", "text": "历史回放内容" }
                            }
                        }
                    }),
                )
                .await;
                send_msg(
                    &mut s_write,
                    json!({"jsonrpc": "2.0", "id": load["id"], "result": {}}),
                )
                .await;
                let pr = read_msg(&mut reader).await;
                send_msg(
                    &mut s_write,
                    json!({
                        "jsonrpc": "2.0",
                        "method": "session/update",
                        "params": {
                            "update": {
                                "sessionUpdate": "agent_message_chunk",
                                "content": { "type": "text", "text": "新回复" }
                            }
                        }
                    }),
                )
                .await;
                send_msg(
                    &mut s_write,
                    json!({"jsonrpc": "2.0", "id": pr["id"], "result": {"stopReason": "end_turn"}}),
                )
                .await;
            });
            let (mut live, resumed) = start_session_over_streams(
                None,
                None,
                "codex",
                ExternalAgentConfig::default(),
                dir.path(),
                Some("load-sid"),
                c_read,
                c_write,
                Default::default(),
            )
            .await
            .unwrap();
            assert!(resumed);
            let comp = live
                .run_turn("继续", &access, &events_tx, Duration::from_secs(10))
                .await
                .unwrap();
            assert_eq!(comp.text, "新回复");
            while let Ok(ev) = events_rx.try_recv() {
                if let ToolEvent::Transcript(blocks) = ev {
                    let s: String = blocks
                        .iter()
                        .filter_map(|b| match b {
                            ContentBlock::Text(t) => Some(t.as_str()),
                            _ => None,
                        })
                        .collect();
                    assert!(!s.contains("历史回放内容"));
                }
            }
            drop(live);
            server.await.unwrap();
        }

        // Case 3: session/resume failure falls back to session/new with resumed == false.
        {
            let (c_read, c_write, s_read, mut s_write) = duplex_pair();
            let dir = tempfile::tempdir().unwrap();
            let server = tokio::spawn(async move {
                let mut reader = BufReader::new(s_read);
                let init = read_msg(&mut reader).await;
                send_msg(
                    &mut s_write,
                    json!({
                        "jsonrpc": "2.0",
                        "id": init["id"],
                        "result": {
                            "protocolVersion": 1,
                            "agentCapabilities": {
                                "sessionCapabilities": { "resume": true }
                            }
                        }
                    }),
                )
                .await;
                let res = read_msg(&mut reader).await;
                assert_eq!(res["method"], "session/resume");
                send_msg(
                    &mut s_write,
                    json!({"jsonrpc": "2.0", "id": res["id"], "error": {"code": -32001, "message": "not found"}}),
                )
                .await;
                let ns = read_msg(&mut reader).await;
                assert_eq!(ns["method"], "session/new");
                send_msg(
                    &mut s_write,
                    json!({"jsonrpc": "2.0", "id": ns["id"], "result": {"sessionId": "fresh-sid"}}),
                )
                .await;
            });
            let (live, resumed) = start_session_over_streams(
                None,
                None,
                "antigravity",
                ExternalAgentConfig::default(),
                dir.path(),
                Some("missing-sid"),
                c_read,
                c_write,
                Default::default(),
            )
            .await
            .unwrap();
            assert!(!resumed);
            assert_eq!(live.session_id, "fresh-sid");
            drop(live);
            server.await.unwrap();
        }
    }

    #[test]
    fn handoff_prompt_handles_empty_and_budget_truncation() {
        assert_eq!(build_handoff_prompt(&[], "你好"), "你好");

        let mut msgs = Vec::new();
        let make = |role, text: String| crate::model::Message {
            checkpoint: false,
            steered: false,
            compacted_at: None,
            display: None,
            quick_replies: vec![],
            thinking_ms: Default::default(),
            blocks: vec![],
            tools: vec![],
            stats: None,
            memory_recall: None,
            images: vec![],
            role,
            text,
            time: chrono::Local::now(),
        };
        msgs.push(make(
            crate::model::Role::User,
            "最初目标：重构登录模块".into(),
        ));
        msgs.push(make(crate::model::Role::Notice, "系统通知应忽略".into()));
        msgs.push(make(crate::model::Role::Agent, "收到，已分析文件".into()));
        let small = build_handoff_prompt(&msgs, "请继续");
        assert!(small.contains("用户: 最初目标：重构登录模块"));
        assert!(small.contains("助手: 收到，已分析文件"));
        assert!(!small.contains("系统通知应忽略"));
        assert!(small.ends_with("[最新用户请求]\n请继续"));

        for i in 0..12 {
            msgs.push(make(
                crate::model::Role::Agent,
                format!("第{i}轮中文输出：{}", "测试内容。".repeat(300)),
            ));
        }
        let big = build_handoff_prompt(&msgs, "最终追问");
        assert!(big.contains("用户: 最初目标：重构登录模块"));
        assert!(big.contains("早期对话已省略"));
        assert!(big.contains("第11轮中文输出"));
        assert!(big.len() <= HANDOFF_BUDGET_BYTES + 200);
    }

    #[tokio::test]
    async fn discover_models_parses_config_options_and_legacy_models() {
        // Case 1: Modern ACP configOptions + session/close.
        {
            let (c_read, c_write, s_read, mut s_write) = duplex_pair();
            let dir = tempfile::tempdir().unwrap();
            let server = tokio::spawn(async move {
                let mut reader = BufReader::new(s_read);
                let init = read_msg(&mut reader).await;
                send_msg(
                    &mut s_write,
                    json!({
                        "jsonrpc": "2.0",
                        "id": init["id"],
                        "result": {
                            "protocolVersion": 1,
                            "agentInfo": { "name": "Antigravity ACP Server", "version": "1.5.14" },
                            "agentCapabilities": { "sessionCapabilities": { "close": {} } }
                        }
                    }),
                )
                .await;
                let ns = read_msg(&mut reader).await;
                assert_eq!(ns["method"], "session/new");
                send_msg(
                    &mut s_write,
                    json!({
                        "jsonrpc": "2.0",
                        "id": ns["id"],
                        "result": {
                            "sessionId": "disc-1",
                            "configOptions": [
                                {
                                    "id": "model",
                                    "category": "model",
                                    "type": "select",
                                    "currentValue": "gemini-4-neon",
                                    "options": [
                                        { "value": "gemini-4-neon", "name": "Gemini 4 Neon" },
                                        { "value": "claude-sonnet-5-5", "name": "Claude Sonnet 5.5" }
                                    ]
                                },
                                {
                                    "id": "thought_level",
                                    "category": "thought_level",
                                    "type": "select",
                                    "currentValue": "high",
                                    "options": [
                                        { "value": "low", "name": "Low" },
                                        { "value": "high", "name": "High" }
                                    ]
                                }
                            ]
                        }
                    }),
                )
                .await;
                let close = read_msg(&mut reader).await;
                assert_eq!(close["method"], "session/close");
                send_msg(
                    &mut s_write,
                    json!({"jsonrpc": "2.0", "id": close["id"], "result": {}}),
                )
                .await;
            });

            let (info, models, default_model) =
                discover_models_over_streams(dir.path(), None, c_read, c_write, Default::default())
                    .await
                    .unwrap();
            server.await.unwrap();
            assert_eq!(info.agent_name.as_deref(), Some("Antigravity ACP Server"));
            assert_eq!(default_model.as_deref(), Some("gemini-4-neon"));
            assert_eq!(models.len(), 2);
            assert_eq!(models[1].id, "claude-sonnet-5-5");
            assert_eq!(models[1].display_name(), "Claude Sonnet 5.5");
        }

        // Case 2: Legacy ACP models.availableModels fallback.
        {
            let (c_read, c_write, s_read, mut s_write) = duplex_pair();
            let dir = tempfile::tempdir().unwrap();
            let server = tokio::spawn(async move {
                let mut reader = BufReader::new(s_read);
                let init = read_msg(&mut reader).await;
                send_msg(
                    &mut s_write,
                    json!({"jsonrpc": "2.0", "id": init["id"], "result": {"protocolVersion": 1}}),
                )
                .await;
                let ns = read_msg(&mut reader).await;
                send_msg(
                    &mut s_write,
                    json!({
                        "jsonrpc": "2.0",
                        "id": ns["id"],
                        "result": {
                            "sessionId": "disc-legacy",
                            "models": {
                                "currentModelId": "o3",
                                "availableModels": [
                                    { "modelId": "o3", "name": "OpenAI o3" },
                                    { "modelId": "gpt-5", "name": "GPT-5" }
                                ]
                            }
                        }
                    }),
                )
                .await;
            });

            let (_, models, default_model) =
                discover_models_over_streams(dir.path(), None, c_read, c_write, Default::default())
                    .await
                    .unwrap();
            server.await.unwrap();
            assert_eq!(default_model.as_deref(), Some("o3"));
            assert_eq!(models.len(), 2);
            assert_eq!(models[0].id, "o3");
            assert_eq!(models[1].id, "gpt-5");
        }
    }

    #[tokio::test]
    async fn apply_preferences_switches_model_before_thinking_and_supports_legacy_fallback() {
        // Case 1: Model switch narrows thought_options (removes xhigh), then Max maps cleanly to high.
        {
            let (c_read, c_write, s_read, mut s_write) = duplex_pair();
            let dir = tempfile::tempdir().unwrap();
            let server = tokio::spawn(async move {
                let mut reader = BufReader::new(s_read);
                let init = read_msg(&mut reader).await;
                send_msg(
                    &mut s_write,
                    json!({"jsonrpc": "2.0", "id": init["id"], "result": {"protocolVersion": 1}}),
                )
                .await;
                let ns = read_msg(&mut reader).await;
                send_msg(
                    &mut s_write,
                    json!({
                        "jsonrpc": "2.0",
                        "id": ns["id"],
                        "result": {
                            "sessionId": "pref-1",
                            "configOptions": [
                                {
                                    "id": "model",
                                    "category": "model",
                                    "currentValue": "gemini-4-neon",
                                    "options": [
                                        { "value": "gemini-4-neon", "name": "Gemini 4 Neon" },
                                        { "value": "claude-sonnet-5-5", "name": "Claude Sonnet 5.5" }
                                    ]
                                },
                                {
                                    "id": "thought_level",
                                    "category": "thought_level",
                                    "currentValue": "medium",
                                    "options": [
                                        { "value": "low" },
                                        { "value": "medium" },
                                        { "value": "high" },
                                        { "value": "xhigh" }
                                    ]
                                }
                            ]
                        }
                    }),
                )
                .await;

                let set_model = read_msg(&mut reader).await;
                assert_eq!(set_model["method"], "session/set_config_option");
                assert_eq!(set_model["params"]["configId"], "model");
                assert_eq!(set_model["params"]["value"], "claude-sonnet-5-5");
                send_msg(
                    &mut s_write,
                    json!({
                        "jsonrpc": "2.0",
                        "id": set_model["id"],
                        "result": {
                            "configOptions": [
                                { "id": "model", "category": "model", "currentValue": "claude-sonnet-5-5", "options": [] },
                                {
                                    "id": "thought_level",
                                    "category": "thought_level",
                                    "currentValue": "medium",
                                    "options": [{ "value": "low" }, { "value": "medium" }, { "value": "high" }]
                                }
                            ]
                        }
                    }),
                )
                .await;

                let set_thought = read_msg(&mut reader).await;
                assert_eq!(set_thought["method"], "session/set_config_option");
                assert_eq!(set_thought["params"]["configId"], "thought_level");
                assert_eq!(set_thought["params"]["value"], "high");
                send_msg(
                    &mut s_write,
                    json!({
                        "jsonrpc": "2.0",
                        "id": set_thought["id"],
                        "result": {
                            "configOptions": [
                                { "id": "thought_level", "category": "thought_level", "currentValue": "high", "options": [] }
                            ]
                        }
                    }),
                )
                .await;
            });

            let (mut live, _) = start_session_over_streams(
                None,
                None,
                "antigravity",
                ExternalAgentConfig::default(),
                dir.path(),
                None,
                c_read,
                c_write,
                Default::default(),
            )
            .await
            .unwrap();
            apply_session_preferences(
                &mut live,
                Some("claude-sonnet-5-5"),
                crate::provider::Thinking::Max,
            )
            .await
            .unwrap();
            assert_eq!(
                live.config_state.current_model.as_deref(),
                Some("claude-sonnet-5-5")
            );
            assert_eq!(live.config_state.current_thought.as_deref(), Some("high"));
            drop(live);
            server.await.unwrap();
        }

        // Case 2: Fallback to session/set_model when session/set_config_option returns -32601.
        {
            let (c_read, c_write, s_read, mut s_write) = duplex_pair();
            let dir = tempfile::tempdir().unwrap();
            let server = tokio::spawn(async move {
                let mut reader = BufReader::new(s_read);
                let init = read_msg(&mut reader).await;
                send_msg(
                    &mut s_write,
                    json!({"jsonrpc": "2.0", "id": init["id"], "result": {"protocolVersion": 1}}),
                )
                .await;
                let ns = read_msg(&mut reader).await;
                send_msg(
                    &mut s_write,
                    json!({"jsonrpc": "2.0", "id": ns["id"], "result": {"sessionId": "pref-2"}}),
                )
                .await;
                let first = read_msg(&mut reader).await;
                assert_eq!(first["method"], "session/set_config_option");
                send_msg(
                    &mut s_write,
                    json!({"jsonrpc": "2.0", "id": first["id"], "error": {"code": -32601, "message": "Method not found"}}),
                )
                .await;
                let fallback = read_msg(&mut reader).await;
                assert_eq!(fallback["method"], "session/set_model");
                assert_eq!(fallback["params"]["modelId"], "gpt-5");
                send_msg(
                    &mut s_write,
                    json!({"jsonrpc": "2.0", "id": fallback["id"], "result": {}}),
                )
                .await;
            });

            let (mut live, _) = start_session_over_streams(
                None,
                None,
                "codex",
                ExternalAgentConfig::default(),
                dir.path(),
                None,
                c_read,
                c_write,
                Default::default(),
            )
            .await
            .unwrap();
            apply_session_preferences(&mut live, Some("gpt-5"), crate::provider::Thinking::Default)
                .await
                .unwrap();
            assert_eq!(live.config_state.current_model.as_deref(), Some("gpt-5"));
            drop(live);
            server.await.unwrap();
        }
    }

    #[test]
    fn windows_verbatim_prefix_is_stripped_from_cwd() {
        assert_eq!(
            gpui_glint::paths::normalize_windows_verbatim_path(r"\\?\D:\Workspace\agentspace"),
            r"D:\Workspace\agentspace"
        );
        assert_eq!(
            gpui_glint::paths::normalize_windows_verbatim_path(r"\\?\UNC\server\share\repo"),
            r"\\server\share\repo"
        );
        assert_eq!(
            gpui_glint::paths::normalize_windows_verbatim_path(r"\\?\unc\server\share\repo"),
            r"\\server\share\repo"
        );
        assert_eq!(
            gpui_glint::paths::normalize_windows_verbatim_path(r"D:\Workspace\agentspace"),
            r"D:\Workspace\agentspace"
        );
    }

    #[tokio::test]
    async fn establish_session_strips_windows_verbatim_prefix_in_rpc_cwd() {
        let (c_read, c_write, s_read, mut s_write) = duplex_pair();
        let (events_tx, _events_rx) = async_channel::unbounded();
        let access = Arc::new(Mutex::new(AccessMode::AutoApprove));

        let server = tokio::spawn(async move {
            let mut reader = BufReader::new(s_read);
            let init = read_msg(&mut reader).await;
            send_msg(
                &mut s_write,
                json!({"jsonrpc": "2.0", "id": init["id"], "result": {"protocolVersion": 1}}),
            )
            .await;
            let ns = read_msg(&mut reader).await;
            assert_eq!(ns["method"], "session/new");
            assert_eq!(ns["params"]["cwd"], r"D:\Workspace\agentspace");
            send_msg(
                &mut s_write,
                json!({"jsonrpc": "2.0", "id": ns["id"], "result": {"sessionId": "s-cwd"}}),
            )
            .await;
            let pr = read_msg(&mut reader).await;
            send_msg(
                &mut s_write,
                json!({"jsonrpc": "2.0", "id": pr["id"], "result": {"stopReason": "end_turn"}}),
            )
            .await;
        });

        let verbatim = Path::new(r"\\?\D:\Workspace\agentspace");
        let completion = run_task_over_streams(
            "antigravity",
            "hi",
            verbatim,
            None,
            access,
            events_tx,
            Duration::from_secs(10),
            c_read,
            c_write,
            Default::default(),
        )
        .await
        .unwrap();
        server.await.unwrap();
        assert_eq!(completion.external_session_id.as_deref(), Some("s-cwd"));
    }

    #[tokio::test]
    #[ignore = "requires local agy CLI installed"]
    async fn local_agy_acp_passive_probe() {
        let cfg = ExternalAgentConfig {
            command: "agy".into(),
            args: vec!["acp".into()],
            ..Default::default()
        };
        let info = probe(&cfg, None).await.unwrap();
        assert!(info.protocol_version >= 1);
        assert!(info.agent_name.is_some());
    }
