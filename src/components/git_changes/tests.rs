use super::*;
use crate::components::{ChangeNavigationEvent, ChangeRow, ChangeStatus, Icon};
use gpui::{div, prelude::*, px, size};
use std::cell::RefCell;
use std::collections::HashSet;
use std::path::PathBuf;
use std::process::Command;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

fn run_git_ok(dir: &std::path::Path, args: &[&str]) {
    let status = Command::new("git")
        .current_dir(dir)
        .args(args)
        .status()
        .expect("git must be installed");
    assert!(status.success(), "git {:?} failed", args);
}

#[test]
fn build_change_rows_groups_compacts_and_collapses() {
    let entries = vec![
        GitChangeEntry {
            path: "crates/glint-ide/src/workspace/mod.rs".into(),
            status: ChangeStatus::Modified,
            staged: false,
            additions: Some(10),
            deletions: Some(2),
            binary: false,
        },
        GitChangeEntry {
            path: "crates/glint-ide/src/workspace/render.rs".into(),
            status: ChangeStatus::Modified,
            staged: false,
            additions: Some(1),
            deletions: Some(1),
            binary: false,
        },
        GitChangeEntry {
            path: "README.md".into(),
            status: ChangeStatus::Modified,
            staged: true,
            additions: Some(3),
            deletions: Some(0),
            binary: false,
        },
    ];

    let rows = build_change_rows(&entries, &HashSet::new());
    assert!(matches!(
        &rows[0],
        ChangeRow::Group { title, count: 1, staged: Some(true) } if title == "已暂存"
    ));
    assert!(matches!(
        &rows[1],
        ChangeRow::File { path, staged: true, .. } if path == "README.md"
    ));
    assert!(matches!(
        &rows[2],
        ChangeRow::Group { title, count: 2, staged: Some(false) } if title == "未暂存"
    ));
    assert!(matches!(
        &rows[3],
        ChangeRow::Directory { label, count: 2, collapsed: false, .. }
            if label == "crates/glint-ide/src/workspace"
    ));

    let mut collapsed = HashSet::new();
    collapsed.insert((false, "crates/glint-ide/src/workspace".to_owned()));
    let collapsed_rows = build_change_rows(&entries, &collapsed);
    assert_eq!(collapsed_rows.len(), 4);
}

#[test]
fn local_git_changes_service_end_to_end_stage_commit_undo_and_stash() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    run_git_ok(root, &["init", "-b", "main"]);
    run_git_ok(root, &["config", "user.name", "Glint Bot"]);
    run_git_ok(root, &["config", "user.email", "bot@example.test"]);

    std::fs::write(root.join("a.txt"), "one\n").unwrap();
    run_git_ok(root, &["add", "a.txt"]);
    run_git_ok(root, &["commit", "-m", "initial"]);

    std::fs::write(root.join("a.txt"), "one\ntwo\n").unwrap();
    std::fs::write(root.join("b.txt"), "new\n").unwrap();

    let svc = LocalGitChangesService;
    let snap = futures::executor::block_on(svc.load_changes(root.to_path_buf())).unwrap();
    assert_eq!(snap.staged_count(), 0);
    assert_eq!(snap.unstaged_count(), 2);

    let staged = futures::executor::block_on(svc.stage(
        root.to_path_buf(),
        GitStageTarget::Files(vec!["a.txt".into()]),
        true,
    ))
    .unwrap();
    assert_eq!(staged.staged_count(), 1);
    assert_eq!(staged.unstaged_count(), 1);

    futures::executor::block_on(svc.commit(root.to_path_buf(), "second commit".into(), false, false))
        .unwrap();
    let summary = futures::executor::block_on(svc.load_summary(root.to_path_buf())).unwrap();
    let last = summary.last_commit.expect("last commit present");
    assert_eq!(last.summary, "second commit");
    assert!(last.can_undo_to_staged);

    futures::executor::block_on(svc.undo_last_commit(root.to_path_buf())).unwrap();
    let after_undo = futures::executor::block_on(svc.load_changes(root.to_path_buf())).unwrap();
    assert_eq!(after_undo.staged_count(), 1);

    futures::executor::block_on(svc.run_stash(root.to_path_buf(), GitStashAction::Push)).unwrap();
    let stashes = futures::executor::block_on(svc.list_stashes(root.to_path_buf())).unwrap();
    assert_eq!(stashes.len(), 1);
    let files = futures::executor::block_on(
        svc.stash_files(root.to_path_buf(), stashes[0].reference.clone()),
    )
    .unwrap();
    assert!(!files.is_empty());
    futures::executor::block_on(
        svc.run_stash(root.to_path_buf(), GitStashAction::Drop(stashes[0].reference.clone())),
    )
    .unwrap();
    assert!(
        futures::executor::block_on(svc.list_stashes(root.to_path_buf()))
            .unwrap()
            .is_empty()
    );
}

#[derive(Default)]
struct MockState {
    entries: Vec<GitChangeEntry>,
    commits: Vec<(String, bool, bool)>,
    undone: usize,
    stash_actions: Vec<GitStashAction>,
}

struct MockGitChangesService {
    state: Arc<Mutex<MockState>>,
}

impl GitChangesService for MockGitChangesService {
    fn load_changes(&self, _root: PathBuf) -> GitChangesFuture<GitChangesSnapshot> {
        let entries = self.state.lock().unwrap().entries.clone();
        Box::pin(async move {
            Ok(GitChangesSnapshot {
                entries,
                has_conflicts: false,
            })
        })
    }

    fn stage(
        &self,
        _root: PathBuf,
        target: GitStageTarget,
        staged: bool,
    ) -> GitChangesFuture<GitChangesSnapshot> {
        let state = self.state.clone();
        Box::pin(async move {
            let mut st = state.lock().unwrap();
            for entry in &mut st.entries {
                let hit = match &target {
                    GitStageTarget::Files(paths) => paths.contains(&entry.path),
                    GitStageTarget::Group { layer } => entry.staged == *layer,
                    GitStageTarget::Directory { path, layer } => {
                        entry.staged == *layer && entry.path.starts_with(path.as_str())
                    }
                };
                if hit {
                    entry.staged = staged;
                }
            }
            Ok(GitChangesSnapshot {
                entries: st.entries.clone(),
                has_conflicts: false,
            })
        })
    }

    fn discard(&self, _root: PathBuf, _paths: Vec<String>) -> GitChangesFuture<GitChangesSnapshot> {
        self.load_changes(_root)
    }

    fn load_summary(&self, _root: PathBuf) -> GitChangesFuture<GitCommitSummary> {
        Box::pin(async {
            Ok(GitCommitSummary {
                last_commit: Some(GitLastCommit {
                    id: "deadbeef1234".into(),
                    summary: "feat: initial".into(),
                    message: "feat: initial".into(),
                    date: "2026-12-31".into(),
                    can_undo_to_staged: true,
                }),
                branch_sync: Some(GitSyncStatus {
                    upstream: Some("origin/main".into()),
                    ahead: 2,
                    behind: 0,
                }),
                operation: None,
            })
        })
    }

    fn commit(
        &self,
        _root: PathBuf,
        message: String,
        amend: bool,
        push: bool,
    ) -> GitChangesFuture<String> {
        let state = self.state.clone();
        Box::pin(async move {
            let mut st = state.lock().unwrap();
            st.commits.push((message, amend, push));
            st.entries.retain(|e| !e.staged);
            Ok("已提交".into())
        })
    }

    fn sync_branch(&self, _root: PathBuf) -> GitChangesFuture<String> {
        Box::pin(async { Ok("已同步".into()) })
    }

    fn undo_last_commit(&self, _root: PathBuf) -> GitChangesFuture<String> {
        let state = self.state.clone();
        Box::pin(async move {
            state.lock().unwrap().undone += 1;
            Ok("已撤销".into())
        })
    }

    fn continue_operation(
        &self,
        _root: PathBuf,
        _message: Option<String>,
    ) -> GitChangesFuture<String> {
        Box::pin(async { Ok("已继续".into()) })
    }

    fn abort_operation(&self, _root: PathBuf) -> GitChangesFuture<String> {
        Box::pin(async { Ok("已中止".into()) })
    }

    fn list_stashes(&self, _root: PathBuf) -> GitChangesFuture<Vec<GitStashItem>> {
        Box::pin(async {
            Ok(vec![GitStashItem {
                reference: "stash@{0}".into(),
                message: "wip changes".into(),
                branch: "main".into(),
                date_label: "2 minutes ago".into(),
            }])
        })
    }

    fn stash_files(
        &self,
        _root: PathBuf,
        _reference: String,
    ) -> GitChangesFuture<Vec<GitStashFileItem>> {
        Box::pin(async {
            Ok(vec![GitStashFileItem {
                path: "src/lib.rs".into(),
                additions: Some(4),
                deletions: Some(1),
                untracked: false,
            }])
        })
    }

    fn run_stash(&self, _root: PathBuf, action: GitStashAction) -> GitChangesFuture<String> {
        let state = self.state.clone();
        Box::pin(async move {
            state.lock().unwrap().stash_actions.push(action);
            Ok("完成".into())
        })
    }
}

#[gpui::test]
fn git_changes_panel_supports_slots_stage_commit_stash_and_undo(cx: &mut gpui::TestAppContext) {
    cx.executor().allow_parking();
    let mock_state = Arc::new(Mutex::new(MockState {
        entries: vec![GitChangeEntry {
            path: "src/main.rs".into(),
            status: ChangeStatus::Modified,
            staged: false,
            additions: Some(5),
            deletions: Some(2),
            binary: false,
        }],
        ..Default::default()
    }));
    let service: Arc<dyn GitChangesService> = Arc::new(MockGitChangesService {
        state: mock_state.clone(),
    });
    let events: Rc<RefCell<Vec<GitChangesPanelEvent>>> = Rc::new(RefCell::new(Vec::new()));
    let events_sub = events.clone();

    let (panel, window) = cx.add_window_view(|_, cx| {
        let mut panel = GitChangesPanel::with_config(
            GitChangesPanelConfig {
                root: Some(PathBuf::from("/mock/repo")),
                service: Some(service),
                auto_load: false,
                ..Default::default()
            },
            cx,
        );
        panel.register_toolbar_icon("extra", Icon::Settings, "Extra", |_, _| {}, cx);
        panel.set_commit_accessory_builder(
            Some(Rc::new(|_, _, _, _| div().child("AI").into_any_element())),
            cx,
        );
        panel
    });
    window.update(|_, cx| {
        cx.subscribe(&panel, move |_, event: &GitChangesPanelEvent, _| {
            events_sub.borrow_mut().push(event.clone());
        })
        .detach();
    });
    panel.update(window, |p, cx| p.refresh(cx));
    window.simulate_resize(size(px(300.), px(640.)));
    window.run_until_parked();

    panel.read_with(window, |p, _| {
        assert_eq!(p.toolbar_item_ids(), vec!["extra"]);
        assert_eq!(p.staged_count(), 0);
        assert_eq!(p.unstaged_count(), 1);
    });
    assert!(events.borrow().iter().any(|e| matches!(
        e,
        GitChangesPanelEvent::ChangesLoaded {
            staged_count: 0,
            unstaged_count: 1,
            has_conflicts: false
        }
    )));

    // Stage file via ChangeNavigationEvent.
    panel.update(window, |p, cx| {
        p.change_navigation().update(cx, |_, cx| {
            cx.emit(ChangeNavigationEvent::Stage {
                paths: vec!["src/main.rs".into()],
                staged: true,
            });
        });
    });
    window.run_until_parked();
    panel.read_with(window, |p, _| {
        assert_eq!(p.staged_count(), 1);
        assert_eq!(p.unstaged_count(), 0);
    });

    // Write commit message and click submit.
    panel.update(window, |p, cx| {
        p.commit_editor().update(cx, |editor, cx| {
            editor.set_value("feat: update main", cx);
        });
    });
    window.run_until_parked();
    let submit = window.debug_bounds("glint-git-changes-submit").unwrap();
    window.simulate_click(submit.center(), Default::default());
    window.run_until_parked();
    assert_eq!(
        mock_state.lock().unwrap().commits,
        vec![("feat: update main".into(), false, false)]
    );
    panel.read_with(window, |p, cx| {
        assert!(p.commit_editor().read(cx).value().is_empty());
    });

    // Click undo last commit bar button.
    let undo = window.debug_bounds("glint-git-undo-last-commit").unwrap();
    window.simulate_click(undo.center(), Default::default());
    window.run_until_parked();
    assert_eq!(mock_state.lock().unwrap().undone, 1);

    // Click last commit summary to emit OpenCommit.
    let last_bar = window.debug_bounds("glint-git-last-commit-bar").unwrap();
    window.simulate_click(
        gpui::point(last_bar.left() + px(24.), last_bar.center().y),
        Default::default(),
    );
    window.run_until_parked();
    assert!(
        events
            .borrow()
            .contains(&GitChangesPanelEvent::OpenCommit("deadbeef1234".into()))
    );
}
