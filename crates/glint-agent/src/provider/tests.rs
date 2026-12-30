    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;

    #[test]
    fn response_timeout_defaults_for_old_configs_and_round_trips() {
        let mut value = serde_json::to_value(Config::default()).unwrap();
        value
            .as_object_mut()
            .unwrap()
            .remove("response_timeout_seconds");
        let mut config: Config = serde_json::from_value(value).unwrap();
        assert_eq!(config.response_timeout_seconds, 180);
        config.response_timeout_seconds = 600;
        let restored: Config =
            serde_json::from_slice(&serde_json::to_vec(&config).unwrap()).unwrap();
        assert_eq!(restored.response_timeout_seconds, 600);
        for invalid in [0, 86401, u64::MAX] {
            config.response_timeout_seconds = invalid;
            assert!(config.validate().unwrap_err().contains("响应空闲超时"));
        }
    }

    #[test]
    fn max_output_tokens_defaults_validates_and_controls_request_body() {
        let mut value = serde_json::to_value(Config::default()).unwrap();
        value.as_object_mut().unwrap().remove("max_output_tokens");
        let mut config: Config = serde_json::from_value(value).unwrap();
        assert_eq!(config.max_output_tokens, None);
        config.max_output_tokens = Some(16384);
        let restored: Config =
            serde_json::from_slice(&serde_json::to_vec(&config).unwrap()).unwrap();
        assert_eq!(restored.max_output_tokens, Some(16384));
        for invalid in [0, 1_000_001] {
            config.max_output_tokens = Some(invalid);
            assert!(config.validate().unwrap_err().contains("最大输出 token"));
        }

        // OpenAI omits max_tokens when unset and sends it when configured.
        for (limit, expected) in [(None, None), (Some(16384), Some(json!(16384)))] {
            let (base_url, server) = server(
                "200 OK",
                r#"{"choices":[{"message":{"content":"ok"},"finish_reason":"stop"}]}"#,
            );
            let cfg = Config {
                base_url,
                model: "test-model".into(),
                protocol: Protocol::OpenAi,
                max_output_tokens: limit,
                ..Default::default()
            };
            let request = Request::start(
                cfg,
                "test-only-key".into(),
                vec![json!({"role":"user","content":"hi"})],
                Thinking::Default,
            )
            .unwrap();
            assert_eq!(runtime().unwrap().block_on(request.response()).unwrap().text, "ok");
            let body = server.join().unwrap();
            assert_eq!(body.get("max_tokens"), expected.as_ref());
        }

        // Anthropic overrides default 32768 thinking ceiling when max_output_tokens is set.
        let (base_url, server) = server_for(
            "post /v1/messages ",
            "200 OK",
            r#"{"content":[{"type":"text","text":"ok"}],"stop_reason":"end_turn"}"#,
        );
        let cfg = Config {
            base_url,
            model: "deepseek-flash".into(),
            protocol: Protocol::Anthropic,
            max_output_tokens: Some(65536),
            ..Default::default()
        };
        let request = Request::start(
            cfg,
            "test-only-key".into(),
            vec![json!({"role":"user","content":"hi"})],
            Thinking::High,
        )
        .unwrap();
        assert_eq!(runtime().unwrap().block_on(request.response()).unwrap().text, "ok");
        let body = server.join().unwrap();
        assert_eq!(body["max_tokens"], json!(65536));
    }

    #[test]
    fn non_streaming_openai_preserves_reasoning_and_surfaces_stop_usage() {
        let (base_url, handle) = server(
            "200 OK",
            r#"{"choices":[{"message":{"reasoning":"thought","content":"answer"},"finish_reason":"stop"}]}"#,
        );
        let cfg = Config {
            base_url,
            model: "test-model".into(),
            protocol: Protocol::OpenAi,
            ..Default::default()
        };
        let request = Request::start(
            cfg,
            "test-only-key".into(),
            vec![json!({"role":"user","content":"hi"})],
            Thinking::Default,
        )
        .unwrap();
        let reply = runtime().unwrap().block_on(request.response()).unwrap();
        assert_eq!(reply.reasoning, "thought");
        assert!(
            matches!(&reply.blocks[..], [crate::generation::ContentBlock::Thinking(t), crate::generation::ContentBlock::Text(a)] if t == "thought" && a == "answer")
        );
        handle.join().unwrap();

        let (base_url, handle) = server(
            "200 OK",
            r#"{"choices":[{"message":{"content":"partial"},"finish_reason":"length"}],"usage":{"prompt_tokens":1200,"completion_tokens":42,"completion_tokens_details":{"reasoning_tokens":30}}}"#,
        );
        let cfg = Config {
            base_url,
            model: "test-model".into(),
            protocol: Protocol::OpenAi,
            ..Default::default()
        };
        let request = Request::start(
            cfg,
            "test-only-key".into(),
            vec![json!({"role":"user","content":"hi"})],
            Thinking::Default,
        )
        .unwrap();
        let error = runtime().unwrap().block_on(request.response()).unwrap_err();
        assert!(error.contains("结束原因：length"), "{error}");
        assert!(error.contains("输入 1200"), "{error}");
        assert!(error.contains("输出 42（含思考 30）"), "{error}");
        handle.join().unwrap();
    }

    #[test]
    fn deepseek_balance_endpoint_and_fetch_work_for_both_protocols() {
        for base in [
            "https://api.deepseek.com",
            "https://api.deepseek.com/v1",
            "https://api.deepseek.com/anthropic",
            "https://api.deepseek.com/anthropic/v1/",
        ] {
            let cfg = Config {
                base_url: base.into(),
                protocol: Protocol::Anthropic,
                ..Default::default()
            };
            assert!(cfg.is_deepseek(), "{base}");
            assert_eq!(
                cfg.deepseek_balance_endpoint().unwrap().unwrap().as_str(),
                "https://api.deepseek.com/user/balance"
            );
        }
        let non_ds = Config {
            base_url: "https://api.openai.com/v1".into(),
            ..Default::default()
        };
        assert!(!non_ds.is_deepseek());
        assert_eq!(non_ds.deepseek_balance_endpoint().unwrap(), None);

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            for (status, body) in [
                (
                    "200 OK",
                    r#"{"is_available":true,"balance_infos":[{"currency":"CNY","total_balance":"110.00","granted_balance":"10.00","topped_up_balance":"100.00"}]}"#,
                ),
                (
                    "401 Unauthorized",
                    r#"{"error":{"message":"invalid key sk-ds-secret"}}"#,
                ),
            ] {
                let (mut socket, _) = listener.accept().unwrap();
                socket.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
                let mut buf = [0u8; 4096];
                let n = socket.read(&mut buf).unwrap();
                let req = String::from_utf8_lossy(&buf[..n]);
                assert!(
                    req.starts_with("GET /user/balance HTTP/1.1"),
                    "unexpected request: {req}"
                );
                assert!(req.to_ascii_lowercase().contains("authorization: bearer sk-ds-secret"));
                write!(
                    socket,
                    "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                )
                .unwrap();
            }
        });
        let cfg = Config {
            base_url: format!("http://{addr}/anthropic"),
            protocol: Protocol::Anthropic,
            discovery_id: Some("deepseek".into()),
            ..Default::default()
        };
        let balance = runtime()
            .unwrap()
            .block_on(fetch_deepseek_balance(cfg.clone(), "sk-ds-secret".into()))
            .unwrap();
        assert!(balance.is_available);
        assert_eq!(balance.compact_total().as_deref(), Some("¥110.00"));
        assert!(balance.summary().contains("可用"));
        assert!(balance.summary().contains("充值 ¥100.00"));
        assert!(balance.summary().contains("赠金 ¥10.00"));

        let err = runtime()
            .unwrap()
            .block_on(fetch_deepseek_balance(cfg, "sk-ds-secret".into()))
            .unwrap_err();
        assert!(!err.contains("sk-ds-secret"), "{err}");
        server.join().unwrap();
    }

    #[test]
    fn retry_reuses_one_tcp_connection_and_stops_on_exhausted_quota() {
        use std::io::{BufRead, BufReader};
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let config = Config {
            base_url: format!("http://{}/v1", listener.local_addr().unwrap()),
            response_timeout_seconds: 2,
            ..Default::default()
        };
        let server = std::thread::spawn(move || {
            let (socket, _) = listener.accept().unwrap();
            socket
                .set_read_timeout(Some(Duration::from_secs(3)))
                .unwrap();
            let mut reader = BufReader::new(socket);
            for body in ["{}", r#"{"error":{"code":"insufficient_quota"}}"#] {
                let mut len = None;
                loop {
                    let mut line = String::new();
                    assert_ne!(reader.read_line(&mut line).unwrap(), 0);
                    if line == "\r\n" {
                        break;
                    }
                    if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                        len = Some(value.trim().parse::<usize>().unwrap());
                    }
                }
                reader.read_exact(&mut vec![0; len.unwrap()]).unwrap();
                write!(reader.get_mut(), "HTTP/1.1 429 Too Many Requests\r\nRetry-After: 0\r\nContent-Length: {}\r\n\r\n{body}", body.len()).unwrap();
            }
        });
        let error = runtime()
            .unwrap()
            .block_on(complete(
                config,
                String::new(),
                vec![json!({"role":"user","content":"hi"})],
                Thinking::Off,
                None,
                Default::default(),
            ))
            .unwrap_err();
        server.join().unwrap();
        assert!(error.contains("额度已用尽"), "{error}");
    }

    #[test]
    fn configured_response_timeout_stops_a_stalled_stream() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base_url = format!("http://{}/v1", listener.local_addr().unwrap());
        let (release, wait) = std::sync::mpsc::channel::<()>();
        let server = std::thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            socket
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let mut request = [0; 4096];
            assert!(socket.read(&mut request).unwrap() > 0);
            socket.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n").unwrap();
            socket.flush().unwrap();
            wait.recv_timeout(Duration::from_secs(5)).unwrap();
        });
        let result = runtime().unwrap().block_on(async {
            let config = Config {
                base_url,
                response_timeout_seconds: 1,
                ..Default::default()
            };
            single_request(
                &transport::client(&config).await.unwrap(),
                &config,
                "",
                &[json!({"role":"user","content":"think"})],
                Thinking::High,
                None,
                true,
                &[],
            )
            .await
        });
        release.send(()).unwrap();
        server.join().unwrap();
        assert!(result.unwrap_err().to_string().contains("等待后续数据超时"));
    }

    fn check_reasoning_stream(duration: Duration) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base_url = format!("http://{}/v1", listener.local_addr().unwrap());
        let server = std::thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            socket
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let mut headers = Vec::new();
            while !headers.ends_with(b"\r\n\r\n") {
                let mut byte = [0];
                socket.read_exact(&mut byte).unwrap();
                headers.push(byte[0]);
            }
            let headers = String::from_utf8(headers).unwrap().to_lowercase();
            let length: usize = headers
                .lines()
                .find_map(|line| line.strip_prefix("content-length: "))
                .unwrap()
                .trim()
                .parse()
                .unwrap();
            socket.read_exact(&mut vec![0; length]).unwrap();
            socket.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n").unwrap();
            let started = std::time::Instant::now();
            while started.elapsed() < duration {
                socket.write_all(b"data: {\"choices\":[{\"delta\":{\"reasoning_content\":\"thinking \"}}]}\n\n").unwrap();
                socket.flush().unwrap();
                std::thread::sleep(
                    (duration - started.elapsed().min(duration)).min(Duration::from_secs(1)),
                );
            }
            socket.write_all(b"data: {\"choices\":[{\"delta\":{\"content\":\"done\"},\"finish_reason\":\"stop\"}]}\n\ndata: [DONE]\n\n").unwrap();
        });
        let reply = runtime()
            .unwrap()
            .block_on(async {
                let config = Config {
                    base_url,
                    model: "test-model".into(),
                    ..Default::default()
                };
                single_request(
                    &transport::client(&config).await.unwrap(),
                    &config,
                    "test-only-key",
                    &[json!({"role":"user","content":"think"})],
                    Thinking::High,
                    None,
                    true,
                    &[],
                )
                .await
            })
            .unwrap();
        assert_eq!(reply.text, "done");
        assert!(reply.reasoning.starts_with("thinking "));
        server.join().unwrap();
    }

    #[test]
    fn provider_stream_preserves_reasoning_and_final_answer() {
        check_reasoning_stream(Duration::from_millis(50));
    }

    #[test]
    #[ignore = "takes 121 seconds to cross the former HTTP total timeout"]
    fn provider_reasoning_stream_survives_former_total_timeout() {
        check_reasoning_stream(Duration::from_secs(121));
    }

    #[test]
    fn sqlite_keys_survive_restart_stay_out_of_metadata_and_clear_without_keychain() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("providers.json");
        let mut config = Config {
            enabled: true,
            model: "test-model".into(),
            models: vec!["test-model".into()],
            credential_store: Some(path.clone()),
            ..Default::default()
        };
        let mut catalog = crate::provider_catalog::ProviderCatalog::load(&path, &[]).unwrap();
        config.save_key("sqlite-test-secret-only").unwrap();
        catalog.upsert(config.clone());
        catalog.activate(config.id, config.model.clone()).unwrap();
        catalog.save(&path).unwrap();
        let restored = crate::provider_catalog::ProviderCatalog::load(&path, &[]).unwrap();
        let current = restored.current();
        assert_eq!(current.key().unwrap(), "sqlite-test-secret-only");
        let metadata = serde_json::to_string(&restored).unwrap();
        assert!(!metadata.contains("sqlite-test-secret-only"));
        assert!(!metadata.contains("credential_store"));
        let db = crate::database::open(&path).unwrap();
        let payload: String = db
            .query_row(
                "SELECT payload FROM providers WHERE id=?1",
                [config.id.to_string()],
                |row| row.get(0),
            )
            .unwrap();
        assert!(!payload.contains("sqlite-test-secret-only"));
        let stored: String = db
            .query_row(
                "SELECT secret FROM provider_secrets WHERE credential_id=?1",
                [config.credential_id.to_string()],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(stored, "sqlite-test-secret-only");
        config.save_key("replacement-test-secret").unwrap();
        assert_eq!(current.key().unwrap(), "replacement-test-secret");
        let other = tempfile::tempdir().unwrap();
        config.credential_store = Some(other.path().join("providers.json"));
        assert_eq!(config.key().unwrap(), "");
        current.remove_key().unwrap();
        assert_eq!(current.key().unwrap(), "");
        current.remove_key().unwrap();
    }

    #[test]
    fn environment_auth_does_not_fall_back_to_saved_sqlite_keys() {
        let directory = tempfile::tempdir().unwrap();
        let mut config = Config {
            credential_store: Some(directory.path().join("providers.json")),
            ..Default::default()
        };
        config.save_key("saved-test-secret").unwrap();
        config.api_key_env = Some(format!("GLINT_MISSING_KEY_{}", Uuid::new_v4().simple()));
        assert!(config.key().is_err());
        config.api_key_env = None;
        assert_eq!(config.key().unwrap(), "saved-test-secret");
    }

    #[test]
    fn malformed_streamed_calls_are_repaired_without_replaying_successful_tools_and_retries_are_bounded()
     {
        for anthropic in [false, true] {
            for keep_failing in [false, true] {
                let directory = tempfile::tempdir().unwrap();
                let listener = TcpListener::bind("127.0.0.1:0").unwrap();
                listener.set_nonblocking(true).unwrap();
                let base_url = format!("http://{}/v1", listener.local_addr().unwrap());
                let server = std::thread::spawn(move || {
                    let mut requests = Vec::new();
                    for round in 0..3 {
                        let deadline = std::time::Instant::now() + Duration::from_secs(10);
                        let mut socket = loop {
                            match listener.accept() {
                                Ok((socket, _)) => break socket,
                                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                                    assert!(
                                        std::time::Instant::now() < deadline,
                                        "missing retry request"
                                    );
                                    std::thread::sleep(Duration::from_millis(10));
                                }
                                Err(e) => panic!("{e}"),
                            }
                        };
                        // macOS inherits O_NONBLOCK on sockets accepted from this listener.
                        socket.set_nonblocking(false).unwrap();
                        socket
                            .set_read_timeout(Some(Duration::from_secs(5)))
                            .unwrap();
                        let mut bytes = Vec::new();
                        let offset = loop {
                            let mut byte = [0];
                            socket.read_exact(&mut byte).unwrap();
                            bytes.push(byte[0]);
                            if bytes.ends_with(b"\r\n\r\n") {
                                break bytes.len();
                            }
                        };
                        let headers = String::from_utf8_lossy(&bytes).to_lowercase();
                        let length: usize = headers
                            .lines()
                            .find_map(|l| l.strip_prefix("content-length: "))
                            .unwrap()
                            .trim()
                            .parse()
                            .unwrap();
                        bytes.resize(offset + length, 0);
                        socket.read_exact(&mut bytes[offset..]).unwrap();
                        requests.push(serde_json::from_slice::<Value>(&bytes[offset..]).unwrap());
                        let mut calls = Vec::new();
                        if round == 0 {
                            calls.push(("good".to_owned(),"todo_write",json!({"todos":[{"content":"keep previous work","status":"completed"}]}).to_string()));
                        }
                        if keep_failing || round == 0 {
                            calls.push((
                                format!("bad-{round}"),
                                "run_command",
                                "{\"program\":\"sh\"".into(),
                            ));
                        } else if round == 1 {
                            calls.push(("corrected".into(), "todo_read", "{}".into()));
                        }
                        let mut events = Vec::new();
                        if anthropic {
                            for (index, (id, name, args)) in calls.iter().enumerate() {
                                events.push(json!({"type":"content_block_start","index":index,"content_block":{"type":"tool_use","id":id,"name":name,"input":{}}}));
                                events.push(json!({"type":"content_block_delta","index":index,"delta":{"partial_json":args}}));
                            }
                            if calls.is_empty() {
                                events.push(json!({"type":"content_block_start","index":0,"content_block":{"type":"text","text":""}}));
                            }
                            if calls.is_empty() {
                                events.push(json!({"type":"content_block_delta","index":0,"delta":{"text":"done"}}));
                            }
                            events.push(json!({"type":"message_delta","delta":{"stop_reason":if calls.is_empty(){"end_turn"}else{"tool_use"}}}));
                            events.push(json!({"type":"message_stop"}));
                        } else {
                            let delta = if calls.is_empty() {
                                json!({"content":"done"})
                            } else {
                                json!({"tool_calls":calls.iter().enumerate().map(|(index,(id,name,args))|json!({"index":index,"id":id,"type":"function","function":{"name":name,"arguments":args}})).collect::<Vec<_>>()})
                            };
                            events.push(json!({"choices":[{"delta":delta,"finish_reason":if calls.is_empty(){"stop"}else{"tool_calls"}}]}));
                        }
                        let body = events
                            .iter()
                            .map(|event| format!("data: {event}\n\n"))
                            .collect::<String>();
                        write!(socket,"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len()).unwrap();
                    }
                    requests
                });
                let config = Config {
                    base_url,
                    model: "test-model".into(),
                    protocol: if anthropic {
                        Protocol::Anthropic
                    } else {
                        Protocol::OpenAi
                    },
                    ..Default::default()
                };
                let (events, receiver) = async_channel::unbounded();
                let context = crate::tools::ToolContext {
                    agentspace: None,
                    delegation: Default::default(),
                    subagents: Default::default(),
                    todos: Default::default(),
                    steering: None,
                    registry: Default::default(),
                    skills: std::sync::Arc::new(crate::skills::Catalog::empty(
                        directory.path().join("sessions.json"),
                    )),
                    memory: crate::memory::Repository::new(directory.path().join("sessions.json")),
                    access: std::sync::Arc::new(std::sync::Mutex::new(
                        crate::tools::AccessMode::Ask,
                    )),
                    root: Some(directory.path().into()),
                    schedules: std::sync::Arc::new(std::sync::Mutex::new(
                        crate::schedules::ScheduleStore::open(
                            directory.path().join("schedules.json"),
                        )
                        .unwrap(),
                    )),
                    provider_id: config.id,
                    model: config.model.clone(),
                    events,
                    recall: None,
                    session_id: None,
                    changes: Default::default(),
                    trajectory: Default::default(),
                    trajectory_depth: 0,
                };
                let result = runtime().unwrap().block_on(complete(
                    config,
                    "test-only-key".into(),
                    vec![json!({"role":"user","content":"test"})],
                    Thinking::Off,
                    Some(context.clone()),
                    crate::model::ToolBudgetSettings::default(),
                ));
                if keep_failing {
                    assert!(result.unwrap_err().contains("自动修正两次"));
                } else {
                    let reply = result.unwrap();
                    assert_eq!(reply.text, "done");
                    assert_eq!(reply.tool_records.len(), 3);
                    assert_eq!(reply.tool_records.iter().filter(|r| r.success).count(), 2);
                }
                let mut started = Vec::new();
                let mut rejected = 0;
                while let Ok(event) = receiver.try_recv() {
                    match event {
                        crate::tools::ToolEvent::Started(call) => started.push(call.id),
                        crate::tools::ToolEvent::Completed(record)
                            if record.call.id.starts_with("bad-") =>
                        {
                            assert!(!record.success);
                            assert!(record.result.starts_with("未执行："));
                            rejected += 1;
                        }
                        crate::tools::ToolEvent::Approval { .. } => {
                            panic!("invalid tool reached approval")
                        }
                        _ => {}
                    }
                }
                assert_eq!(
                    started,
                    if keep_failing {
                        vec!["good"]
                    } else {
                        vec!["good", "corrected"]
                    }
                );
                assert_eq!(rejected, if keep_failing { 3 } else { 1 });
                assert_eq!(context.todos.lock().unwrap().len(), 1);
                let requests = server.join().unwrap();
                assert_eq!(requests.len(), 3);
                let messages = requests[1]["messages"].as_array().unwrap();
                if anthropic {
                    let results = messages.last().unwrap()["content"].as_array().unwrap();
                    assert_eq!(results[0]["tool_use_id"], "good");
                    assert_eq!(results[0]["is_error"], false);
                    assert_eq!(results[1]["tool_use_id"], "bad-0");
                    assert_eq!(results[1]["is_error"], true);
                } else {
                    let results: Vec<_> = messages.iter().filter(|m| m["role"] == "tool").collect();
                    assert_eq!(results.len(), 2);
                    assert_eq!(results[0]["tool_call_id"], "good");
                    assert_eq!(results[1]["tool_call_id"], "bad-0");
                    assert!(
                        results[1]["content"]
                            .as_str()
                            .unwrap()
                            .starts_with("未执行：")
                    );
                }
            }
        }
    }

    #[test]
    fn model_catalog_keeps_real_window_metadata_and_manual_limits_round_trip() {
        let (url, server) = server_for(
            "get /v1/models ",
            "200 OK",
            r#"{"data":[{"id":"a","context_window":1048576},{"id":"b","context_length":128000},{"id":"unknown"}]}"#,
        );
        let mut config = Config {
            base_url: url,
            ..Default::default()
        };
        let models = runtime()
            .unwrap()
            .block_on(list_model_catalog(config.clone(), "test-only-key".into()))
            .unwrap();
        assert_eq!(models.context_windows["a"], 1048576);
        assert_eq!(models.context_windows["b"], 128000);
        assert!(!models.context_windows.contains_key("unknown"));
        config.model_context_windows = models.context_windows;
        config.context_window_overrides.insert("a".into(), 500000);
        let loaded: Config =
            serde_json::from_str(&serde_json::to_string(&config).unwrap()).unwrap();
        assert_eq!(loaded.context_window_overrides["a"], 500000);
        assert_eq!(loaded.model_context_windows["a"], 1048576);
        server.join().unwrap();
    }

    #[test]
    fn thinking_levels_use_the_documented_protocol_fields() {
        let mut body = json!({"max_tokens": 8192});
        Thinking::Default.apply(&mut body, Protocol::Anthropic);
        assert!(body.get("thinking").is_none());

        let mut body = json!({"max_tokens": 8192});
        Thinking::Off.apply(&mut body, Protocol::Anthropic);
        assert_eq!(body["thinking"], json!({"type": "disabled"}));
        assert_eq!(body["max_tokens"], 8192);

        let mut body = json!({"max_tokens": 8192});
        Thinking::High.apply(&mut body, Protocol::Anthropic);
        assert_eq!(body["thinking"], json!({"type": "enabled"}));
        assert_eq!(body["output_config"], json!({"effort": "high"}));
        assert_eq!(body["max_tokens"], 32768);

        let mut body = json!({});
        Thinking::Max.apply(&mut body, Protocol::OpenAi);
        assert_eq!(
            body["thinking"],
            json!({"type": "enabled", "reasoning_effort": "max"})
        );

        let mut body = json!({});
        Thinking::Off.apply(&mut body, Protocol::OpenAi);
        assert_eq!(
            body["thinking"],
            json!({"type": "disabled", "reasoning_effort": "none"})
        );

        assert_eq!(Thinking::from_value("off"), Thinking::Off);
        assert_eq!(Thinking::from_value("max"), Thinking::Max);
        assert_eq!(Thinking::from_value("unknown"), Thinking::Default);
    }

    #[test]
    fn saved_configuration_wins_over_environment_discovery() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("provider.json");
        let config = Config {
            enabled: false,
            name: "My provider".into(),
            ..Config::default()
        };
        config.save(&path).unwrap();
        let loaded = Config::load(&path).unwrap();
        assert_eq!(loaded.name, "My provider");
        assert!(!loaded.enabled);
        assert_eq!(loaded.credential_id, config.credential_id);
    }

    #[test]
    fn endpoint_preserves_prefix_and_rejects_embedded_credentials() {
        let mut config = Config::default();
        config.base_url = "http://localhost:11434/v1/".into();
        assert_eq!(
            config.endpoint().unwrap().as_str(),
            "http://localhost:11434/v1/chat/completions"
        );
        config.base_url = "https://user:secret@example.com/v1".into();
        assert!(config.endpoint().is_err());
    }

    fn server(status: &str, body: &'static str) -> (String, std::thread::JoinHandle<Value>) {
        server_for("post /v1/chat/completions ", status, body)
    }

    #[test]
    fn deepseek_default_reasoning_has_answer_headroom_and_budget_failures_are_specific() {
        for thinking in [Thinking::Default, Thinking::Off] {
            let (base_url, server) = server_for(
                "post /v1/messages ",
                "200 OK",
                r#"{"content":[{"type":"thinking","thinking":"reasoning only"}],"stop_reason":"max_tokens"}"#,
            );
            let config = Config {
                base_url,
                model: "deepseek-flash".into(),
                protocol: Protocol::Anthropic,
                ..Default::default()
            };
            let request = Request::start(
                config,
                "test-only-key".into(),
                vec![json!({"role":"user","content":"Create a page"})],
                thinking,
            )
            .unwrap();
            let error = runtime().unwrap().block_on(request.response()).unwrap_err();
            assert!(error.contains("token 上限"));
            let body = server.join().unwrap();
            assert_eq!(
                body["max_tokens"],
                if thinking == Thinking::Off {
                    8192
                } else {
                    32768
                }
            );
        }
    }

    fn server_for(
        expected: &'static str,
        status: &str,
        body: &'static str,
    ) -> (String, std::thread::JoinHandle<Value>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/v1", listener.local_addr().unwrap());
        let status = status.to_owned();
        let handle = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let mut bytes = Vec::new();
            let offset;
            loop {
                let mut buffer = [0u8; 1024];
                let count = stream.read(&mut buffer).unwrap();
                assert!(count > 0);
                bytes.extend_from_slice(&buffer[..count]);
                if let Some(index) = bytes.windows(4).position(|w| w == b"\r\n\r\n") {
                    offset = index + 4;
                    break;
                }
            }
            let headers = String::from_utf8_lossy(&bytes[..offset]).to_lowercase();
            assert!(headers.starts_with(expected));
            if expected.contains("messages") {
                assert!(headers.contains("x-api-key: test-only-key"));
                assert!(headers.contains("anthropic-version: 2023-06-01"));
            } else {
                assert!(headers.contains("authorization: bearer test-only-key"));
            }
            let length: usize = headers
                .lines()
                .find_map(|line| line.strip_prefix("content-length: "))
                .unwrap_or("0")
                .trim()
                .parse()
                .unwrap();
            while bytes.len() < offset + length {
                let mut buffer = [0u8; 1024];
                let count = stream.read(&mut buffer).unwrap();
                assert!(count > 0);
                bytes.extend_from_slice(&buffer[..count]);
            }
            write!(stream, "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
            if length == 0 {
                Value::Null
            } else {
                serde_json::from_slice(&bytes[offset..offset + length]).unwrap()
            }
        });
        (url, handle)
    }

    #[test]
    fn both_protocols_execute_tools_and_return_matching_results_to_the_model() {
        for deliver_recall in [false, true] {
            for anthropic in [false, true] {
                let directory = tempfile::tempdir().unwrap();
                let listener = TcpListener::bind("127.0.0.1:0").unwrap();
                let base_url = format!("http://{}/v1", listener.local_addr().unwrap());
                let (recall_sender, recall_receiver) = async_channel::bounded(1);
                let (steering_sender, steering_receiver) = async_channel::unbounded();
                let server = std::thread::spawn(move || {
                    for round in 0..2 {
                        let (mut stream, _) = listener.accept().unwrap();
                        stream
                            .set_read_timeout(Some(Duration::from_secs(5)))
                            .unwrap();
                        let mut bytes = Vec::new();
                        let offset = loop {
                            let mut byte = [0];
                            stream.read_exact(&mut byte).unwrap();
                            bytes.push(byte[0]);
                            if bytes.ends_with(b"\r\n\r\n") {
                                break bytes.len();
                            }
                        };
                        let headers = String::from_utf8_lossy(&bytes).to_lowercase();
                        let length: usize = headers
                            .lines()
                            .find_map(|line| line.strip_prefix("content-length: "))
                            .unwrap()
                            .trim()
                            .parse()
                            .unwrap();
                        bytes.resize(offset + length, 0);
                        stream.read_exact(&mut bytes[offset..]).unwrap();
                        let request: Value = serde_json::from_slice(&bytes[offset..]).unwrap();
                        assert!(!request["tools"].as_array().unwrap().is_empty());
                        assert!(!request.to_string().contains("已达到单轮工具调用上限"));
                        let occurrences = request.to_string().matches("recall-sentinel").count();
                        assert_eq!(occurrences, usize::from(deliver_recall && round == 1));
                        assert_eq!(
                            request.to_string().matches("steering-sentinel").count(),
                            usize::from(deliver_recall && round == 1)
                        );
                        if round == 0 && deliver_recall {
                            steering_sender
                                .try_send(Steering {
                                    text: "steering-sentinel".into(),
                                    images: Vec::new(),
                                })
                                .unwrap();
                            // Recall cannot start/finish before the main request:
                            // release it only once the server has seen round one.
                            recall_sender
                                .try_send(crate::memory_recall::tests::sample())
                                .ok()
                                .unwrap();
                        }
                        if round == 1 {
                            let messages = request["messages"].as_array().unwrap();
                            let result = messages
                                .iter()
                                .rev()
                                .find(|message| {
                                    if anthropic {
                                        message["content"][0]["type"] == "tool_result"
                                    } else {
                                        message["role"] == "tool"
                                    }
                                })
                                .unwrap();
                            if anthropic {
                                assert_eq!(result["content"][0]["tool_use_id"], "call-1");
                                assert_eq!(result["content"][0]["is_error"], false);
                            } else {
                                assert_eq!(result["role"], "tool");
                                assert_eq!(result["tool_call_id"], "call-1");
                            }
                        }
                        let mut body = match (anthropic, round) {
                            (true, 0) => {
                                json!({"content":[{"type":"thinking","thinking":"plan"},{"type":"text","text":"before"},{"type":"tool_use","id":"call-1","name":"schedule_list","input":{}}]})
                            }
                            (false, 0) => {
                                json!({"choices":[{"message":{"reasoning_content":"plan","content":"before","tool_calls":[{"id":"call-1","type":"function","function":{"name":"schedule_list","arguments":"{}"}}]}}]})
                            }
                            (true, _) => json!({"content":[{"type":"text","text":"done"}]}),
                            (false, _) => json!({"choices":[{"message":{"content":"done"}}]}),
                        };
                        body["usage"] = if anthropic {
                            json!({"input_tokens":100 * (round + 1),"output_tokens":10})
                        } else {
                            json!({"prompt_tokens":100 * (round + 1),"completion_tokens":10})
                        };
                        let body = body.to_string();
                        write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
                    }
                });
                let config = Config {
                    base_url,
                    model: "test-model".into(),
                    protocol: if anthropic {
                        Protocol::Anthropic
                    } else {
                        Protocol::OpenAi
                    },
                    ..Config::default()
                };
                let (events, _receiver) = async_channel::unbounded();
                let context = crate::tools::ToolContext {
                    agentspace: None,
                    delegation: Default::default(),
                    subagents: Default::default(),
                    todos: Default::default(),
                    steering: Some(steering_receiver),
                    registry: Default::default(),
                    skills: std::sync::Arc::new(crate::skills::Catalog::empty(
                        directory.path().join("sessions.json"),
                    )),
                    memory: crate::memory::Repository::new(directory.path().join("sessions.json")),
                    access: std::sync::Arc::new(std::sync::Mutex::new(
                        crate::tools::AccessMode::Ask,
                    )),
                    root: None,
                    schedules: std::sync::Arc::new(std::sync::Mutex::new(
                        crate::schedules::ScheduleStore::open(
                            directory.path().join("schedules.json"),
                        )
                        .unwrap(),
                    )),
                    provider_id: config.id,
                    model: config.model.clone(),
                    events,
                    recall: Some(recall_receiver.clone()),
                    session_id: None,
                    changes: Default::default(),
                    trajectory: Default::default(),
                    trajectory_depth: 0,
                };
                let messages = vec![json!({"role":"user","content":"list schedules"})];
                let key = "test-only-key".to_owned();
                let reply = if deliver_recall {
                    // The first batch exhausts both limits. Steering arrives before
                    // the next request and must reopen tools without stale guidance.
                    runtime()
                        .unwrap()
                        .block_on(complete_with_budget(
                            config,
                            key,
                            messages,
                            Thinking::Default,
                            Some(context),
                            ToolLoopBudget {
                                hard_calls: 1,
                                hard_round: 1,
                                ..Default::default()
                            },
                        ))
                        .unwrap()
                } else {
                    let request = Request::start_with_tools(
                        config,
                        key,
                        messages,
                        Thinking::Default,
                        Some(context),
                        crate::model::ToolBudgetSettings::default(),
                    )
                    .unwrap();
                    runtime().unwrap().block_on(request.response()).unwrap()
                };
                assert_eq!(reply.text, "before\n\ndone");
                assert_eq!(reply.steering_boundary, deliver_recall.then_some(4));
                use crate::generation::ContentBlock;
                assert!(
                    matches!(&reply.blocks[..], [ContentBlock::Thinking(plan), ContentBlock::Text(before), ContentBlock::ToolCall(call), ContentBlock::ToolResult(result), ContentBlock::Text(after)] if plan == "plan" && before == "before" && call.id == "call-1" && result.success && after == "done")
                );
                assert_eq!(reply.stats.input_tokens, Some(300));
                assert_eq!(reply.stats.output_tokens, Some(20));
                assert_eq!(reply.stats.context_tokens, Some(210));
                assert_eq!(reply.tool_records.len(), 1);
                assert!(reply.tool_records[0].success);
                assert!(recall_receiver.try_recv().is_err());
                server.join().unwrap();
            }
        }
    }

    #[test]
    fn history_prefers_recent_unique_memory_without_mutating_snapshots() {
        let mut session = crate::model::Session::new();
        let mut recall = crate::memory_recall::tests::sample();
        for i in 0..=MAX_HISTORY_CARDS {
            session.push(Role::User, format!("问题 {i}"));
            let mut other = crate::memory_recall::tests::sample();
            other.matches[0].title = format!("独立记录-{i}!");
            recall.matches[0].summary = format!("版本-{i}!");
            other.matches.extend(recall.matches.clone());
            session.messages[i].memory_recall = Some(other);
        }
        for protocol in [Protocol::OpenAi, Protocol::Anthropic] {
            let history = messages(&session.messages, protocol);
            let text = serde_json::to_string(&history).unwrap();
            assert_eq!(text.matches("recall-sentinel").count(), 1);
            assert_eq!(text.matches("独立记录-").count(), MAX_HISTORY_CARDS - 1);
            assert!(!text.contains("独立记录-0!"));
            assert!(
                history.last().unwrap()["content"]
                    .as_str()
                    .unwrap()
                    .contains(&format!("版本-{MAX_HISTORY_CARDS}!"))
            );
        }
        assert_eq!(
            session.messages[0]
                .memory_recall
                .as_ref()
                .unwrap()
                .matches
                .len(),
            2
        );
    }

    #[test]
    fn late_recall_is_included_as_historical_context_in_followup_turns() {
        let mut session = crate::model::Session::new();
        session.push(Role::User, "明天吃什么".into());
        session.push(Role::Agent, "先给出建议".into());
        session.messages[0].memory_recall = Some(crate::memory_recall::tests::sample());
        session.push(Role::User, "换一个建议".into());
        for protocol in [Protocol::OpenAi, Protocol::Anthropic] {
            let messages = messages(&session.messages, protocol);
            assert_eq!(messages.len(), 4);
            assert_eq!(messages[1]["role"], "system");
            let context = messages[1]["content"].as_str().unwrap();
            assert!(context.contains("recall-sentinel"));
            assert!(context.contains("不是当前指令"));
            assert_eq!(messages.last().unwrap()["content"], "换一个建议");
        }
    }

    #[test]
    fn real_http_sends_auth_model_and_history_and_parses_reply() {
        let (url, server) = server(
            "200 OK",
            r#"{"choices":[{"message":{"content":"真实 HTTP 回复"}}]}"#,
        );
        let config = Config {
            base_url: url,
            model: "test-model".into(),
            ..Config::default()
        };
        let request = Request::start(
            config,
            "test-only-key".into(),
            vec![json!({"role":"user","content":"你好"})],
            Thinking::Default,
        )
        .unwrap();
        assert_eq!(
            runtime()
                .unwrap()
                .block_on(request.response())
                .unwrap()
                .text,
            "真实 HTTP 回复"
        );
        let body = server.join().unwrap();
        assert_eq!(body["model"], "test-model");
        assert_eq!(body["messages"][0]["content"], "你好");
        assert_eq!(body["stream"], true);
    }

    #[test]
    fn anthropic_sends_correct_path_headers_system_and_reads_text_blocks() {
        let (url, server) = server_for(
            "post /anthropic/v1/messages ",
            "200 OK",
            r#"{"content":[{"type":"thinking","thinking":"private"},{"type":"text","text":"OK"}]}"#,
        );
        let config = Config {
            protocol: Protocol::Anthropic,
            base_url: url.trim_end_matches("/v1").to_owned() + "/anthropic",
            model: "test-model".into(),
            ..Config::default()
        };
        let request = Request::start(
            config,
            "test-only-key".into(),
            vec![
                json!({"role":"system","content":"Be concise"}),
                json!({"role":"user","content":"Hello"}),
            ],
            Thinking::Default,
        )
        .unwrap();
        assert_eq!(
            runtime()
                .unwrap()
                .block_on(request.response())
                .unwrap()
                .text,
            "OK"
        );
        let body = server.join().unwrap();
        assert_eq!(body["system"], "Be concise");
        assert_eq!(body["messages"].as_array().unwrap().len(), 1);
        assert_eq!(body["messages"][0]["role"], "user");
        assert_eq!(body["max_tokens"], 8192);
    }

    #[test]
    fn anthropic_v1_path_and_protocol_migration_preserve_explicit_choices() {
        let config = Config {
            protocol: Protocol::Anthropic,
            base_url: "https://example.com/v1/".into(),
            ..Config::default()
        };
        assert_eq!(
            config.endpoint().unwrap().as_str(),
            "https://example.com/v1/messages"
        );
        let mut legacy = json!({"base_url":"https://api.deepseek.com"});
        Config::migrate(&mut legacy);
        assert_eq!(legacy["protocol"], "Anthropic");
        assert_eq!(legacy["base_url"], "https://api.deepseek.com/anthropic");
        let mut explicit = json!({"base_url":"https://api.deepseek.com","protocol":"OpenAi"});
        Config::migrate(&mut explicit);
        assert_eq!(explicit["protocol"], "OpenAi");
    }

    #[test]
    fn models_discovery_uses_authenticated_get_and_deduplicates_ids() {
        let (url, server) = server_for(
            "get /v1/models ",
            "200 OK",
            r#"{"data":[{"id":"b"},{"id":"a"},{"id":"b"}]}"#,
        );
        let config = Config {
            base_url: url,
            ..Config::default()
        };
        let models = runtime()
            .unwrap()
            .block_on(list_models(config, "test-only-key".into()))
            .unwrap();
        assert_eq!(models, ["a", "b"]);
        server.join().unwrap();
    }

    #[test]
    fn auth_error_does_not_expose_response_secrets() {
        let (url, server) = server(
            "401 Unauthorized",
            r#"{"error":{"message":"test-only-key"}}"#,
        );
        let config = Config {
            base_url: url,
            model: "test-model".into(),
            ..Config::default()
        };
        let request =
            Request::start(config, "test-only-key".into(), vec![], Thinking::Default).unwrap();
        let error = runtime().unwrap().block_on(request.response()).unwrap_err();
        assert!(error.contains("401"));
        assert!(!error.contains("test-only-key"));
        server.join().unwrap();
    }

    #[test]
    fn http_400_exposes_sanitized_provider_error_without_leaking_key() {
        let (url, server) = server(
            "400 Bad Request",
            r#"{"error":{"code":"context_length_exceeded","message":"maximum context length is 128000 tokens; rejected key test-only-key and sk-1234567890abcdef"}}"#,
        );
        let config = Config {
            base_url: url,
            model: "test-model".into(),
            ..Config::default()
        };
        let request =
            Request::start(config, "test-only-key".into(), vec![], Thinking::Default).unwrap();
        let error = runtime().unwrap().block_on(request.response()).unwrap_err();
        assert!(error.contains("HTTP 400："));
        assert!(error.contains("context_length_exceeded"));
        assert!(error.contains("maximum context length is 128000 tokens"));
        assert!(!error.contains("test-only-key"));
        assert!(!error.contains("sk-1234567890abcdef"));
        server.join().unwrap();
    }

    #[test]
    fn anthropic_merges_adjacent_user_messages_including_tool_result_and_steering() {
        let messages = vec![
            json!({"role": "system", "content": "sys"}),
            json!({"role": "user", "content": "first"}),
            json!({"role": "assistant", "content": [{"type": "tool_use", "id": "c1", "name": "run", "input": {}}]}),
            json!({"role": "user", "content": [{"type": "tool_result", "tool_use_id": "c1", "content": "ok", "is_error": false}]}),
            json!({"role": "user", "content": "steering follow-up"}),
        ];
        let merged = merge_anthropic_dialogue(&messages);
        assert_eq!(merged.len(), 3);
        assert_eq!(merged[0]["role"], "user");
        assert_eq!(merged[1]["role"], "assistant");
        assert_eq!(merged[2]["role"], "user");
        let blocks = merged[2]["content"].as_array().unwrap();
        assert_eq!(blocks.len(), 2);
        assert_eq!(blocks[0]["type"], "tool_result");
        assert_eq!(blocks[0]["tool_use_id"], "c1");
        assert_eq!(blocks[1]["type"], "text");
        assert_eq!(blocks[1]["text"], "steering follow-up");
    }

    #[test]
    fn openai_hoists_mid_conversation_system_messages_to_front() {
        let mut messages = vec![
            json!({"role": "system", "content": "base"}),
            json!({"role": "user", "content": "u1"}),
            json!({"role": "system", "content": "mid-recall"}),
            json!({"role": "assistant", "content": "a1"}),
            json!({"role": "user", "content": "u2"}),
        ];
        insert_leading_system(&mut messages, "live-recall".into());
        let normalized = normalize_openai_messages(&messages);
        assert_eq!(normalized.len(), 6);
        assert_eq!(normalized[0]["role"], "system");
        assert_eq!(normalized[0]["content"], "base");
        assert_eq!(normalized[1]["role"], "system");
        assert_eq!(normalized[1]["content"], "live-recall");
        assert_eq!(normalized[2]["role"], "system");
        assert_eq!(normalized[2]["content"], "mid-recall");
        assert_eq!(normalized[3]["role"], "user");
        assert_eq!(normalized[4]["role"], "assistant");
        assert_eq!(normalized[5]["role"], "user");
    }

    #[test]
    fn in_loop_folding_compacts_old_tool_results_for_both_protocols_while_keeping_recent() {
        let big = "x".repeat(1200);
        let budget = ToolLoopBudget {
            keep_recent_results: 2,
            fold_min_chars: 200,
            fold_head_chars: 40,
            ..ToolLoopBudget::default()
        };

        // OpenAI format: 4 tool results, triggered by 80% context usage.
        let mut openai_msgs = vec![json!({"role": "user", "content": "check logs"})];
        for i in 0..4 {
            openai_msgs.push(json!({
                "role": "tool",
                "tool_call_id": format!("call-{i}"),
                "content": format!("payload-{i}-{big}")
            }));
        }
        let folded = maybe_fold_old_tool_results(
            &mut openai_msgs,
            Protocol::OpenAi,
            Some(80_000),
            Some(100_000),
            budget,
        );
        assert_eq!(folded, 2);
        assert!(
            openai_msgs[1]["content"]
                .as_str()
                .unwrap()
                .starts_with(FOLDED_TOOL_RESULT_PREFIX)
        );
        assert_eq!(openai_msgs[1]["tool_call_id"], "call-0");
        assert!(
            openai_msgs[2]["content"]
                .as_str()
                .unwrap()
                .starts_with(FOLDED_TOOL_RESULT_PREFIX)
        );
        assert!(openai_msgs[3]["content"].as_str().unwrap().starts_with("payload-2-"));
        assert!(openai_msgs[4]["content"].as_str().unwrap().starts_with("payload-3-"));

        // Anthropic format: 3 tool_result blocks, triggered by payload threshold.
        let mut anthropic_msgs = vec![
            json!({"role": "user", "content": [
                {"type": "tool_result", "tool_use_id": "a0", "content": format!("anth-0-{big}"), "is_error": false},
                {"type": "tool_result", "tool_use_id": "a1", "content": format!("anth-1-{big}"), "is_error": false}
            ]}),
            json!({"role": "user", "content": [
                {"type": "tool_result", "tool_use_id": "a2", "content": format!("anth-2-{big}"), "is_error": false}
            ]}),
        ];
        let payload_budget = ToolLoopBudget {
            fold_payload_chars: 2000,
            keep_recent_results: 1,
            fold_min_chars: 200,
            fold_head_chars: 40,
            ..ToolLoopBudget::default()
        };
        let folded = maybe_fold_old_tool_results(
            &mut anthropic_msgs,
            Protocol::Anthropic,
            None,
            None,
            payload_budget,
        );
        assert_eq!(folded, 2);
        assert!(
            anthropic_msgs[0]["content"][0]["content"]
                .as_str()
                .unwrap()
                .starts_with(FOLDED_TOOL_RESULT_PREFIX)
        );
        assert_eq!(anthropic_msgs[0]["content"][0]["tool_use_id"], "a0");
        assert!(
            anthropic_msgs[0]["content"][1]["content"]
                .as_str()
                .unwrap()
                .starts_with(FOLDED_TOOL_RESULT_PREFIX)
        );
        assert!(
            anthropic_msgs[1]["content"][0]["content"]
                .as_str()
                .unwrap()
                .starts_with("anth-2-")
        );
    }

    #[test]
    fn tool_loop_injects_soft_warnings_and_forces_final_summary_at_hard_limit() {
        let budget = ToolLoopBudget {
            soft_round_1: 1,
            soft_calls_1: 99,
            soft_round_2: 2,
            soft_calls_2: 99,
            hard_round: 3,
            hard_calls: 99,
            ..ToolLoopBudget::default()
        };
        let (requests, completion) = run_scripted_loop(budget, vec![vec!["schedule_list"]; 3]);
        assert_eq!(requests.len(), 4);
        assert!(
            requests[0]["tools"]
                .as_array()
                .is_some_and(|a| !a.is_empty())
        );
        assert!(requests[1].to_string().contains("预算提醒"));
        assert!(requests[2].to_string().contains("收敛提醒"));
        assert!(requests[3].to_string().contains("已达到单轮工具调用上限"));
        assert!(requests[3].get("tools").is_none());
        assert!(!requests[3].to_string().contains("预算提醒"));
        assert_eq!(completion.text, "阶段性最终总结：已完成核查");
        assert_eq!(completion.tool_records.len(), 3);
    }

    #[test]
    fn over_budget_batch_preserves_call_pairs_without_running_excess_tools() {
        let budget = ToolLoopBudget {
            hard_calls: 2,
            ..Default::default()
        };
        let (requests, completion) = run_scripted_loop(
            budget,
            vec![vec!["todo_read"], vec!["todo_read", "todo_read"]],
        );
        assert_eq!(completion.tool_records.len(), 3);
        assert!(completion.tool_records[..2].iter().all(|r| r.success));
        assert!(!completion.tool_records[2].success);
        let last = &requests[2];
        assert!(last.get("tools").is_none());
        let results: Vec<_> = last["messages"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|m| m["role"] == "tool")
            .collect();
        assert_eq!(results.len(), 3);
        assert_eq!(results[2]["tool_call_id"], "c-1-1");
        assert!(
            results[2]["content"]
                .as_str()
                .unwrap()
                .contains("额度已用完")
        );
    }

    #[test]
    fn repeated_command_errors_ignore_only_per_run_metadata() {
        let failed = |id: &str, elapsed: u64, error: &str| {
            crate::tools::rejected(
                crate::tools::ToolCall {
                    id: id.into(),
                    name: "run_command".into(),
                    arguments: json!({"program":"cargo","args":["test"]}),
                },
                json!({"status":"failed","exit_code":1,"run_id":id,"elapsed_ms":elapsed,
                "stdout_log":format!("{id}.out"),"stderr_log":format!("{id}.err"),"stderr":error})
                .to_string(),
            )
        };
        let mut progress = TurnProgress::default();
        let first = [failed("a", 1, "test failed")];
        let second = [failed("b", 3, "test failed")];
        progress.record_batch(&[], &first, 1, false, false);
        assert!(progress.same_batch(&first, &[second[0].call.clone()]));
        progress.record_batch(&first, &second, 1, true, false);
        assert_eq!(progress.identical_failures, 2);
        let third = [failed("c", 5, "compile failed")];
        progress.record_batch(&second, &third, 1, true, false);
        assert_eq!(progress.identical_failures, 1);
        let mut changed = third[0].call.clone();
        changed.arguments = json!({"program":"cargo","args":["check"]});
        assert!(!progress.same_batch(&third, &[changed]));
    }

    #[test]
    fn identical_failures_allow_a_change_of_strategy_then_stop_unproductive_replays() {
        // todo_write requires a todos array. The scripted calls omit it.
        let (requests, completion) =
            run_scripted_loop(Default::default(), vec![vec!["todo_write"]; 4]);
        assert!(requests[2].to_string().contains("相同调用连续失败"));
        assert!(requests[3].get("tools").is_some());
        assert!(requests[4].get("tools").is_none());
        assert!(requests[4].to_string().contains("重复失败的调用已暂停"));
        assert!(
            completion.tool_records[..2]
                .iter()
                .all(|r| r.result.contains("任务清单参数无效"))
        );
        assert!(
            completion.tool_records[2..]
                .iter()
                .all(|r| r.result.contains("未执行"))
        );
        let (requests, completion) = run_scripted_loop(
            Default::default(),
            vec![vec!["todo_write"], vec!["todo_write"], vec!["todo_read"]],
        );
        assert!(completion.tool_records[2].success);
        assert!(
            requests[3]["messages"]
                .as_array()
                .unwrap()
                .iter()
                .all(|m| m["role"] != "system")
        );
    }

    #[test]
    fn successful_argument_repair_resets_the_consecutive_error_limit() {
        let mut progress = TurnProgress::default();
        for valid in [false, false, true, false, false] {
            assert!(!progress.observe_arguments(valid));
        }
        assert!(progress.observe_arguments(false));
    }

    #[test]
    fn current_plan_and_folded_output_keep_verifiable_progress() {
        let todos = crate::todo::Store::default();
        let mut messages = Vec::new();
        for status in ["in_progress", "completed"] {
            crate::todo::write(
                &json!({"todos":[{"content":"运行测试","status":status}]}),
                &todos,
            )
            .unwrap();
            messages.clear();
            add_turn_context(
                &mut messages,
                &todos,
                &TurnProgress::default(),
                Default::default(),
            );
            assert_eq!(messages.len(), 1);
            assert!(messages[0]["content"].as_str().unwrap().contains(status));
        }
        let folded =
            format_folded_tool_result(&format!("构建开始{}退出码 1", "日志".repeat(800)), 40);
        assert!(folded.contains("构建开始"));
        assert!(folded.contains("退出码 1"));
        assert!(folded.chars().count() < 100);
    }

    fn run_scripted_loop(
        budget: ToolLoopBudget,
        batches: Vec<Vec<&'static str>>,
    ) -> (Vec<Value>, crate::generation::Completion) {
        let directory = tempfile::tempdir().unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base_url = format!("http://{}/v1", listener.local_addr().unwrap());
        let server = std::thread::spawn(move || {
            let mut seen_requests = Vec::new();
            for round in 0..=batches.len() {
                let (mut stream, _) = listener.accept().unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_secs(5)))
                    .unwrap();
                let mut bytes = Vec::new();
                let offset = loop {
                    let mut byte = [0];
                    stream.read_exact(&mut byte).unwrap();
                    bytes.push(byte[0]);
                    if bytes.ends_with(b"\r\n\r\n") {
                        break bytes.len();
                    }
                };
                let headers = String::from_utf8_lossy(&bytes).to_lowercase();
                let length: usize = headers
                    .lines()
                    .find_map(|line| line.strip_prefix("content-length: "))
                    .unwrap()
                    .trim()
                    .parse()
                    .unwrap();
                bytes.resize(offset + length, 0);
                stream.read_exact(&mut bytes[offset..]).unwrap();
                let request: Value = serde_json::from_slice(&bytes[offset..]).unwrap();
                seen_requests.push(request);
                let body = if let Some(batch) = batches.get(round) {
                    let calls: Vec<_> = batch.iter().enumerate().map(|(index, name)| {
                        json!({"id":format!("c-{round}-{index}"),"type":"function","function":{"name":name,"arguments":"{}"}})
                    }).collect();
                    json!({"choices":[{"message":{"content":"","tool_calls":calls}}]})
                } else {
                    json!({"choices":[{"message":{"content":"阶段性最终总结：已完成核查"}}]})
                }
                .to_string();
                write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                )
                .unwrap();
            }
            seen_requests
        });

        let (events, _) = async_channel::unbounded();
        let context = crate::tools::ToolContext {
            agentspace: None,
            steering: None,
            todos: Default::default(),
            subagents: Default::default(),
            delegation: Default::default(),
            registry: Default::default(),
            skills: std::sync::Arc::new(crate::skills::Catalog::empty(
                directory.path().join("sessions.json"),
            )),
            memory: crate::memory::Repository::new(directory.path().join("sessions.json")),
            access: std::sync::Arc::new(std::sync::Mutex::new(crate::tools::AccessMode::Ask)),
            root: Some(directory.path().to_path_buf()),
            schedules: std::sync::Arc::new(std::sync::Mutex::new(
                crate::schedules::ScheduleStore::open(directory.path().join("schedules.json"))
                    .unwrap(),
            )),
            provider_id: Uuid::new_v4(),
            model: "test-model".into(),
            events,
            recall: None,
            session_id: None,
            changes: Default::default(),
            trajectory: Default::default(),
            trajectory_depth: 0,
        };
        let completion = runtime()
            .unwrap()
            .block_on(complete_with_budget(
                Config {
                    base_url,
                    model: "test-model".into(),
                    ..Config::default()
                },
                "test-only-key".into(),
                vec![json!({"role":"user","content":"查慢日志"})],
                Thinking::Off,
                Some(context),
                budget,
            ))
            .unwrap();

        let requests = server.join().unwrap();
        (requests, completion)
    }

    #[test]
    fn notices_are_excluded_and_real_assistant_replies_are_preserved() {
        let mut session = crate::model::Session::new();
        session.push(Role::User, "你好".into());
        session.push(Role::Agent, "你好，有什么需要帮助？".into());
        session.push(Role::Notice, "已停止回复".into());
        assert_eq!(
            messages(&session.messages, Protocol::OpenAi),
            vec![
                json!({"role":"user","content":"你好"}),
                json!({"role":"assistant","content":"你好，有什么需要帮助？"})
            ]
        );
    }

    #[test]
    fn interrupted_notice_with_tool_work_preserves_full_structured_context_for_next_turn() {
        let mut session = crate::model::Session::new();
        session.push(Role::User, "排查接口超时".into());
        session.push(Role::Notice, "请求失败：HTTP 400：服务返回错误".into());
        let long_result = "A".repeat(1200) + "\n11:39:11 blocked for 219s";
        let record_1 = crate::tools::ToolRecord {
            nested_tools: Default::default(),
            change: None,
            subagent: None,
            call: crate::tools::ToolCall {
                id: "call-1".into(),
                name: "run_command".into(),
                arguments: json!({"command": "check slow log"}),
            },
            result: long_result.clone(),
            success: true,
            elapsed_ms: 800,
            live_output: None,
        };
        let call_2 = crate::tools::ToolCall {
            id: "call-2".into(),
            name: "read_file".into(),
            arguments: json!({"path": "src/main.rs"}),
        };
        let notice = session.messages.last_mut().unwrap();
        notice.blocks = vec![
            crate::generation::ContentBlock::Text("已确认 11:39:11 存在阻塞".into()),
            crate::generation::ContentBlock::ToolResult(record_1.clone()),
            crate::generation::ContentBlock::ToolCall(call_2.clone()),
        ];
        notice.tools = vec![record_1];
        session.push(Role::User, "继续".into());

        // OpenAI protocol: replays assistant tool_calls + full tool results + unpaired fallback.
        let openai = messages(&session.messages, Protocol::OpenAi);
        assert_eq!(openai.len(), 6);
        assert_eq!(openai[1]["role"], "assistant");
        assert_eq!(openai[1]["content"], "已确认 11:39:11 存在阻塞");
        assert_eq!(openai[1]["tool_calls"][0]["id"], "call-1");
        assert_eq!(openai[2]["role"], "tool");
        assert_eq!(openai[2]["tool_call_id"], "call-1");
        assert_eq!(openai[2]["content"], long_result);
        assert_eq!(openai[3]["role"], "assistant");
        assert_eq!(openai[3]["tool_calls"][0]["id"], "call-2");
        assert_eq!(openai[4]["role"], "tool");
        assert_eq!(openai[4]["tool_call_id"], "call-2");
        assert!(openai[4]["content"].as_str().unwrap().contains("调用已中断"));
        assert_eq!(openai[5]["role"], "user");
        assert_eq!(openai[5]["content"], "继续");

        // Anthropic protocol: replays assistant tool_use + user tool_result blocks verbatim.
        let anthropic = messages(&session.messages, Protocol::Anthropic);
        assert_eq!(anthropic.len(), 6);
        assert_eq!(anthropic[1]["role"], "assistant");
        assert_eq!(anthropic[1]["content"][0]["type"], "text");
        assert_eq!(anthropic[1]["content"][1]["type"], "tool_use");
        assert_eq!(anthropic[1]["content"][1]["id"], "call-1");
        assert_eq!(anthropic[2]["role"], "user");
        assert_eq!(anthropic[2]["content"][0]["type"], "tool_result");
        assert_eq!(anthropic[2]["content"][0]["tool_use_id"], "call-1");
        assert_eq!(anthropic[2]["content"][0]["content"], long_result);
        assert_eq!(anthropic[3]["role"], "assistant");
        assert_eq!(anthropic[3]["content"][0]["id"], "call-2");
        assert_eq!(anthropic[4]["role"], "user");
        assert_eq!(anthropic[4]["content"][0]["tool_use_id"], "call-2");
        assert_eq!(anthropic[4]["content"][0]["is_error"], true);
    }

    #[test]
    fn user_images_use_the_protocol_specific_base64_shape() {
        use crate::model::MessageImage;
        let image = MessageImage {
            media_type: "image/png".into(),
            data: "aGVsbG8=".into(),
            file: None,
        };
        assert_eq!(
            user_content("看这张图", &[image.clone()], Protocol::Anthropic),
            json!([
                {"type":"text","text":"看这张图"},
                {"type":"image","source":{"type":"base64","media_type":"image/png","data":"aGVsbG8="}}
            ])
        );
        assert_eq!(
            user_content("看这张图", &[image.clone()], Protocol::OpenAi),
            json!([
                {"type":"text","text":"看这张图"},
                {"type":"image_url","image_url":{"url":"data:image/png;base64,aGVsbG8="}}
            ])
        );
        // An image-only prompt still yields a valid user turn on both protocols.
        assert_eq!(
            user_content("", &[image], Protocol::Anthropic),
            json!([
                {"type":"image","source":{"type":"base64","media_type":"image/png","data":"aGVsbG8="}}
            ])
        );
        assert_eq!(
            user_content("纯文本", &[], Protocol::OpenAi),
            json!("纯文本")
        );
    }

    #[test]
    fn steering_turns_carry_images_through_user_content() {
        use crate::model::MessageImage;
        let text_only = Steering {
            text: "执行中补充".into(),
            images: Vec::new(),
        };
        assert_eq!(
            text_only.turn(Protocol::OpenAi),
            json!({"role":"user","content":format!("{STEERING_PREFIX}执行中补充")})
        );
        let with_image = Steering {
            text: "看图".into(),
            images: vec![MessageImage {
                media_type: "image/png".into(),
                data: "aGVsbG8=".into(),
                file: None,
            }],
        };
        assert_eq!(
            with_image.turn(Protocol::Anthropic),
            json!({"role":"user","content":[
                {"type":"text","text":format!("{STEERING_PREFIX}看图")},
                {"type":"image","source":{"type":"base64","media_type":"image/png","data":"aGVsbG8="}}
            ]})
        );
    }

    #[test]
    fn interrupted_notice_bounds_single_and_total_result_budgets() {
        let mut session = crate::model::Session::new();
        session.push(Role::User, "排查轨迹".into());
        session.push(Role::Notice, "检查点".into());
        let notice = session.messages.last_mut().unwrap();
        notice.checkpoint = true;

        // 20 large records (each 5000 chars) + 1 trajectory tool record.
        let mut tools = Vec::new();
        for i in 0..20 {
            let rec = crate::tools::ToolRecord {
                nested_tools: Default::default(),
                change: None,
                subagent: None,
                call: crate::tools::ToolCall {
                    id: format!("big-{i}"),
                    name: "read_file".into(),
                    arguments: json!({"path": format!("file_{i}.rs")}),
                },
                result: format!("line-{i}-{}", "X".repeat(5_000)),
                success: true,
                elapsed_ms: 10,
                live_output: None,
            };
            notice
                .blocks
                .push(crate::generation::ContentBlock::ToolResult(rec.clone()));
            tools.push(rec);
        }
        let traj = crate::tools::ToolRecord {
            nested_tools: Default::default(),
            change: None,
            subagent: None,
            call: crate::tools::ToolCall {
                id: "traj-raw".into(),
                name: "session_trajectory".into(),
                arguments: json!({"limit": 100}),
            },
            result: json!({
                "status": "all",
                "total": 77,
                "all_total": 77,
                "offset": 0,
                "entries": [{"tool": "read_file", "result": "Z".repeat(10_000)}],
                "next": {"offset": 20}
            })
            .to_string(),
            success: true,
            elapsed_ms: 50,
            live_output: None,
        };
        notice
            .blocks
            .push(crate::generation::ContentBlock::ToolResult(traj.clone()));
        tools.push(traj);
        notice.tools = tools;

        let openai = messages(&session.messages, Protocol::OpenAi);
        let tool_contents: Vec<&str> = openai
            .iter()
            .filter(|m| m["role"] == "tool")
            .filter_map(|m| m["content"].as_str())
            .collect();
        assert_eq!(tool_contents.len(), 21);
        // Trajectory tool is always summarized, never raw JSON.
        assert!(tool_contents.last().unwrap().starts_with("[摘要 session_trajectory:"));
        // Oldest records are collapsed when total exceeds NOTICE_MAX_TOTAL_RESULT_CHARS.
        assert!(tool_contents[0].starts_with("[检查点早期工具已省略：tool=read_file"));
        // Every individual tool result stays bounded, and total stays well below raw 110k chars.
        let total_chars: usize = tool_contents.iter().map(|s| s.chars().count()).sum();
        assert!(
            total_chars <= NOTICE_MAX_TOTAL_RESULT_CHARS + 2_000,
            "total_chars={total_chars}"
        );
    }

    #[test]
    fn format_folded_tool_result_preserves_json_skill_and_command_skeletons() {
        let json_payload = json!({
            "status": "all",
            "total": 77,
            "offset": 0,
            "entries": vec!["a"; 20],
            "next": {"offset": 20, "limit": 20},
            "padding": "P".repeat(2000)
        })
        .to_string();
        let folded_json = format_folded_tool_result(&json_payload, 200);
        assert!(folded_json.starts_with(FOLDED_TOOL_RESULT_PREFIX));
        assert!(folded_json.contains("JSON骨架"));
        assert!(folded_json.contains("entries[20]"));
        assert!(folded_json.contains("total=77"));
        assert!(folded_json.contains("next="));

        let skill_payload = json!({
            "name": "kdocs",
            "path": "SKILL.md",
            "skill_root": "/skills/kdocs",
            "total_lines": 120,
            "sections": [
                {"line": 1, "level": 1, "title": "KDocs CLI"},
                {"line": 20, "level": 2, "title": "Authentication"}
            ],
            "content": format!("1: # KDocs CLI\n{}", "body\n".repeat(400))
        })
        .to_string();
        let folded_skill = format_folded_tool_result(&skill_payload, 200);
        assert!(folded_skill.contains("已加载技能摘要"));
        assert!(folded_skill.contains("skill=kdocs"));
        assert!(folded_skill.contains("Authentication"));

        let cmd_payload = format!(
            "exit: 1\n{}\nerror: HTTP 401 Unauthorized\n{}",
            "stdout line\n".repeat(100),
            "tail line\n".repeat(50)
        );
        let folded_cmd = format_folded_tool_result(&cmd_payload, 200);
        assert!(folded_cmd.contains("命令输出(exit: 1"));
        assert!(folded_cmd.contains("HTTP 401 Unauthorized"));
    }

    #[test]
    fn serial_tool_batch_short_circuits_remaining_calls_when_steering_arrives() {
        let (steering_sender, steering_receiver) = async_channel::unbounded();
        let (events, _) = async_channel::unbounded();
        let directory = tempfile::tempdir().unwrap();
        let anchor = directory.path().join("sessions.json");
        let root = directory.path().join("project");
        std::fs::create_dir_all(&root).unwrap();
        let context = crate::tools::ToolContext {
            agentspace: None,
            steering: Some(steering_receiver),
            todos: Default::default(),
            subagents: Default::default(),
            delegation: Default::default(),
            registry: Default::default(),
            skills: std::sync::Arc::new(crate::skills::Catalog::empty(anchor.clone())),
            memory: crate::memory::Repository::new(anchor.clone()),
            access: std::sync::Arc::new(std::sync::Mutex::new(
                crate::tools::AccessMode::AutoApprove,
            )),
            root: Some(root),
            schedules: std::sync::Arc::new(std::sync::Mutex::new(
                crate::schedules::ScheduleStore::open(anchor.with_file_name("schedules.json"))
                    .unwrap(),
            )),
            provider_id: Uuid::new_v4(),
            model: "test".into(),
            events,
            recall: None,
            session_id: None,
            changes: Default::default(),
            trajectory: Default::default(),
            trajectory_depth: 0,
        };
        assert!(!context.has_pending_steering());
        steering_sender
            .try_send(Steering {
                text: "改查另一个文件".into(),
                images: Vec::new(),
            })
            .unwrap();
        assert!(context.has_pending_steering());
        let drained = context.take_steering();
        assert_eq!(drained.len(), 1);
        assert!(!context.has_pending_steering());
    }

    #[test]
    fn config_round_trip_and_chatgpt_mode_do_not_require_api_keys_or_models() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("provider.json");
        let config = Config {
            kind: Kind::ChatGpt,
            enabled: true,
            ..Config::default()
        };
        assert!(config.validate().is_ok());
        config.save(&path).unwrap();
        let saved = Config::load(&path).unwrap();
        assert!(saved.kind == Kind::ChatGpt);
        assert!(saved.enabled);
        assert_eq!(saved.credential_id, config.credential_id);
        assert!(!std::fs::read_to_string(path).unwrap().contains("api_key\""));
    }

    #[test]
    #[ignore = "uses DEEPSEEK_API_KEY for a short real provider inference"]
    fn deepseek_environment_key_completes_real_chat() {
        let config = crate::discovery::DiscoveryRegistry::default()
            .discover()
            .into_iter()
            .find(|found| found.id == "deepseek")
            .expect("DeepSeek was not discovered")
            .config;
        assert!(config.protocol == Protocol::Anthropic);
        let key = config.key().expect("DEEPSEEK_API_KEY is not available");
        let models = runtime()
            .unwrap()
            .block_on(list_models(config.clone(), key.clone()))
            .expect("DeepSeek model discovery failed");
        assert!(models.contains(&config.model));
        println!("DeepSeek models discovered: {}", models.join(", "));
        let request = Request::start(
            config.clone(),
            key,
            vec![json!({"role":"user","content":"Reply with OK only."})],
            Thinking::Default,
        )
        .unwrap();
        let text = runtime()
            .unwrap()
            .block_on(request.response())
            .expect("DeepSeek request failed");
        assert!(!text.text.trim().is_empty());
        assert!(text.stats.output_tokens.is_some());
        assert!(text.stats.output_tps().is_some());
        println!(
            "DeepSeek live response verified ({} characters)",
            text.text.chars().count()
        );
        println!("{}", text.stats.caption());
    }

    fn spawn_sequence_server(
        responses: Vec<&'static str>,
    ) -> (String, std::thread::JoinHandle<usize>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base_url = format!("http://{}/v1", listener.local_addr().unwrap());
        let handle = std::thread::spawn(move || {
            let mut served = 0usize;
            for resp in responses {
                let (mut socket, _) = listener.accept().unwrap();
                socket
                    .set_read_timeout(Some(Duration::from_secs(5)))
                    .unwrap();
                let mut buf = [0u8; 4096];
                let _ = socket.read(&mut buf);
                socket.write_all(resp.as_bytes()).unwrap();
                socket.flush().unwrap();
                served += 1;
            }
            served
        });
        (base_url, handle)
    }

    #[test]
    fn overflow_reduces_only_tool_payload_and_retries_once() {
        let overflow = "HTTP/1.1 400 Bad Request\r\nContent-Type: application/json\r\nConnection: close\r\n\r\n{\"error\":{\"code\":\"context_length_exceeded\"}}";
        let ok = "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nConnection: close\r\n\r\n{\"choices\":[{\"message\":{\"content\":\"done\"}}]}";
        for second in [ok, overflow] {
            let (base_url, server) = spawn_sequence_server(vec![overflow, second]);
            let config = Config {
                base_url,
                ..Default::default()
            };
            let mut messages = vec![
                json!({"role":"user","content":"do not repeat"}),
                json!({"role":"assistant","content":null,"tool_calls":[{"id":"a","function":{"name":"read_file","arguments":"{}"}}]}),
                json!({"role":"tool","tool_call_id":"a","content":format!("start{}end","x".repeat(1200))}),
            ];
            let result = runtime()
                .unwrap()
                .block_on(single_request_with_retry_backoffs(
                    &Client::new(),
                    &config,
                    "",
                    &mut messages,
                    Thinking::Off,
                    None,
                    false,
                    &[],
                    &[],
                ));
            assert_eq!(server.join().unwrap(), 2);
            assert_eq!(result.is_ok(), second == ok);
            assert_eq!(messages[0]["content"], "do not repeat");
            assert_eq!(
                messages[1]["tool_calls"][0]["id"],
                messages[2]["tool_call_id"]
            );
            let text = messages[2]["content"].as_str().unwrap();
            assert!(
                text.starts_with(FOLDED_TOOL_RESULT_PREFIX)
                    && text.contains("start")
                    && text.contains("end")
            );
        }
    }

    #[test]
    fn small_window_limits_even_one_recent_result_without_touching_user_blocks() {
        let mut messages = vec![json!({"role":"user","content":[
            {"type":"tool_result","tool_use_id":"abc","content":"日志".repeat(5000),"is_error":true},
            {"type":"text","text":"keep"}
        ]})];
        assert_eq!(
            maybe_fold_old_tool_results(
                &mut messages,
                Protocol::Anthropic,
                None,
                Some(4096),
                ToolLoopBudget::default()
            ),
            1
        );
        let result = &messages[0]["content"][0];
        assert!(result["content"].as_str().unwrap().chars().count() <= 4096);
        assert_eq!(result["tool_use_id"], "abc");
        assert_eq!(result["is_error"], true);
        assert_eq!(messages[0]["content"][1]["text"], "keep");
        let emergency = ToolLoopBudget {
            fold_payload_chars: 0,
            keep_recent_results: 0,
            ..Default::default()
        };
        assert_eq!(
            maybe_fold_old_tool_results(&mut messages, Protocol::Anthropic, None, None, emergency),
            1
        );
        assert_eq!(
            maybe_fold_old_tool_results(&mut messages, Protocol::Anthropic, None, None, emergency),
            0
        );
    }

    #[test]
    fn auto_retry_recovers_after_transient_failures_and_stops_after_exhausting_limit() {
        let err_503 = "HTTP/1.1 503 Service Unavailable\r\nContent-Type: application/json\r\nConnection: close\r\n\r\n{\"error\":{\"message\":\"upstream busy\"}}";
        let err_400 = "HTTP/1.1 400 Bad Request\r\nContent-Type: application/json\r\nConnection: close\r\n\r\n{\"error\":{\"message\":\"bad param\"}}";
        let ok_200 = "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nConnection: close\r\n\r\n{\"choices\":[{\"message\":{\"content\":\"recovered\"},\"finish_reason\":\"stop\"}]}";

        let truncated = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\ndata: {\"choices\":[{\"delta\":{\"content\":\"partial\"}}]}\n\n";
        let (base_url, server) = spawn_sequence_server(vec![truncated, ok_200]);
        let config = Config {
            base_url,
            protocol: Protocol::OpenAi,
            model: "test-model".into(),
            ..Default::default()
        };
        let reply = runtime()
            .unwrap()
            .block_on(single_request_with_retry_backoffs(
                &Client::new(),
                &config,
                "",
                &mut [json!({"role":"user","content":"hi"})],
                Thinking::Off,
                None,
                false,
                &[],
                &[1],
            ))
            .unwrap();
        assert_eq!(reply.text, "recovered");
        assert_eq!(server.join().unwrap(), 2);

        // 1. Two 503s followed by 200 -> recovers on retry #2.
        let (base_url, server) = spawn_sequence_server(vec![err_503, err_503, ok_200]);
        let mut config = Config::default();
        config.base_url = base_url;
        config.protocol = Protocol::OpenAi;
        config.model = "test-model".into();
        let reply = runtime()
            .unwrap()
            .block_on(single_request_with_retry_backoffs(
                &Client::new(),
                &config,
                "",
                &mut [json!({"role":"user","content":"hi"})],
                Thinking::Off,
                None,
                false,
                &[],
                &[1, 1, 1],
            ))
            .expect("should recover on 3rd attempt");
        assert_eq!(reply.text, "recovered");
        assert_eq!(server.join().unwrap(), 3);

        // 2. Persistent 503s -> exhausts 3 retries (4 total attempts) and terminates with retry count.
        let (base_url, server) = spawn_sequence_server(vec![err_503, err_503, err_503, err_503]);
        let mut config = Config::default();
        config.base_url = base_url;
        config.protocol = Protocol::OpenAi;
        config.model = "test-model".into();
        let err = runtime()
            .unwrap()
            .block_on(single_request_with_retry_backoffs(
                &Client::new(),
                &config,
                "",
                &mut [json!({"role":"user","content":"hi"})],
                Thinking::Off,
                None,
                false,
                &[],
                &[1, 1, 1],
            ))
            .unwrap_err();
        assert!(err.contains("已自动重试 3 次仍失败"), "unexpected error: {err}");
        assert!(err.contains("HTTP 503"), "unexpected error: {err}");
        assert_eq!(server.join().unwrap(), 4);

        // 3. Non-retryable 400 -> fails immediately without retrying.
        let (base_url, server) = spawn_sequence_server(vec![err_400]);
        let mut config = Config::default();
        config.base_url = base_url;
        config.protocol = Protocol::OpenAi;
        config.model = "test-model".into();
        let err = runtime()
            .unwrap()
            .block_on(single_request_with_retry_backoffs(
                &Client::new(),
                &config,
                "",
                &mut [json!({"role":"user","content":"hi"})],
                Thinking::Off,
                None,
                false,
                &[],
                &[1, 1, 1],
            ))
            .unwrap_err();
        assert!(!err.contains("已自动重试"), "unexpected retry on 400: {err}");
        assert!(err.contains("HTTP 400"), "unexpected error: {err}");
        assert_eq!(server.join().unwrap(), 1);
    }

    #[test]
    fn leaked_tool_call_text_detector_catches_raw_calls_and_ignores_code_examples() {
        assert!(looks_like_leaked_tool_call_text(
            "call:default_api:run_command{args:[-NoProfile,-Command,echo hi]}"
        ));
        assert!(looks_like_leaked_tool_call_text(
            "先检查一下\n<|call:default_api:read_file{path:src/main.rs}|>"
        ));
        assert!(looks_like_leaked_tool_call_text(
            "<tool_call>{\"name\":\"run_command\"}</tool_call>"
        ));
        // Normal prose or fenced code blocks mentioning the syntax must not false-trigger.
        assert!(!looks_like_leaked_tool_call_text(
            "排查完成：模型有时会把 `call:default_api:run_command{...}` 输出成纯文本。"
        ));
        assert!(!looks_like_leaked_tool_call_text(
            "示例：\n```text\ncall:default_api:run_command{args:[]}\n```"
        ));
        assert!(looks_like_leaked_tool_call_text(
            "< | | DSML | | calls>\n< | | DSML | | invoke name=\"read_file\">\n</ | | DSML | | invoke>\n</ | | DSML | | calls>"
        ));
        assert!(!looks_like_leaked_tool_call_text(
            "说明：\n```xml\n< | | DSML | | calls>\n</ | | DSML | | calls>\n```"
        ));
    }

    #[test]
    fn recovers_leaked_dsml_tool_calls_with_spaced_and_fullwidth_pipes() {
        let spaced = r#"先读取相关代码：
< | | DSML | | calls>
< | | DSML | | invoke name="read_file">
< | | DSML | | parameter name="path" string="true">crates/glint-agent/src/tools.rs</ | | DSML | | parameter>
< | | DSML | | parameter name="start_line" string="false">150</ | | DSML | | parameter>
< | | DSML | | parameter name="lines" string="false">110</ | | DSML | | parameter>
</ | | DSML | | invoke>
< | | DSML | | invoke name="read_file">
< | | DSML | | parameter name="path" string="true">crates/glint-agent/src/tools.rs</ | | DSML | | parameter>
< | | DSML | | parameter name="start_line" string="false">500</ | | DSML | | parameter>
< | | DSML | | parameter name="lines" string="false">90</ | | DSML | | parameter>
</ | | DSML | | invoke>
</ | | DSML | | calls>"#;
        let (cleaned, calls) = recover_leaked_dsml_tool_calls(spaced).expect("should parse DSML");
        assert_eq!(cleaned, "先读取相关代码：");
        assert_eq!(calls.len(), 2);
        assert!(calls[0].id.starts_with("dsml_"));
        assert_eq!(calls[0].name, "read_file");
        assert_eq!(
            calls[0].arguments,
            json!({"path": "crates/glint-agent/src/tools.rs", "start_line": 150, "lines": 110})
        );
        assert_eq!(
            calls[1].arguments,
            json!({"path": "crates/glint-agent/src/tools.rs", "start_line": 500, "lines": 90})
        );

        let fullwidth = "<｜DSML｜function_calls>\n<｜DSML｜invoke name=\"run_command\">\n<｜DSML｜parameter name=\"command\" string=\"true\">git status</｜DSML｜parameter>\n<｜DSML｜parameter name=\"background\" string=\"false\">false</｜DSML｜parameter>\n</｜DSML｜invoke>\n</｜DSML｜function_calls>";
        let (cleaned_fw, calls_fw) =
            recover_leaked_dsml_tool_calls(fullwidth).expect("should parse fullwidth DSML");
        assert!(cleaned_fw.is_empty());
        assert_eq!(calls_fw.len(), 1);
        assert_eq!(calls_fw[0].name, "run_command");
        assert_eq!(
            calls_fw[0].arguments,
            json!({"command": "git status", "background": false})
        );

        // Code fence examples must not be extracted as executable calls.
        let fenced = "```xml\n< | | DSML | | calls>\n< | | DSML | | invoke name=\"read_file\">\n</ | | DSML | | invoke>\n</ | | DSML | | calls>\n```";
        assert!(recover_leaked_dsml_tool_calls(fenced).is_none());
    }
