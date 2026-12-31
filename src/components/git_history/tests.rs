use super::*;
use crate::components::{ChangeStatus, GitCommit, GitCommitDetails, GitCommitFile, GitGraphData, GitGraphEvent, Icon};
use gpui::{div, prelude::*, px, size};
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;
use std::process::Command;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

struct RecordingLoader {
    queries: Arc<Mutex<Vec<GitHistoryQuery>>>,
    detail_calls: Arc<Mutex<Vec<(PathBuf, String)>>>,
}

impl RecordingLoader {
    fn new() -> Self {
        Self {
            queries: Arc::new(Mutex::new(Vec::new())),
            detail_calls: Arc::new(Mutex::new(Vec::new())),
        }
    }
}

impl GitHistoryLoader for RecordingLoader {
    fn load_history(&self, query: GitHistoryQuery) -> GitHistoryFuture<GitHistoryLoadResult> {
        let queries = self.queries.clone();
        Box::pin(async move {
            let file_filter = query.file_filter.clone();
            queries.lock().unwrap().push(query.clone());
            let mut file_paths = HashMap::new();
            if let Some(path) = &file_filter {
                file_paths.insert("abcdef123456".to_owned(), format!("renamed/{path}"));
            }
            Ok(GitHistoryLoadResult {
                data: GitGraphData {
                    current_branch: "main".into(),
                    branches: vec!["main".into(), "dev".into()],
                    compare_branch: query.compare_branch,
                    commits: vec![GitCommit {
                        id: "abcdef123456".into(),
                        parents: vec![],
                        summary: "Initial commit".into(),
                        author: "Tester".into(),
                        date: "2026-12-31".into(),
                        references: "HEAD -> main".into(),
                    }],
                    has_more: true,
                    file_filter,
                    ..Default::default()
                },
                file_paths,
            })
        })
    }

    fn load_commit_details(
        &self,
        root: PathBuf,
        commit_id: String,
    ) -> GitHistoryFuture<GitCommitDetails> {
        let calls = self.detail_calls.clone();
        Box::pin(async move {
            calls.lock().unwrap().push((root, commit_id.clone()));
            Ok(GitCommitDetails {
                id: commit_id,
                message: "Initial commit".into(),
                author: "Tester".into(),
                files: vec![GitCommitFile {
                    path: "README.md".into(),
                    additions: Some(1),
                    deletions: Some(0),
                    status: Some(ChangeStatus::Added),
                }],
                ..Default::default()
            })
        })
    }
}

fn run_git_ok(dir: &std::path::Path, args: &[&str]) {
    let status = Command::new("git")
        .current_dir(dir)
        .args(args)
        .status()
        .expect("git must be installed");
    assert!(status.success(), "git {:?} failed", args);
}

#[test]
fn local_loader_parsers_handle_headers_file_history_and_stats() {
    let header = "abc1234\x1fp1 p2\x1fAlice\x1f2026-12-31\x1ffix bug\x1fHEAD -> main";
    let parsed = loader::parse_commit_header(header).unwrap();
    assert_eq!(parsed.id, "abc1234");
    assert_eq!(parsed.parents, vec!["p1", "p2"]);
    assert_eq!(parsed.author, "Alice");
    assert_eq!(parsed.summary, "fix bug");
    assert_eq!(parsed.references, "HEAD -> main");
    assert!(loader::parse_commit_header("malformed").is_none());

    let raw_history = format!("\x1e{header}\x1esrc/new.rs\n");
    let (commits, paths) = loader::parse_file_history(&raw_history, "src/old.rs");
    assert_eq!(commits.len(), 1);
    assert_eq!(paths.get("abc1234").map(String::as_str), Some("src/new.rs"));

    let status_out = Command::new("sh")
        .args(["-c", "printf 'A\\0a.rs\\0M\\0b.rs\\0R100\\0old.rs\\0new.rs\\0'"])
        .output()
        .unwrap();
    let statuses = loader::parse_name_status(status_out).unwrap();
    assert_eq!(statuses.get("a.rs"), Some(&ChangeStatus::Added));
    assert_eq!(statuses.get("b.rs"), Some(&ChangeStatus::Modified));
    assert_eq!(statuses.get("new.rs"), Some(&ChangeStatus::Renamed));

    let numstat_out = Command::new("sh")
        .args(["-c", "printf '5\\t2\\ta.rs\\0-\\t-\\timg.png\\0'"])
        .output()
        .unwrap();
    let stats = loader::parse_diff_stats(numstat_out).unwrap();
    assert_eq!(stats.len(), 2);
    assert_eq!(stats[0].additions, Some(5));
    assert_eq!(stats[0].deletions, Some(2));
    assert_eq!(stats[1].additions, None);
    assert_eq!(stats[1].path, "img.png");
}

#[test]
fn local_git_history_loader_reads_real_repository() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    run_git_ok(root, &["init", "-b", "main"]);
    run_git_ok(root, &["config", "user.name", "Glint Bot"]);
    run_git_ok(root, &["config", "user.email", "bot@example.test"]);

    std::fs::write(root.join("a.txt"), "hello\n").unwrap();
    run_git_ok(root, &["add", "a.txt"]);
    run_git_ok(root, &["commit", "-m", "init"]);

    run_git_ok(root, &["checkout", "-b", "feature"]);
    std::fs::write(root.join("b.txt"), "world\n").unwrap();
    run_git_ok(root, &["add", "b.txt"]);
    run_git_ok(root, &["commit", "-m", "add b"]);

    let loader = LocalGitHistoryLoader;
    let loaded = futures::executor::block_on(loader.load_history(GitHistoryQuery {
        root: root.to_path_buf(),
        compare_branch: "main".into(),
        limit: 10,
        file_filter: None,
    }))
    .unwrap();
    assert_eq!(loaded.data.current_branch, "feature");
    assert_eq!(loaded.data.commits.len(), 2);
    let cmp = loaded.data.comparison.expect("comparison present");
    assert_eq!(cmp.current_count, 1);
    assert_eq!(cmp.target_count, 0);

    let file_loaded = futures::executor::block_on(loader.load_history(GitHistoryQuery {
        root: root.to_path_buf(),
        compare_branch: "main".into(),
        limit: 10,
        file_filter: Some("b.txt".into()),
    }))
    .unwrap();
    assert_eq!(file_loaded.data.commits.len(), 1);
    let head_id = file_loaded.data.commits[0].id.clone();
    assert_eq!(file_loaded.file_paths.get(&head_id).map(String::as_str), Some("b.txt"));

    let details = futures::executor::block_on(loader.load_commit_details(root.to_path_buf(), head_id))
        .unwrap();
    assert_eq!(details.author, "Glint Bot");
    assert_eq!(details.files.len(), 1);
    assert_eq!(details.files[0].path, "b.txt");
    assert_eq!(details.files[0].status, Some(ChangeStatus::Added));
}

#[gpui::test]
fn git_history_panel_supports_slots_pagination_selection_and_close(
    cx: &mut gpui::TestAppContext,
) {
    cx.executor().allow_parking();
    let loader = Arc::new(RecordingLoader::new());
    let queries = loader.queries.clone();
    let detail_calls = loader.detail_calls.clone();
    let events: Rc<RefCell<Vec<GitHistoryPanelEvent>>> = Rc::new(RefCell::new(Vec::new()));
    let events_sub = events.clone();
    let loader_dyn: Arc<dyn GitHistoryLoader> = loader;

    let (panel, window) = cx.add_window_view(|_, cx| {
        let mut panel = GitHistoryPanel::with_config(
            GitHistoryPanelConfig {
                root: Some(PathBuf::from("/fake/repo")),
                compare_branch: "main".into(),
                page_size: 25,
                loader: Some(loader_dyn),
                ..Default::default()
            },
            cx,
        );
        panel.register_leading_item(
            GitHistoryToolbarItem::custom("lead-a", |_, _, _| div().child("A").into_any_element())
                .order(10),
            cx,
        );
        panel.register_leading_item(
            GitHistoryToolbarItem::custom("lead-b", |_, _, _| div().child("B").into_any_element())
                .order(1),
            cx,
        );
        panel.register_toolbar_icon("tb-1", Icon::Plus, "Custom", |_, _| {}, cx);
        panel.register_toolbar_icon("tb-2", Icon::Settings, "Settings", |_, _| {}, cx);
        panel
    });
    window.update(|_, cx| {
        cx.subscribe(&panel, move |_, event: &GitHistoryPanelEvent, _| {
            events_sub.borrow_mut().push(event.clone());
        })
        .detach();
    });
    window.simulate_resize(size(px(960.), px(320.)));
    window.run_until_parked();

    panel.read_with(window, |p, _| {
        assert_eq!(p.leading_item_ids(), vec!["lead-b", "lead-a"]);
        assert_eq!(p.toolbar_item_ids(), vec!["tb-1", "tb-2"]);
    });

    panel.update(window, |p, cx| {
        assert!(p.unregister_toolbar_item("tb-1", cx));
        assert_eq!(p.toolbar_item_ids(), vec!["tb-2"]);
        p.graph().update(cx, |_, cx| cx.emit(GitGraphEvent::LoadMore));
    });
    window.run_until_parked();

    panel.update(window, |p, cx| {
        p.show_file_history("lib.rs", cx);
    });
    window.run_until_parked();

    panel.update(window, |p, cx| {
        p.select_commit("abcdef123456", cx);
    });
    window.run_until_parked();

    panel.update(window, |p, cx| {
        p.graph()
            .update(cx, |_, cx| cx.emit(GitGraphEvent::CompareBranch("dev".into())));
    });
    window.run_until_parked();

    let recorded = queries.lock().unwrap().clone();
    assert!(recorded.iter().any(|q| q.limit == 25));
    assert!(recorded.iter().any(|q| q.limit == 50));
    assert!(recorded.iter().any(|q| q.file_filter.as_deref() == Some("lib.rs")));
    assert!(recorded.iter().any(|q| q.compare_branch == "dev"));
    assert_eq!(
        detail_calls.lock().unwrap().as_slice(),
        &[(PathBuf::from("/fake/repo"), "abcdef123456".to_owned())]
    );
    assert!(events.borrow().iter().any(|e| {
        matches!(
            e,
            GitHistoryPanelEvent::SelectCommit {
                commit_id,
                file_path: Some(path),
            } if commit_id == "abcdef123456" && path == "renamed/lib.rs"
        )
    }));

    let close = window.debug_bounds("glint-git-history-close").unwrap();
    window.simulate_click(close.center(), Default::default());
    window.run_until_parked();
    assert!(
        events
            .borrow()
            .contains(&GitHistoryPanelEvent::CloseRequested)
    );
}
