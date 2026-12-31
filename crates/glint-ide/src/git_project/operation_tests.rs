use super::*;

fn init() -> tempfile::TempDir {
    let dir = tempfile::tempdir().expect("create temp git repo");
    git(dir.path(), &["init", "-b", "master"]);
    dir
}

fn commit(root: &Path, message: &str) {
    std::fs::write(root.join("file.txt"), message).expect("write commit fixture");
    git(root, &["add", "file.txt"]);
    git(root, &["commit", "-m", message]);
}

fn git(root: &Path, args: &[&str]) -> String {
    let output = crate::child_process::command("git")
        .current_dir(root)
        .args(["-c", "user.name=Test", "-c", "user.email=test@example.com"])
        .args(args)
        .output()
        .expect("spawn git command");
    assert!(
        output.status.success(),
        "git {:?} failed: {}",
        args,
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).trim().to_owned()
}

#[tokio::test]
async fn git_operation_state_detects_merge_conflict_and_continues() {
    let dir = init();
    let root = dir.path();
    commit(root, "base");

    git(root, &["checkout", "-b", "feature"]);
    commit(root, "feature-change");

    git(root, &["checkout", "master"]);
    commit(root, "master-change");

    let status = crate::child_process::command("git")
        .current_dir(root)
        .args(["merge", "feature"])
        .output()
        .expect("run conflicting merge");
    assert!(!status.status.success(), "expected merge conflict");

    let state = git_operation_state(root)
        .await
        .expect("query operation state during conflict")
        .expect("should detect active merge");
    assert_eq!(state.kind, GitOperationKind::Merge);
    assert_eq!(state.unresolved_conflicts, 1);

    let err = continue_git_operation(root, GitOperationKind::Merge, None)
        .await
        .expect_err("continuing with unresolved conflicts should fail");
    assert!(err.contains("冲突"), "unexpected error: {err}");

    std::fs::write(root.join("file.txt"), "resolved\n").expect("write resolved content");
    git(root, &["add", "file.txt"]);

    let ready = git_operation_state(root)
        .await
        .expect("query operation state after staging")
        .expect("merge should still be active before committing");
    assert_eq!(ready.kind, GitOperationKind::Merge);
    assert_eq!(ready.unresolved_conflicts, 0);
    assert!(ready.default_message.is_some());

    let msg = continue_git_operation(root, GitOperationKind::Merge, None)
        .await
        .expect("complete merge");
    assert!(msg.contains("完成合并"));
    assert!(
        git_operation_state(root)
            .await
            .expect("query operation state after completion")
            .is_none()
    );

    let parents = git(root, &["rev-list", "--parents", "-n", "1", "HEAD"]);
    assert_eq!(parents.split_whitespace().count(), 3);
}

#[tokio::test]
async fn git_operation_state_aborts_merge_cleanly() {
    let dir = init();
    let root = dir.path();
    commit(root, "base");

    git(root, &["checkout", "-b", "feature"]);
    commit(root, "feature-change");

    git(root, &["checkout", "master"]);
    commit(root, "master-change");

    let _ = crate::child_process::command("git")
        .current_dir(root)
        .args(["merge", "feature"])
        .output()
        .expect("run conflicting merge for abort test");

    assert!(
        git_operation_state(root)
            .await
            .expect("query operation state before abort")
            .is_some()
    );
    let msg = abort_git_operation(root, GitOperationKind::Merge)
        .await
        .expect("abort merge");
    assert!(msg.contains("中止合并"));
    assert!(
        git_operation_state(root)
            .await
            .expect("query operation state after abort")
            .is_none()
    );
    assert_eq!(
        std::fs::read_to_string(root.join("file.txt")).expect("read restored file"),
        "master-change"
    );
}
