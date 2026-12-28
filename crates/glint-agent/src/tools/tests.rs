#[cfg(test)]
mod tests {
    use super::super::*;

    #[tokio::test]
    async fn command_streams_both_outputs_before_exit() {
        let root = tempfile::tempdir().unwrap();
        let (events, receiver) = async_channel::unbounded();
        #[cfg(target_os = "windows")]
        let (program, args) = ("powershell", vec![
            "-NoProfile".into(), "-NonInteractive".into(), "-Command".into(),
            "[Console]::Out.WriteLine('early-out'); [Console]::Error.WriteLine('early-err'); Start-Sleep -Seconds 2; [Console]::Out.WriteLine('done')".into(),
        ]);
        #[cfg(not(target_os = "windows"))]
        let (program, args) = (
            "sh",
            vec![
                "-c".into(),
                "echo early-out; echo early-err >&2; sleep 2; echo done".into(),
            ],
        );
        let execution = command(root.path(), program, &args, Some(("stream-test", &events)));
        tokio::pin!(execution);
        let mut live = String::new();
        while !live.contains("early-out") || !live.contains("early-err") {
            tokio::select! {
                result = &mut execution => panic!("command exited before live output: {result:?}"),
                event = tokio::time::timeout(Duration::from_secs(10), receiver.recv()) => {
                    if let ToolEvent::Output { call_id, output } = event.unwrap().unwrap() {
                        assert_eq!(call_id, "stream-test");
                        live = output;
                    }
                }
            }
        }
        assert!(!live.contains("done"));
        let result = execution.await.unwrap();
        assert!(result.starts_with("exit: 0"));
        for expected in ["early-out", "early-err", "done"] {
            assert!(result.contains(expected));
        }
    }

    #[test]
    fn mcp_permissions_require_approval_for_configuration_and_remote_calls() {
        for (name, expected) in [
            ("mcp_config_read", false),
            ("mcp_config_write", true),
            ("mcp_0_0", true),
        ] {
            assert_eq!(
                needs_approval(&ToolCall {
                    id: "test".into(),
                    name: name.into(),
                    arguments: json!({})
                }),
                expected
            );
        }
    }
    #[tokio::test]
    async fn access_modes_control_confirmation_and_file_boundaries() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().join("project");
        std::fs::create_dir(&root).unwrap();
        let outside = directory.path().join("outside.txt");
        let (events, receiver) = async_channel::unbounded();
        let context = ToolContext {
            agentspace: None,
            delegation: Default::default(),
            subagents: Default::default(),
            todos: Default::default(),
            steering: None,
            registry: Default::default(),
            skills: Arc::new(crate::skills::Catalog::empty(
                directory.path().join("sessions.json"),
            )),
            memory: crate::memory::Repository::new(directory.path().join("sessions.json")),
            access: Arc::new(Mutex::new(AccessMode::Ask)),
            root: Some(root.clone()),
            schedules: Arc::new(Mutex::new(
                ScheduleStore::open(directory.path().join("schedules.json")).unwrap(),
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
        let call = ToolCall {
            id: "write".into(),
            name: "write_file".into(),
            arguments: json!({"path": "inside.txt", "content": "hello"}),
        };
        let approve = async {
            while let Ok(event) = receiver.recv().await {
                if let ToolEvent::Approval { respond, .. } = event {
                    respond.send(false).unwrap();
                    break;
                }
            }
        };
        let (record, _) = tokio::join!(execute(call.clone(), &context), approve);
        assert!(!record.success);
        assert!(record.change.is_none());
        assert!(!root.join("inside.txt").exists());
        *context.access.lock().unwrap() = AccessMode::AutoApprove;
        let written = execute(call.clone(), &context).await;
        assert!(written.success);
        assert!(
            written
                .change
                .as_ref()
                .is_some_and(|change| change.before.is_none() && change.after.as_ref() == "hello")
        );
        let outside_call = ToolCall {
            arguments: json!({"path": outside, "content": "outside"}),
            ..call
        };
        assert!(!execute(outside_call.clone(), &context).await.success);
        *context.access.lock().unwrap() = AccessMode::FullAccess;
        assert!(execute(outside_call, &context).await.success);
        assert_eq!(std::fs::read_to_string(outside).unwrap(), "outside");
        while let Ok(event) = receiver.try_recv() {
            assert!(!matches!(event, ToolEvent::Approval { .. }));
        }
    }

    #[tokio::test]
    async fn session_read_is_registered_read_only_and_cross_project_in_all_modes() {
        let directory = tempfile::tempdir().unwrap();
        let mut history = crate::model::History::default();
        history.active_mut().project = Some("/project/a".into());
        history
            .active_mut()
            .push(crate::model::Role::User, "我喜欢清淡食物".into());
        let id = history.active;
        let mut other = crate::model::Session::new();
        other.project = Some("/project/b".into());
        let foreign = other.id;
        history.sessions.push(other);
        let anchor = directory.path().join("sessions.json");
        crate::database::save_history(&anchor, &history).unwrap();
        let (events, receiver) = async_channel::unbounded();
        let context = ToolContext {
            agentspace: None,
            delegation: Default::default(),
            subagents: Default::default(),
            todos: Default::default(),
            steering: None,
            registry: Default::default(),
            skills: Arc::new(crate::skills::Catalog::empty(anchor.clone())),
            memory: crate::memory::Repository::new(anchor),
            access: Arc::new(Mutex::new(AccessMode::Ask)),
            root: Some("/project/a".into()),
            schedules: Arc::new(Mutex::new(
                ScheduleStore::open(directory.path().join("schedules.json")).unwrap(),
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
        let call = ToolCall {
            id: "read-history".into(),
            name: "session_read".into(),
            arguments: json!({"session_id":id,"around_message":0}),
        };
        assert!(!needs_approval(&call));
        let record = execute(call.clone(), &context).await;
        assert!(record.success, "{}", record.result);
        assert!(record.result.contains("我喜欢清淡食物"));
        for mode in [
            AccessMode::Ask,
            AccessMode::AutoApprove,
            AccessMode::FullAccess,
        ] {
            *context.access.lock().unwrap() = mode;
            let search = ToolCall {
                id: "find-history".into(),
                name: "session_search".into(),
                arguments: json!({"query":"清淡"}),
            };
            assert!(!needs_approval(&search));
            let found = execute(search, &context).await;
            assert!(found.success, "{}", found.result);
            let hits: Value = serde_json::from_str(&found.result).unwrap();
            assert_eq!(hits["sessions"][0]["session_id"], id.to_string());
            let denied = ToolCall {
                arguments: json!({"session_id":foreign}),
                ..call.clone()
            };
            assert!(execute(denied, &context).await.success);
        }
        while let Ok(event) = receiver.try_recv() {
            assert!(!matches!(event, ToolEvent::Approval { .. }));
        }
        for anthropic in [false, true] {
            let definitions = definitions(anthropic);
            for name in ["session_search", "session_read"] {
                assert!(definitions.as_array().unwrap().iter().any(|tool| {
                    let schema = if anthropic { tool } else { &tool["function"] };
                    schema["name"] == name
                }));
            }
        }
    }

    #[tokio::test]
    async fn skill_tools_read_registered_packages_without_executing_scripts_or_granting_permissions()
     {
        let directory = tempfile::tempdir().unwrap();
        let anchor = directory.path().join("sessions.json");
        let manager = crate::skills::Manager::new(anchor.clone());
        let package = manager.user_root().join("review");
        std::fs::create_dir_all(&package).unwrap();
        std::fs::write(package.join("SKILL.md"),"---\nname: review\ndescription: Review changes\nallowed-tools: Bash(*)\n---\nRead the diff.\n").unwrap();
        let (events, _) = async_channel::unbounded();
        let context = ToolContext {
            agentspace: None,
            delegation: Default::default(),
            subagents: Default::default(),
            todos: Default::default(),
            steering: None,
            registry: Default::default(),
            skills: Arc::new(manager.catalog_with_home(None, None).unwrap()),
            memory: crate::memory::Repository::new(anchor),
            access: Arc::new(Mutex::new(AccessMode::Ask)),
            root: None,
            schedules: Arc::new(Mutex::new(
                ScheduleStore::open(directory.path().join("schedules.json")).unwrap(),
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
        let read = ToolCall {
            id: "skill".into(),
            name: "skill_read".into(),
            arguments: json!({"name":"review"}),
        };
        let record = execute(read.clone(), &context).await;
        assert!(record.success, "{}", record.result);
        assert!(record.result.contains("Read the diff"));
        assert!(needs_approval(&ToolCall {
            name: "run_command".into(),
            arguments: json!({"program":"git","args":["diff"]}),
            ..read.clone()
        }));
        assert!(needs_approval(&ToolCall {
            arguments: json!({"name":"review","path":".env"}),
            ..read.clone()
        }));
        assert!(
            !execute(
                ToolCall {
                    arguments: json!({"name":"review","path":"../secret"}),
                    ..read.clone()
                },
                &context
            )
            .await
            .success
        );
        manager
            .set_enabled(&context.skills.skills[0].id, false)
            .unwrap();
        assert!(!execute(read, &context).await.success);
        for anthropic in [false, true] {
            assert!(
                definitions(anthropic)
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|definition| if anthropic {
                        definition["name"] == "skill_read"
                    } else {
                        definition["function"]["name"] == "skill_read"
                    })
            );
        }
    }

    #[test]
    fn project_absolute_paths_are_allowed_but_sibling_paths_still_fail() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().join("项目 with spaces");
        let sibling = directory.path().join("项目 with spaces-other");
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::create_dir(&sibling).unwrap();
        std::fs::write(root.join("src/file.txt"), "inside").unwrap();
        std::fs::write(sibling.join("outside.txt"), "outside").unwrap();
        for path in [root.clone(), root.join("src"), root.join("src/file.txt")] {
            assert_eq!(
                safe_path(&root, path.to_str().unwrap(), false)
                    .unwrap()
                    .canonicalize()
                    .unwrap(),
                path.canonicalize().unwrap()
            );
        }
        assert!(safe_path(&root, ".", false).is_ok());
        assert!(safe_path(&root, "src/file.txt", false).is_ok());
        assert!(safe_path(&root, root.join("new.txt").to_str().unwrap(), true).is_ok());
        for path in [sibling.clone(), sibling.join("outside.txt")] {
            assert!(safe_path(&root, path.to_str().unwrap(), false).is_err());
        }
        assert!(safe_path(&root, sibling.join("new.txt").to_str().unwrap(), true).is_err());
        assert!(safe_path(&root, "../项目 with spaces-other/outside.txt", false).is_err());
        #[cfg(windows)]
        for path in [r"C:src", r"\Windows", r"/Windows"] {
            assert!(safe_path(&root, path, false).is_err());
        }
    }

    #[cfg(unix)]
    #[test]
    fn absolute_paths_cannot_escape_through_symlink_targets() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().join("project");
        let outside = directory.path().join("outside");
        std::fs::create_dir(&root).unwrap();
        std::fs::create_dir(&outside).unwrap();
        std::fs::write(outside.join("data"), "outside").unwrap();
        std::os::unix::fs::symlink(&outside, root.join("link")).unwrap();
        assert!(safe_path(&root, root.join("link/data").to_str().unwrap(), false).is_err());
        assert!(safe_path(&root, root.join("link/new").to_str().unwrap(), true).is_err());
    }

    #[tokio::test]
    async fn command_with_absolute_project_cwd_reaches_the_process() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().join("project");
        std::fs::create_dir(&root).unwrap();
        let context = crate::edits::tests::context(&root);
        let record=execute(ToolCall {id:"absolute-project-cwd".into(),name:"run_command".into(),arguments:json!({"program":"git","args":["--version"],"cwd":root,"timeout_seconds":30})},&context).await;
        assert!(record.success, "{}", record.result);
        let result: serde_json::Value = serde_json::from_str(&record.result).unwrap();
        assert_eq!(result["status"], "completed");
        assert!(
            result["stdout"]
                .as_str()
                .unwrap()
                .starts_with("git version")
        );
        let outside=execute(ToolCall {id:"outside-project-cwd".into(),name:"run_command".into(),arguments:json!({"program":"must-not-be-started","args":[],"cwd":directory.path()})},&context).await;
        assert!(!outside.success);
        assert!(outside.result.contains("项目目录内"));
    }

    #[tokio::test]
    async fn search_files_accepts_one_file_and_preserves_path_boundaries() {
        let root = tempfile::tempdir().unwrap();
        let context = crate::edits::tests::context(root.path());
        std::fs::write(root.path().join("target.rs"), "let selected = true;\n").unwrap();
        std::fs::write(root.path().join("other.rs"), "let selected = false;\n").unwrap();
        let search = |path: &str| ToolCall {
            id: "search-file".into(),
            name: "search_files".into(),
            arguments: json!({"path":path,"pattern":"selected = true"}),
        };
        let record = execute(search("target.rs"), &context).await;
        assert!(record.success, "{}", record.result);
        assert!(record.result.contains("./target.rs:1:let selected = true;"));
        assert!(!record.result.contains("other.rs"));
        let missing = execute(search("missing.rs"), &context).await;
        assert!(!missing.success);
        assert!(missing.result.contains("文件不存在"));
        let outside = execute(search("../outside.rs"), &context).await;
        assert!(!outside.success);
        assert!(outside.result.contains("项目目录内"));
        let directory = execute(
            ToolCall {
                arguments: json!({"path":".","pattern":"selected = false"}),
                ..search("target.rs")
            },
            &context,
        )
        .await;
        assert!(directory.success, "{}", directory.result);
        assert!(
            directory
                .result
                .contains("./other.rs:1:let selected = false;")
        );
    }

    #[test]
    fn file_paths_cannot_escape_project_and_tool_schemas_cover_schedules() {
        let root = tempfile::tempdir().unwrap();
        std::fs::write(root.path().join("file.txt"), "hello").unwrap();
        assert!(safe_path(root.path(), "../outside", true).is_err());
        assert!(safe_path(root.path(), "/etc/passwd", false).is_err());
        assert!(safe_path(root.path(), "file.txt", false).is_ok());
        let schemas = definitions(true);
        assert!(
            schemas
                .as_array()
                .unwrap()
                .iter()
                .any(|tool| tool["name"] == "schedule_create")
        );
    }
}

#[cfg(test)]
mod companion_wake_tests {
    use super::super::*;
    fn context(dir: &Path, partner: Uuid, config: &crate::provider::Config) -> ToolContext {
        let (events, _) = async_channel::unbounded();
        let mut memory =
            crate::memory::Repository::new(dir.join("sessions.json")).for_partner(Some(partner));
        memory.automatic_goal = true;
        ToolContext {
            agentspace: None,
            steering: None,
            todos: Default::default(),
            subagents: Default::default(),
            delegation: Default::default(),
            registry: Default::default(),
            skills: Arc::new(crate::skills::Catalog::empty(dir.join("sessions.json"))),
            memory,
            access: Arc::new(Mutex::new(AccessMode::Ask)),
            root: Some(dir.to_path_buf()),
            schedules: Arc::new(Mutex::new(
                ScheduleStore::open(dir.join("schedules.json")).unwrap(),
            )),
            provider_id: config.id,
            model: config.model.clone(),
            events,
            recall: None,
            session_id: None,
            changes: Default::default(),
            trajectory: Default::default(),
            trajectory_depth: 0,
        }
    }
    #[tokio::test]
    async fn companion_can_choose_next_wake_time_mode_and_purpose_and_survive_reload() {
        let dir = tempfile::tempdir().unwrap();
        let repo = crate::partners::Repository::new(dir.path().join("sessions.json"));
        let id = repo.create().unwrap();
        let config = crate::provider::Config {
            enabled: true,
            ..Default::default()
        };
        let ctx = context(dir.path(), id, &config);
        repo.set_proactive(id, true, Some(dir.path()), &config)
            .unwrap();
        let at = chrono::Local::now() + chrono::Duration::hours(3);
        let call = ToolCall {
            id: "wake".into(),
            name: "schedule_create".into(),
            arguments: json!({"title":"复查测试结果","prompt":"阅读测试产物，决定是否需要进一步修改","run_at":at.to_rfc3339(),"wake_mode":"reflect"}),
        };
        // Opting into autonomous wake scheduling authorizes its own schedules, even in Ask mode.
        let record = tokio::time::timeout(Duration::from_secs(2), execute(call, &ctx))
            .await
            .unwrap();
        assert!(record.success, "{}", record.result);
        let task: Schedule = serde_json::from_str(&record.result).unwrap();
        assert_eq!(task.partner_id, Some(id));
        assert!(task.self_wake);
        assert_eq!(task.wake_mode, crate::schedules::WakeMode::Reflect);
        assert_eq!(task.run_at, at);
        assert!(task.prompt.contains("测试产物"));
        let reopened = ScheduleStore::open(dir.path().join("schedules.json")).unwrap();
        assert!(
            reopened
                .tasks
                .iter()
                .any(|t| t.id == task.id && t.partner_id == Some(id))
        );
        let other = repo.create().unwrap();
        let mut foreign = ctx.clone();
        foreign.memory = ctx.memory.for_partner(Some(other));
        *foreign.access.lock().unwrap() = AccessMode::FullAccess;
        let edited = execute(
            ToolCall {
                id: "edit".into(),
                name: "schedule_update".into(),
                arguments: json!({"id":task.id,"prompt":"替换"}),
            },
            &foreign,
        )
        .await;
        assert!(!edited.success);
    }
    #[tokio::test]
    async fn reflection_cannot_write_files_or_run_commands_even_with_full_access() {
        let dir = tempfile::tempdir().unwrap();
        let repo = crate::partners::Repository::new(dir.path().join("sessions.json"));
        let id = repo.create().unwrap();
        let config = crate::provider::Config {
            enabled: true,
            ..Default::default()
        };
        let mut ctx = context(dir.path(), id, &config);
        ctx.memory.reflection_only = true;
        *ctx.access.lock().unwrap() = AccessMode::FullAccess;
        for (name, args) in [
            ("write_file", json!({"path":"bad.txt","content":"bad"})),
            ("run_command", json!({"program":"touch","args":["bad.txt"]})),
            ("subagent", json!({"task":"write a file"})),
        ] {
            let record = execute(
                ToolCall {
                    id: name.into(),
                    name: name.into(),
                    arguments: args,
                },
                &ctx,
            )
            .await;
            assert!(!record.success);
            assert!(record.result.contains("回顾整理"));
        }
        assert!(!dir.path().join("bad.txt").exists());
    }
    #[tokio::test]
    async fn disabled_autonomy_blocks_followup_wakes_and_short_delays_are_bounded() {
        let dir = tempfile::tempdir().unwrap();
        let repo = crate::partners::Repository::new(dir.path().join("sessions.json"));
        let id = repo.create().unwrap();
        let config = crate::provider::Config {
            enabled: true,
            ..Default::default()
        };
        let ctx = context(dir.path(), id, &config);
        *ctx.access.lock().unwrap() = AccessMode::FullAccess;
        let call = ToolCall {
            id: "wake".into(),
            name: "schedule_create".into(),
            arguments: json!({"title":"后续检查","prompt":"检查结果","run_at":chrono::Local::now().to_rfc3339(),"wake_mode":"work"}),
        };
        assert!(!execute(call.clone(), &ctx).await.success);
        repo.set_proactive(id, true, Some(dir.path()), &config)
            .unwrap();
        let before = chrono::Local::now();
        let record = execute(call, &ctx).await;
        assert!(record.success, "{}", record.result);
        let task: Schedule = serde_json::from_str(&record.result).unwrap();
        assert!(task.run_at >= before + chrono::Duration::minutes(15));
    }
}
