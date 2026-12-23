use super::*;
use crate::model::{History, Role, Session};
use crate::tools::{ToolCall, ToolContext};
use std::sync::{Arc, Mutex};

fn record(
    id: &str,
    name: &str,
    result: &str,
    success: bool,
    nested: Vec<ToolRecord>,
) -> ToolRecord {
    ToolRecord {
        nested_tools: Arc::new(nested),
        change: None,
        subagent: None,
        call: ToolCall {
            id: id.into(),
            name: name.into(),
            arguments: json!({"target": id}),
        },
        result: result.into(),
        success,
        elapsed_ms: 12,
        live_output: None,
    }
}

fn fixture() -> (tempfile::TempDir, std::path::PathBuf, Uuid, Uuid) {
    let directory = tempfile::tempdir().unwrap();
    let anchor = directory.path().join("sessions.json");
    let owner = Uuid::new_v4();
    let mut session = Session::new();
    session.partner_id = Some(owner);
    session.push(Role::User, "排查问题".into());
    session.push(Role::Agent, "已排查".into());
    session.messages[1].tools = vec![
        record("ok", "read_file", "file contents", true, vec![]),
        record("exit-fail", "run_command", "exit: 2\nboom", true, vec![]),
        record(
            "code",
            "code_mode",
            "done",
            true,
            vec![
                record(
                    "nested-fail",
                    "replace_in_file",
                    "old text not found",
                    false,
                    vec![],
                ),
                record("nested-ok", "read_file", "nested ok", true, vec![]),
            ],
        ),
    ];
    let id = session.id;
    let history = History {
        sessions: vec![session],
        active: id,
        ..Default::default()
    };
    database::save_history(&anchor, &history).unwrap();
    // save_history sanitizes unknown partner ids; pin the owner directly so
    // cross-identity visibility checks exercise the real stored payload.
    database::open(&anchor)
        .unwrap()
        .execute(
            "UPDATE sessions SET payload=json_set(payload,'$.partner_id',?1) WHERE id=?2",
            rusqlite::params![owner.to_string(), id.to_string()],
        )
        .unwrap();
    (directory, anchor, id, owner)
}

fn parse(result: Result<String, String>) -> Value {
    serde_json::from_str(&result.unwrap_or_else(|error| panic!("{error}"))).unwrap()
}

#[test]
fn filters_pages_merges_live_records_and_enforces_visibility() {
    let (_dir, anchor, id, owner) = fixture();
    let mut long = record("long", "read_file", &"x".repeat(2_500), true, vec![]);
    long.call.arguments = json!({"path": "y".repeat(1_200)});
    let live = vec![
        LiveToolRecord {
            depth: 0,
            record: record("live-fail", "run_command", "exit: 1\nno", true, vec![]),
        },
        LiveToolRecord {
            depth: 1,
            record: ToolRecord {
                result: "执行中…".into(),
                success: false,
                ..record("live-running", "read_file", "", false, vec![])
            },
        },
        LiveToolRecord {
            depth: 0,
            record: record("self", "session_trajectory", "{}", true, vec![]),
        },
        LiveToolRecord {
            depth: 0,
            record: long,
        },
    ];
    let read = |args: Value| -> Value {
        parse(read_live(
            &anchor,
            Some(owner),
            Some(id),
            &args,
            &live,
            Some("self"),
        ))
    };

    let first = read(json!({"limit": 2}));
    assert_eq!(first["all_total"], 8);
    assert_eq!(first["total"], 8);
    assert_eq!(first["entries"].as_array().unwrap().len(), 2);
    assert_eq!(first["next"]["offset"], 2);
    let second = read(first["next"].clone());
    assert_eq!(second["offset"], 2);
    assert_eq!(second["entries"][0]["index"], 2);
    let third = read(second["next"].clone());
    let fourth = read(third["next"].clone());
    assert_eq!(fourth["entries"].as_array().unwrap().len(), 2);
    assert!(fourth["next"].is_null());

    let failed = read(json!({"status": "failed", "limit": 10}));
    assert_eq!(failed["total"], 3);
    let failed_ids: Vec<_> = failed["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["call_id"].as_str().unwrap())
        .collect();
    assert_eq!(failed_ids, ["exit-fail", "nested-fail", "live-fail"]);
    assert!(failed["entries"][0]["success"] == false);

    // Unexecuted calls are classified as `skipped` and excluded from `failed`.
    let mut live_with_skipped = live.clone();
    live_with_skipped.push(LiveToolRecord {
        depth: 0,
        record: crate::tools::rejected(
            ToolCall {
                id: "skipped-budget".into(),
                name: "read_file".into(),
                arguments: json!({"path": "Cargo.toml"}),
            },
            "未执行：本轮工具调用额度已用完。".into(),
        ),
    });
    let skipped_view = parse(read_live(
        &anchor,
        Some(owner),
        Some(id),
        &json!({"status": "skipped", "limit": 10}),
        &live_with_skipped,
        Some("self"),
    ));
    assert_eq!(skipped_view["total"], 1);
    assert_eq!(skipped_view["entries"][0]["call_id"], "skipped-budget");
    assert_eq!(skipped_view["entries"][0]["status"], "skipped");
    let failed_after_skip = parse(read_live(
        &anchor,
        Some(owner),
        Some(id),
        &json!({"status": "failed", "limit": 10}),
        &live_with_skipped,
        Some("self"),
    ));
    assert_eq!(failed_after_skip["total"], 3);
    assert_eq!(failed_after_skip["counts"]["skipped"], 1);
    assert_eq!(failed_after_skip["counts"]["failed"], 3);

    let success = read(json!({"status": "success", "limit": 10}));
    assert_eq!(success["total"], 4);
    assert!(success["entries"]
        .as_array()
        .unwrap()
        .iter()
        .all(|entry| entry["status"] == "success"));

    let all = read(json!({"limit": 10}));
    let running = all["entries"]
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["call_id"] == "live-running")
        .unwrap();
    assert_eq!(running["status"], "running");
    assert_eq!(running["live"], true);

    // Default compact summary mode omits bulky arguments/result payloads.
    let long_summary = all["entries"]
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["call_id"] == "long")
        .unwrap();
    assert_eq!(long_summary["result_chars"], 2_500);
    assert!(long_summary.get("result").is_none());
    assert!(long_summary.get("arguments").is_none());

    // Single-entry lookup by call_id returns bounded detail previews.
    let single = read(json!({"call_id": "long"}));
    assert_eq!(single["total"], 1);
    assert_eq!(single["include_details"], true);
    let long = &single["entries"][0];
    assert_eq!(long["result_chars"], 2_500);
    assert_eq!(long["result_truncated"], true);
    assert_eq!(long["arguments_truncated"], true);
    assert!(long["result"].as_str().unwrap().ends_with('…'));

    // Explicit include_details=true also returns bounded previews.
    let detailed = read(json!({"limit": 10, "include_details": true}));
    let long_detailed = detailed["entries"]
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["call_id"] == "long")
        .unwrap();
    assert!(long_detailed["result"].as_str().unwrap().ends_with('…'));

    let top = read(json!({"include_nested": false, "limit": 10}));
    assert_eq!(top["all_total"], 5);
    assert_eq!(top["total"], 5);
    assert!(top["entries"]
        .as_array()
        .unwrap()
        .iter()
        .all(|entry| entry["depth"] == 0));
    let top_failed = read(json!({"status": "failed", "include_nested": false, "limit": 10}));
    assert_eq!(top_failed["total"], 2);

    assert!(read_live(
        &anchor,
        Some(Uuid::new_v4()),
        Some(id),
        &json!({}),
        &[],
        None
    )
    .is_err());
    assert!(read_live(
        &anchor,
        Some(owner),
        Some(id),
        &json!({"limit": 101}),
        &[],
        None
    )
    .is_err());
}

fn context(root: &Path, anchor: &Path) -> ToolContext {
    let (events, _) = async_channel::unbounded();
    ToolContext {
        agentspace: None,
        steering: None,
        todos: Default::default(),
        subagents: Default::default(),
        delegation: Default::default(),
        registry: Default::default(),
        skills: Arc::new(crate::skills::Catalog::empty(anchor.to_owned())),
        memory: crate::memory::Repository::new(anchor.to_owned()),
        access: Arc::new(Mutex::new(crate::tools::AccessMode::AutoApprove)),
        root: Some(root.to_owned()),
        schedules: Arc::new(Mutex::new(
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
    }
}

#[tokio::test]
async fn registered_tool_captures_live_records_filters_and_excludes_itself() {
    let (directory, anchor, id, _owner) = fixture();
    let root = directory.path().join("project");
    std::fs::create_dir_all(&root).unwrap();
    let mut context = context(&root, &anchor);
    context.session_id = Some(id);

    for anthropic in [true, false] {
        let definitions = crate::tools::definitions(anthropic);
        assert!(definitions.as_array().unwrap().iter().any(|definition| {
            if anthropic {
                definition["name"] == "session_trajectory"
            } else {
                definition["function"]["name"] == "session_trajectory"
            }
        }));
    }

    let call = ToolCall {
        id: "traj-1".into(),
        name: "session_trajectory".into(),
        arguments: json!({"status": "failed"}),
    };
    let first = crate::tools::execute(call.clone(), &context).await;
    assert!(first.success, "{}", first.result);
    let first: Value = serde_json::from_str(&first.result).unwrap();
    assert_eq!(first["total"], 2);
    assert_eq!(first["entries"][0]["call_id"], "exit-fail");

    let second = crate::tools::execute(
        ToolCall {
            id: "traj-2".into(),
            arguments: json!({"status": "success", "include_nested": false}),
            ..call.clone()
        },
        &context,
    )
    .await;
    assert!(second.success, "{}", second.result);
    let second: Value = serde_json::from_str(&second.result).unwrap();
    assert_eq!(second["total"], 3);
    let entries = second["entries"].as_array().unwrap();
    assert!(entries.iter().all(|entry| entry["call_id"] != "traj-2"));
    let live = entries
        .iter()
        .find(|entry| entry["call_id"] == "traj-1")
        .unwrap();
    assert_eq!(live["live"], true);
    assert_eq!(live["tool"], "session_trajectory");
    // Trajectory-class tools only record compact summaries, never raw output.
    assert!(live["summary"].as_str().unwrap().starts_with("[摘要 session_trajectory:"));
    assert!(live.get("result").is_none());

    let traj_detail = crate::tools::execute(
        ToolCall {
            id: "traj-detail".into(),
            arguments: json!({"call_id": "traj-1"}),
            ..call.clone()
        },
        &context,
    )
    .await;
    assert!(traj_detail.success, "{}", traj_detail.result);
    let traj_detail: Value = serde_json::from_str(&traj_detail.result).unwrap();
    let traj_entry = &traj_detail["entries"][0];
    assert!(traj_entry["result"].as_str().unwrap().starts_with("[摘要 session_trajectory:"));
    assert!(!traj_entry["result"].as_str().unwrap().contains("exit-fail"));

    let invalid = crate::tools::execute(
        ToolCall {
            id: "traj-3".into(),
            arguments: json!({"limit": 0}),
            ..call
        },
        &context,
    )
    .await;
    assert!(!invalid.success);
}
