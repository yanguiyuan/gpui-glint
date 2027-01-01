use super::*;
use crate::components::{
    ChangeStatus, DiffLine, DiffLineKind, DiffStyle, GitCommitDetails, GitCommitFile,
};
use gpui::{TestAppContext, px, size};
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

struct MockCommitLoader {
    file_count: usize,
    diff_calls: Arc<AtomicUsize>,
}

impl CommitDetailLoader for MockCommitLoader {
    fn load_details(
        &self,
        _root: PathBuf,
        commit_id: String,
    ) -> CommitDetailFuture<GitCommitDetails> {
        let files = (0..self.file_count)
            .map(|i| GitCommitFile {
                path: format!("src/file_{i}.rs"),
                additions: Some(1),
                deletions: Some(1),
                status: Some(ChangeStatus::Modified),
            })
            .collect();
        Box::pin(async move {
            Ok(GitCommitDetails {
                id: commit_id,
                parents: vec!["0000000".into()],
                author: "Alice".into(),
                authored_at: "2026-12-31T14:20:46+08:00".into(),
                committer: "Alice".into(),
                committed_at: "2026-12-31T14:20:46+08:00".into(),
                message: "feat: demo commit\n\nDetailed commit body.".into(),
                files,
            })
        })
    }

    fn load_file_diff(
        &self,
        _root: PathBuf,
        _commit_id: String,
        path: String,
    ) -> CommitDetailFuture<CommitFileDiff> {
        self.diff_calls.fetch_add(1, Ordering::SeqCst);
        Box::pin(async move {
            Ok(CommitFileDiff::Lines(vec![
                DiffLine {
                    kind: DiffLineKind::Deleted,
                    old_number: Some(1),
                    new_number: None,
                    text: format!("// old {path}").into(),
                },
                DiffLine {
                    kind: DiffLineKind::Added,
                    old_number: None,
                    new_number: Some(1),
                    text: format!("// new {path}").into(),
                },
            ]))
        })
    }
}

#[test]
fn parses_unified_diff_lines_with_numbers() {
    let patch = "\
diff --git a/src/a.rs b/src/a.rs
index 1111111..2222222 100644
--- a/src/a.rs
+++ b/src/a.rs
@@ -10,3 +10,3 @@ fn demo() {
 let a = 1;
-let b = 2;
+let b = 3;
 let c = 4;
";
    let lines = parse_unified_diff_lines(patch);
    assert_eq!(lines.len(), 4);
    assert_eq!(lines[0].kind, DiffLineKind::Context);
    assert_eq!((lines[0].old_number, lines[0].new_number), (Some(10), Some(10)));
    assert_eq!(lines[1].kind, DiffLineKind::Deleted);
    assert_eq!((lines[1].old_number, lines[1].new_number), (Some(11), None));
    assert_eq!(lines[2].kind, DiffLineKind::Added);
    assert_eq!((lines[2].old_number, lines[2].new_number), (None, Some(11)));
    assert_eq!(lines[3].kind, DiffLineKind::Context);
    assert_eq!((lines[3].old_number, lines[3].new_number), (Some(12), Some(12)));
}

#[test]
fn local_commit_detail_loader_reads_real_git_repo() {
    let dir = tempfile::tempdir().unwrap();
    let run = |args: &[&str]| {
        let out = crate::process::background_command("git")
            .current_dir(dir.path())
            .args(args)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "git {:?} failed: {}",
            args,
            String::from_utf8_lossy(&out.stderr)
        );
    };
    run(&["init"]);
    run(&["config", "user.name", "Test"]);
    run(&["config", "user.email", "test@example.com"]);
    std::fs::write(dir.path().join("hello.rs"), "fn main() {}\n").unwrap();
    run(&["add", "hello.rs"]);
    run(&["commit", "-m", "initial"]);

    let loader = LocalCommitDetailLoader;
    let details =
        futures::executor::block_on(loader.load_details(dir.path().to_path_buf(), "HEAD".into()))
            .unwrap();
    assert_eq!(details.files.len(), 1);
    assert_eq!(details.files[0].path, "hello.rs");

    let diff = futures::executor::block_on(loader.load_file_diff(
        dir.path().to_path_buf(),
        details.id,
        "hello.rs".into(),
    ))
    .unwrap();
    match diff {
        CommitFileDiff::Lines(lines) => {
            assert!(
                lines
                    .iter()
                    .any(|l| l.kind == DiffLineKind::Added && l.text.contains("fn main"))
            );
        }
        other => panic!("expected lines, got {other:?}"),
    }
}

#[gpui::test]
fn commit_detail_panel_auto_expands_lazy_loads_and_emits_events(cx: &mut TestAppContext) {
    let diff_calls = Arc::new(AtomicUsize::new(0));
    let loader = Arc::new(MockCommitLoader {
        file_count: 12,
        diff_calls: diff_calls.clone(),
    });
    let (panel, window) = cx.add_window_view(|_, cx| {
        CommitDetailPanel::with_config(
            CommitDetailPanelConfig {
                root: Some(PathBuf::from("/tmp")),
                commit: "abcdef123456".into(),
                auto_load: false,
                loader: Some(loader),
                ..Default::default()
            },
            cx,
        )
    });
    let events = Rc::new(RefCell::new(Vec::<CommitDetailPanelEvent>::new()));
    let events_sub = events.clone();

    window.update(|_, cx| {
        cx.subscribe(&panel, move |_, event: &CommitDetailPanelEvent, _| {
            events_sub.borrow_mut().push(event.clone());
        })
        .detach();
    });
    window.simulate_resize(size(px(1000.), px(700.)));

    panel.update(window, |p, cx| p.refresh(cx));
    window.run_until_parked();

    panel.read_with(window, |p, _| {
        assert_eq!(p.file_count(), 12);
        assert_eq!(p.is_file_collapsed(0), Some(false));
        assert_eq!(p.is_file_collapsed(9), Some(false));
        assert_eq!(p.is_file_collapsed(10), Some(true));
        assert_eq!(p.is_file_collapsed(11), Some(true));
    });
    assert_eq!(diff_calls.load(Ordering::SeqCst), 10);

    // Expanding file 10 triggers lazy load.
    panel.update(window, |p, cx| p.toggle_file(10, cx));
    window.run_until_parked();
    assert_eq!(diff_calls.load(Ordering::SeqCst), 11);

    // Collapse all then toggle style/wrap.
    let toggle_all = window.debug_bounds("commit-detail-toggle-all").unwrap();
    window.simulate_click(toggle_all.center(), Default::default());
    window.run_until_parked();
    panel.read_with(window, |p, _| {
        assert_eq!(p.is_file_collapsed(0), Some(true));
    });
    for sel in ["commit-detail-style-toggle", "commit-detail-wrap-toggle"] {
        let bounds = window.debug_bounds(sel).unwrap();
        window.simulate_click(bounds.center(), Default::default());
        window.run_until_parked();
    }

    let recorded = events.borrow().clone();
    assert!(recorded.contains(&CommitDetailPanelEvent::DetailsLoaded {
        commit: "abcdef123456".into(),
        file_count: 12,
    }));
    assert!(recorded.contains(&CommitDetailPanelEvent::DiffStyleChanged(DiffStyle::Bridge)));
    assert!(recorded.contains(&CommitDetailPanelEvent::SoftWrapChanged(false)));
}
