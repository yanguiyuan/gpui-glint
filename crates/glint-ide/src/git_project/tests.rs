use super::*;
use gpui_glint::components::DiffLine;

#[tokio::test]
async fn worktree_creation_and_removal_preserve_branches_and_local_changes() {
    let parent = tempfile::tempdir().unwrap();
    let main = parent.path().join("gpui-glint");
    std::fs::create_dir(&main).unwrap();
    git(&main, &["init", "-b", "master"]);
    commit(&main, "initial");
    let repo = repository(&main).await.unwrap().unwrap();
    let path = worktree_path(&repo, "feat/abc-ef").unwrap();
    #[cfg(windows)]
    assert!(
        !path.to_string_lossy().contains('/'),
        "Windows preview and Git destination must use native separators"
    );
    assert_eq!(
        path,
        repo.worktree
            .parent()
            .unwrap()
            .join("worktree/gpui-glint/feat/abc-ef")
    );
    assert_eq!(
        create_worktree(&main, "feat/abc-ef").await.unwrap(),
        BranchSelection::Worktree(path.clone())
    );
    assert_eq!(git(&main, &["branch", "--show-current"]), "master");
    let linked = repository(&path).await.unwrap().unwrap();
    assert_eq!(linked.current, "feat/abc-ef");
    assert_eq!(
        worktree_path(&linked, "feat/next").unwrap(),
        repo.worktree
            .parent()
            .unwrap()
            .join("worktree/gpui-glint/feat/next")
    );
    let tree = linked
        .worktrees
        .iter()
        .find(|tree| tree.path == path)
        .unwrap()
        .clone();
    assert!(remove_worktree(&path, &tree).await.is_err());
    assert!(remove_worktree(&path, &linked.worktrees[0]).await.is_err());
    std::fs::write(path.join("draft.txt"), "keep untracked").unwrap();
    assert!(remove_worktree(&main, &tree).await.is_err());
    assert_eq!(
        std::fs::read_to_string(path.join("draft.txt")).unwrap(),
        "keep untracked"
    );
    std::fs::remove_file(path.join("draft.txt")).unwrap();
    std::fs::write(path.join("file.txt"), "keep tracked").unwrap();
    assert!(remove_worktree(&main, &tree).await.is_err());
    assert_eq!(
        std::fs::read_to_string(path.join("file.txt")).unwrap(),
        "keep tracked"
    );
    std::fs::write(path.join("file.txt"), "initial").unwrap();
    git(&main, &["worktree", "lock", path.to_str().unwrap()]);
    assert!(remove_worktree(&main, &tree).await.is_err());
    git(&main, &["worktree", "unlock", path.to_str().unwrap()]);
    assert!(create_worktree(&main, "feat/abc-ef").await.is_err());
    for invalid in [
        "../escape",
        "/absolute",
        "feat/../../escape",
        "feat\\escape",
        "C:/escape",
        "-option",
        "bad name",
        "@{-1}",
    ] {
        assert!(create_worktree(&main, invalid).await.is_err(), "{invalid}");
    }
    let mut stale = tree.clone();
    stale.head = "stale".into();
    assert!(remove_worktree(&main, &stale).await.is_err());
    remove_worktree(&main, &tree).await.unwrap();
    assert!(!path.exists());
    assert!(
        repository(&main)
            .await
            .unwrap()
            .unwrap()
            .branches
            .contains(&"feat/abc-ef".into())
    );
    assert!(remove_worktree(&main, &tree).await.is_err());
}

#[test]
fn remote_worktree_path_uses_remote_parent_and_main_project() {
    let repo = Repository {
        current: "main".into(),
        branches: vec![],
        worktree: PathBuf::from("ssh://user@host/work/worktree/demo/feat/old"),
        common_dir: PathBuf::from("ssh://user@host/work/demo/.git"),
        worktrees: vec![Worktree {
            path: PathBuf::from("ssh://user@host/work/demo"),
            ..Default::default()
        }],
    };
    assert_eq!(
        worktree_path(&repo, "feat/abc-ef").unwrap(),
        PathBuf::from("ssh://user@host/work/worktree/demo/feat/abc-ef")
    );
}

#[test]
fn worktree_porcelain_preserves_paths_and_state_flags() {
    let trees = parse_worktrees(Path::new("."), b"worktree /tmp/main\0HEAD abc\0branch refs/heads/main\0\0worktree /tmp/space \xe4\xb8\xad\xe6\x96\x87\nline\0HEAD def\0detached\0locked maintenance\0prunable missing directory\0\0worktree /tmp/bare\0bare\0\0").unwrap();
    assert_eq!(trees.len(), 3);
    assert_eq!(trees[0].branch.as_deref(), Some("refs/heads/main"));
    assert_eq!(trees[1].path, PathBuf::from("/tmp/space 中文\nline"));
    assert!(trees[1].detached);
    assert_eq!(trees[1].locked.as_deref(), Some("maintenance"));
    assert_eq!(trees[1].prunable.as_deref(), Some("missing directory"));
    assert!(trees[2].bare);
    let remote = parse_worktrees(
        Path::new("ssh://user@example.test:2222/repo"),
        b"worktree /other/worktree\0branch refs/heads/feature\0\0",
    )
    .unwrap();
    assert!(crate::ssh_project::is_remote(&remote[0].path));
    assert_eq!(
        crate::ssh_project::Remote::from_path(&remote[0].path)
            .unwrap()
            .directory,
        "/other/worktree"
    );
}

#[tokio::test]
async fn occupied_branches_open_worktrees_and_stale_occupancy_never_switches() {
    let main = init();
    commit(main.path(), "base");
    let parent = tempfile::tempdir().unwrap();
    let linked = parent.path().join("linked 中文 spaces");
    git(
        main.path(),
        &["worktree", "add", "-b", "feature", linked.to_str().unwrap()],
    );
    git(
        main.path(),
        &[
            "worktree",
            "lock",
            "--reason",
            "keep",
            linked.to_str().unwrap(),
        ],
    );
    std::fs::write(main.path().join("draft.txt"), "main-only").unwrap();
    std::fs::write(linked.join("draft.txt"), "linked-only").unwrap();
    let repo = repository(main.path()).await.unwrap().unwrap();
    let tree = repo
        .worktrees
        .iter()
        .find(|tree| tree.branch.as_deref() == Some("refs/heads/feature"))
        .unwrap();
    assert!(tree.locked.is_some());
    assert_eq!(
        select_branch(main.path(), "feature", Some(&tree.path))
            .await
            .unwrap(),
        BranchSelection::Worktree(tree.path.clone())
    );
    assert_eq!(
        select_worktree(main.path(), &tree.path).await.unwrap(),
        BranchSelection::Worktree(tree.path.clone())
    );
    assert!(select_worktree(main.path(), parent.path()).await.is_err());
    assert_eq!(
        git(main.path(), &["symbolic-ref", "--short", "HEAD"]),
        "master"
    );
    assert_eq!(
        std::fs::read_to_string(linked.join("draft.txt")).unwrap(),
        "linked-only"
    );
    assert!(
        select_branch(main.path(), "feature", None)
            .await
            .unwrap_err()
            .contains("占用已变化")
    );
    assert_eq!(
        git(main.path(), &["symbolic-ref", "--short", "HEAD"]),
        "master"
    );
    git(main.path(), &["branch", "free"]);
    assert!(
        select_branch(main.path(), "free", Some(&tree.path))
            .await
            .is_err()
    );
    assert_eq!(
        git(main.path(), &["symbolic-ref", "--short", "HEAD"]),
        "master"
    );
    assert_eq!(
        select_branch(main.path(), "free", None).await.unwrap(),
        BranchSelection::Switched
    );
    assert_eq!(
        git(main.path(), &["symbolic-ref", "--short", "HEAD"]),
        "free"
    );
}
fn git(root: &Path, args: &[&str]) -> String {
    let output = std::process::Command::new("git")
        .current_dir(root)
        .args([
            "-c",
            "user.name=GitGraph Test",
            "-c",
            "user.email=test@example.invalid",
            "-c",
            "commit.gpgsign=false",
            "-c",
            "core.hooksPath=disabled-hooks",
        ])
        .args(args)
        .output()
        .unwrap();
    text(output).unwrap()
}
fn init() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    git(dir.path(), &["init", "-b", "master"]);
    dir
}
fn commit(root: &Path, value: &str) {
    std::fs::write(root.join("file.txt"), value).unwrap();
    git(root, &["add", "file.txt"]);
    git(root, &["commit", "-m", value]);
}

#[tokio::test]
async fn current_head_reads_branch_of_each_worktree() {
    let plain = tempfile::tempdir().unwrap();
    assert_eq!(current_head(plain.path()).await.unwrap(), None);
    let repo = init();
    let root = repo.path();
    assert_eq!(current_head(root).await.unwrap().as_deref(), Some("master"));
    commit(root, "initial");
    let worktree = plain.path().join("feature");
    git(
        root,
        &[
            "worktree",
            "add",
            "-b",
            "feature/ui",
            worktree.to_str().unwrap(),
        ],
    );
    assert_eq!(
        current_head(&worktree).await.unwrap().as_deref(),
        Some("feature/ui")
    );
    assert_eq!(current_head(root).await.unwrap().as_deref(), Some("master"));
    git(&worktree, &["switch", "--detach"]);
    let short = git(&worktree, &["rev-parse", "--short", "HEAD"]);
    assert_eq!(
        current_head(&worktree).await.unwrap(),
        Some(format!("分离 HEAD · {short}"))
    );
}

#[tokio::test]
async fn structured_files_and_historical_diff_handle_root_rename_delete_and_binary() {
    use gpui_glint::components::DiffLineKind;
    let dir = init();
    let root = dir.path();
    let original = "中文 [v1] file.txt";
    std::fs::write(root.join(original), "committed text\n").unwrap();
    git(root, &["add", "--", original]);
    git(root, &["commit", "-m", "Root commit\n\nDetails body"]);
    let id = git(root, &["rev-parse", "HEAD"]);
    let info = details(root, &id).await.unwrap();
    assert_eq!(info.id, id);
    assert!(info.parents.is_empty());
    assert_eq!(info.files[0].path, original);
    assert_eq!(info.files[0].additions, Some(1));
    assert!(info.message.contains("Details body"));
    let lines = file_diff(root, &id, original).await.unwrap();
    assert!(
        lines
            .iter()
            .any(|l| l.kind == DiffLineKind::Added && l.text.as_ref() == "committed text")
    );

    git(root, &["mv", "--", original, "renamed.txt"]);
    git(root, &["commit", "-m", "Rename"]);
    let renamed = git(root, &["rev-parse", "HEAD"]);
    let info = details(root, &renamed).await.unwrap();
    assert_eq!(info.files.len(), 2); // Explicit delete/add keeps exact paths without rename heuristics.
    std::fs::write(root.join("renamed.txt"), "uncommitted content").unwrap();
    let lines = file_diff(root, &renamed, "renamed.txt").await.unwrap();
    assert!(lines.iter().any(|l| l.text.as_ref() == "committed text"));
    assert!(!lines.iter().any(|l| l.text.contains("uncommitted")));
    assert!(
        file_diff(root, &renamed, original)
            .await
            .unwrap()
            .iter()
            .any(|l| l.kind == DiffLineKind::Deleted)
    );

    git(root, &["rm", "-f", "renamed.txt"]);
    git(root, &["commit", "-m", "Delete"]);
    let deleted = git(root, &["rev-parse", "HEAD"]);
    assert!(
        file_diff(root, &deleted, "renamed.txt")
            .await
            .unwrap()
            .iter()
            .any(|l| l.kind == DiffLineKind::Deleted)
    );

    std::fs::write(root.join("binary.dat"), [0, 1, 2, 3]).unwrap();
    git(root, &["add", "binary.dat"]);
    git(root, &["commit", "-m", "Binary"]);
    let binary = git(root, &["rev-parse", "HEAD"]);
    assert_eq!(
        details(root, &binary).await.unwrap().files[0].additions,
        None
    );
    assert!(
        file_diff(root, &binary, "binary.dat")
            .await
            .unwrap_err()
            .to_string()
            .contains("二进制")
    );
    assert!(file_diff(root, &binary, "unrelated.txt").await.is_err());
}
#[tokio::test]
async fn merge_details_and_diff_compare_against_first_parent() {
    let dir = init();
    let root = dir.path();
    commit(root, "base");
    git(root, &["checkout", "-b", "feature"]);
    std::fs::write(root.join("feature.txt"), "feature\n").unwrap();
    git(root, &["add", "feature.txt"]);
    git(root, &["commit", "-m", "Feature file"]);
    git(root, &["checkout", "master"]);
    commit(root, "master update");
    git(
        root,
        &["merge", "--no-ff", "feature", "-m", "Merge feature"],
    );
    let id = git(root, &["rev-parse", "HEAD"]);
    let details = details(root, &id).await.unwrap();
    assert_eq!(details.parents.len(), 2);
    assert_eq!(
        details
            .files
            .iter()
            .map(|f| f.path.as_str())
            .collect::<Vec<_>>(),
        vec!["feature.txt"]
    );
    assert!(
        !file_diff(root, &id, "feature.txt")
            .await
            .unwrap()
            .is_empty()
    );
}
#[tokio::test]
async fn no_repository_unborn_detached_and_worktree_are_distinguished() {
    let plain = tempfile::tempdir().unwrap();
    assert!(repository(plain.path()).await.unwrap().is_none());
    let dir = init();
    let root = dir.path();
    assert_eq!(repository(root).await.unwrap().unwrap().current, "master");
    assert!(
        graph(root, "master".into())
            .await
            .unwrap()
            .commits
            .is_empty()
    );
    commit(root, "base");
    let worktree_parent = tempfile::tempdir().unwrap();
    let worktree = worktree_parent.path().join("linked");
    git(
        root,
        &[
            "worktree",
            "add",
            "-b",
            "linked",
            worktree.to_str().unwrap(),
            "master",
        ],
    );
    assert!(worktree.join(".git").is_file());
    assert_eq!(
        repository(&worktree).await.unwrap().unwrap().current,
        "linked"
    );
    git(root, &["checkout", "--detach"]);
    let detached = repository(root).await.unwrap().unwrap();
    assert!(detached.current.starts_with("分离 HEAD"));
    assert_eq!(
        select_worktree(&worktree, &detached.worktree)
            .await
            .unwrap(),
        BranchSelection::Worktree(detached.worktree)
    );
    assert!(
        !graph(root, "master".into())
            .await
            .unwrap()
            .commits
            .is_empty()
    );
}
#[tokio::test]
async fn switch_refuses_conflicting_work_and_comparison_counts_both_sides() {
    let dir = init();
    let root = dir.path();
    commit(root, "base");
    git(root, &["branch", "feature"]);
    commit(root, "master-only");
    switch(root, "feature").await.unwrap();
    commit(root, "feature-only");
    let graph = graph(root, "master".into()).await.unwrap();
    let comparison = graph.comparison.unwrap();
    assert_eq!((comparison.current_count, comparison.target_count), (1, 1));
    assert_eq!(comparison.current_only[0].summary, "feature-only");
    assert_eq!(comparison.target_only[0].summary, "master-only");
    let detail = details(root, &comparison.current_only[0].id).await.unwrap();
    assert_eq!(detail.message, "feature-only");
    assert_eq!(detail.files[0].path, "file.txt");
    std::fs::write(root.join("file.txt"), "unsaved work").unwrap();
    let error = switch(root, "master").await.unwrap_err();
    assert!(error.contains("file.txt"));
    assert_eq!(repository(root).await.unwrap().unwrap().current, "feature");
    assert_eq!(
        std::fs::read_to_string(root.join("file.txt")).unwrap(),
        "unsaved work"
    );
    assert!(switch(root, "--discard-changes").await.is_err());
    assert!(
        super::graph(root, "missing".into())
            .await
            .unwrap()
            .comparison_error
            .is_some()
    );
}

#[tokio::test]
async fn branch_file_comparison_includes_the_live_worktree_and_keeps_the_base_pinned() {
    let dir = init();
    let root = dir.path();
    let literal = "src [1].txt";
    std::fs::write(root.join(literal), "base content\n").unwrap();
    std::fs::write(root.join(".gitignore"), "ignored.txt\n").unwrap();
    std::fs::write(root.join("gone.txt"), "old contents\n").unwrap();
    std::fs::write(root.join("same.txt"), "same contents\n").unwrap();
    git(
        root,
        &[
            "--literal-pathspecs",
            "add",
            literal,
            ".gitignore",
            "gone.txt",
            "same.txt",
        ],
    );
    commit(root, "base");
    git(root, &["checkout", "-b", "feature"]);
    commit(root, "temporary change");
    std::fs::write(root.join(literal), "head content\n").unwrap();
    git(root, &["--literal-pathspecs", "add", literal]);
    commit(root, "base");

    std::fs::write(root.join(literal), "worktree only\n").unwrap();
    std::fs::write(root.join("staged.txt"), "staged only\n").unwrap();
    std::fs::write(root.join("untracked.txt"), "untracked\n").unwrap();
    std::fs::write(root.join("ignored.txt"), "ignored\n").unwrap();
    std::fs::remove_file(root.join("gone.txt")).unwrap();
    git(root, &["add", "staged.txt"]);
    git(root, &["rm", "--cached", "same.txt"]);

    let comparison = graph(root, "master".into())
        .await
        .unwrap()
        .comparison
        .unwrap();
    assert_eq!(comparison.current_count, 2);
    let files = comparison.file_changes.unwrap().unwrap();
    assert_eq!(
        files
            .files
            .iter()
            .map(|file| file.path.as_str())
            .collect::<Vec<_>>(),
        ["gone.txt", literal, "staged.txt", "untracked.txt"]
    );
    assert!(files.untracked.contains("untracked.txt"));

    git(root, &["branch", "-f", "master", "HEAD"]);
    let text = |lines: Vec<DiffLine>| {
        lines
            .into_iter()
            .map(|line| line.text.to_string())
            .collect::<Vec<_>>()
    };
    let compare = |path: &'static str| branch_file_diff(root, &files.base, path);
    assert_eq!(
        text(compare(literal).await.unwrap()),
        ["base content", "worktree only"]
    );
    assert_eq!(text(compare("staged.txt").await.unwrap()), ["staged only"]);
    assert_eq!(text(compare("untracked.txt").await.unwrap()), ["untracked"]);
    assert_eq!(text(compare("gone.txt").await.unwrap()), ["old contents"]);
    std::fs::write(root.join(literal), "updated worktree\n").unwrap();
    assert_eq!(
        text(compare(literal).await.unwrap()),
        ["base content", "updated worktree"]
    );
}

#[tokio::test]
async fn branch_changes_excludes_target_branch_advances() {
    let dir = init();
    let root = dir.path();
    std::fs::write(root.join("shared.txt"), "base\n").unwrap();
    git(root, &["add", "shared.txt"]);
    commit(root, "initial");

    git(root, &["checkout", "-b", "feature"]);
    std::fs::write(root.join("feature.txt"), "from feature\n").unwrap();
    git(root, &["add", "feature.txt"]);
    commit(root, "feature change");

    git(root, &["checkout", "master"]);
    std::fs::write(root.join("master_only.txt"), "from teammate\n").unwrap();
    git(root, &["add", "master_only.txt"]);
    commit(root, "master advance");

    git(root, &["checkout", "feature"]);
    let comparison = graph(root, "master".into())
        .await
        .unwrap()
        .comparison
        .unwrap();

    let branch = comparison.branch_changes.unwrap().unwrap();
    let branch_paths: Vec<&str> = branch.files.iter().map(|f| f.path.as_str()).collect();
    assert!(branch_paths.contains(&"feature.txt"));
    assert!(!branch_paths.contains(&"master_only.txt"));

    let full = comparison.file_changes.unwrap().unwrap();
    let full_paths: Vec<&str> = full.files.iter().map(|f| f.path.as_str()).collect();
    assert!(full_paths.contains(&"feature.txt"));
    assert!(full_paths.contains(&"master_only.txt"));
}

#[tokio::test]
async fn file_history_window_follows_renames_and_tracks_historical_paths() {
    let dir = init();
    let root = dir.path();
    std::fs::write(root.join("alpha.txt"), "v1\n").unwrap();
    git(root, &["add", "alpha.txt"]);
    commit(root, "add alpha");

    std::fs::write(root.join("other.txt"), "unrelated\n").unwrap();
    git(root, &["add", "other.txt"]);
    commit(root, "add other");

    git(root, &["mv", "alpha.txt", "beta.txt"]);
    commit(root, "rename alpha to beta");

    std::fs::write(root.join("beta.txt"), "v2\n").unwrap();
    git(root, &["add", "beta.txt"]);
    commit(root, "update beta");

    let abs_path = root.join("beta.txt").to_string_lossy().into_owned();
    let (data, paths) = file_history_window(root, &abs_path, 10).await.unwrap();
    assert_eq!(data.file_filter.as_deref(), Some("beta.txt"));
    assert!(!data.has_more);
    let summaries: Vec<&str> = data
        .commits
        .iter()
        .map(|commit| commit.summary.as_str())
        .collect();
    assert_eq!(
        summaries,
        vec!["update beta", "rename alpha to beta", "add alpha"]
    );
    assert_eq!(
        paths.get(&data.commits[0].id).map(String::as_str),
        Some("beta.txt")
    );
    assert_eq!(
        paths.get(&data.commits[2].id).map(String::as_str),
        Some("alpha.txt")
    );

    let diff = file_diff(
        root,
        &data.commits[2].id,
        paths.get(&data.commits[2].id).unwrap(),
    )
    .await
    .unwrap();
    assert!(diff.iter().any(|line| line.text.as_ref() == "v1"));
}

#[tokio::test]
async fn stash_files_and_diff_cover_tracked_and_untracked_changes() {
    let dir = init();
    let root = dir.path();
    std::fs::write(root.join("tracked.txt"), "line1\nline2\n").unwrap();
    git(root, &["add", "tracked.txt"]);
    commit(root, "initial tracked");

    std::fs::write(root.join("tracked.txt"), "line1\nline2 updated\n").unwrap();
    std::fs::write(root.join("new_file.txt"), "brand new\n").unwrap();

    stash_push(root, Some("demo stash"), true).await.unwrap();

    let stashes = list_stashes(root).await.unwrap();
    assert_eq!(stashes.len(), 1);
    assert_eq!(stashes[0].reference, "stash@{0}");
    assert_eq!(stashes[0].message, "demo stash");

    let files = stash_files(root, "stash@{0}").await.unwrap();
    assert_eq!(files.len(), 2);
    let tracked = files
        .iter()
        .find(|file| file.path == "tracked.txt")
        .expect("tracked file should be listed in stash");
    assert!(!tracked.untracked);
    assert_eq!(tracked.additions, Some(1));
    assert_eq!(tracked.deletions, Some(1));

    let untracked = files
        .iter()
        .find(|file| file.path == "new_file.txt")
        .expect("untracked file should be listed in stash");
    assert!(untracked.untracked);

    let tracked_diff = stash_file_diff(root, "stash@{0}", "tracked.txt", false)
        .await
        .unwrap();
    assert!(tracked_diff.iter().any(|line| {
        line.kind == gpui_glint::components::DiffLineKind::Deleted
            && line.text.as_ref() == "line2"
    }));
    assert!(tracked_diff.iter().any(|line| {
        line.kind == gpui_glint::components::DiffLineKind::Added
            && line.text.as_ref() == "line2 updated"
    }));

    let untracked_diff = stash_file_diff(root, "stash@{0}", "new_file.txt", true)
        .await
        .unwrap();
    assert!(untracked_diff.iter().any(|line| {
        line.kind == gpui_glint::components::DiffLineKind::Added
            && line.text.as_ref() == "brand new"
    }));
}

#[tokio::test]
async fn select_branch_reports_needs_stash_and_stash_and_switch_reapplies_changes() {
    let dir = init();
    let root = dir.path();
    std::fs::write(root.join("shared.txt"), "line1\nline2\nline3\n").unwrap();
    git(root, &["add", "shared.txt"]);
    git(root, &["commit", "-m", "base"]);

    git(root, &["checkout", "-b", "feature"]);
    std::fs::write(root.join("shared.txt"), "line1\nline2\nline3-feature\n").unwrap();
    git(root, &["add", "shared.txt"]);
    git(root, &["commit", "-m", "feature change"]);

    git(root, &["checkout", "master"]);
    // Modify a non-overlapping line on master plus add an untracked file.
    std::fs::write(root.join("shared.txt"), "line1-local\nline2\nline3\n").unwrap();
    std::fs::write(root.join("notes.txt"), "untracked note").unwrap();

    let selection = select_branch(root, "feature", None).await.unwrap();
    assert!(matches!(
        selection,
        BranchSelection::NeedsStash { ref branch, .. } if branch == "feature"
    ));
    assert_eq!(git(root, &["symbolic-ref", "--short", "HEAD"]), "master");

    let outcome = stash_and_switch_branch(root, "feature").await.unwrap();
    assert_eq!(outcome, StashSwitchOutcome::SwitchedAndApplied);
    assert_eq!(git(root, &["symbolic-ref", "--short", "HEAD"]), "feature");
    assert_eq!(
        std::fs::read_to_string(root.join("shared.txt")).unwrap(),
        "line1-local\nline2\nline3-feature\n"
    );
    assert_eq!(
        std::fs::read_to_string(root.join("notes.txt")).unwrap(),
        "untracked note"
    );
    assert!(list_stashes(root).await.unwrap().is_empty());
}

#[tokio::test]
async fn stash_and_switch_preserves_stash_when_reapply_conflicts() {
    let dir = init();
    let root = dir.path();
    commit(root, "base");

    git(root, &["checkout", "-b", "feature"]);
    commit(root, "feature-version");

    git(root, &["checkout", "master"]);
    std::fs::write(root.join("file.txt"), "local-edit").unwrap();

    let outcome = stash_and_switch_branch(root, "feature").await.unwrap();
    assert!(matches!(
        outcome,
        StashSwitchOutcome::SwitchedWithConflict(_)
    ));
    assert_eq!(git(root, &["symbolic-ref", "--short", "HEAD"]), "feature");
    // git stash pop keeps the stash entry on conflict so user work is never lost.
    assert_eq!(list_stashes(root).await.unwrap().len(), 1);
}

#[tokio::test]
async fn graph_lists_and_compares_remote_tracking_branches() {
    let dir = init();
    let root = dir.path();
    commit(root, "base");

    git(root, &["checkout", "-b", "release_v7"]);
    commit(root, "remote-only");
    let remote_tip = git(root, &["rev-parse", "HEAD"]);

    git(root, &["checkout", "master"]);
    git(root, &["branch", "-D", "release_v7"]);
    commit(root, "local-only");

    // Simulate a fetched remote-tracking branch plus an origin/HEAD symref.
    git(root, &["update-ref", "refs/remotes/origin/release_v7", &remote_tip]);
    git(
        root,
        &["symbolic-ref", "refs/remotes/origin/HEAD", "refs/remotes/origin/release_v7"],
    );

    let data = graph(root, "origin/release_v7".into()).await.unwrap();
    assert_eq!(data.remote_branches, vec!["origin/release_v7".to_owned()]);
    assert!(data.comparison_error.is_none());
    let comparison = data.comparison.expect("remote branch comparison should succeed");
    assert_eq!((comparison.current_count, comparison.target_count), (1, 1));
    assert_eq!(comparison.current_only[0].summary, "local-only");
    assert_eq!(comparison.target_only[0].summary, "remote-only");
}
