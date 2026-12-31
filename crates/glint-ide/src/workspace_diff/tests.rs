use super::*;

#[test]
fn commit_staged_preserves_unstaged_changes_and_literal_message() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    git_ok(root, &["init"]);
    git_ok(root, &["config", "user.name", "Workspace Test"]);
    git_ok(root, &["config", "user.email", "test@example.invalid"]);
    git_ok(root, &["config", "commit.gpgsign", "false"]);
    git_ok(root, &["config", "core.hooksPath", "disabled-hooks"]);
    assert!(commit_staged(root, "  ").is_err());
    assert!(commit_staged(root, "empty").is_err());
    let path = root.join("file.txt");
    std::fs::write(&path, "staged\n").unwrap();
    git_ok(root, &["add", "file.txt"]);
    std::fs::write(&path, "unstaged\n").unwrap();
    std::fs::write(root.join("untracked.txt"), "keep").unwrap();
    let message = "加载 Diff & $(literal) `text` \"quoted\"\n\n保留多行正文。";
    commit_staged(root, message).unwrap();
    assert_eq!(
        checked(root, &["show", "HEAD:file.txt"]).unwrap(),
        b"staged\n"
    );
    assert_eq!(std::fs::read(&path).unwrap(), b"unstaged\n");
    assert_eq!(
        String::from_utf8(checked(root, &["log", "-1", "--format=%B"]).unwrap())
            .unwrap()
            .trim(),
        message
    );
    assert!(
        !git(root, &["cat-file", "-e", "HEAD:untracked.txt"])
            .unwrap()
            .status
            .success()
    );
    assert!(commit_staged(root, "nothing staged").is_err());
}

#[test]
fn commit_staged_rejects_unresolved_conflicts() {
    let dir = crate::merge_conflicts::tests::vendor_update(1, 4);
    let before = checked(dir.path(), &["rev-parse", "HEAD"]).unwrap();
    assert!(
        commit_staged(dir.path(), "unresolved")
            .unwrap_err()
            .contains("冲突")
    );
    assert_eq!(checked(dir.path(), &["rev-parse", "HEAD"]).unwrap(), before);
}

#[test]
fn amend_and_undo_last_commit_to_staged_work_as_expected() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    git_ok(root, &["init", "-b", "main"]);
    std::fs::write(root.join("a.txt"), "one\n").unwrap();
    git_ok(root, &["add", "a.txt"]);
    commit_staged(root, "initial commit").unwrap();

    // Root commit cannot be reset to HEAD~1.
    assert!(undo_last_commit_to_staged(root).is_err());

    std::fs::write(root.join("a.txt"), "two\n").unwrap();
    git_ok(root, &["add", "a.txt"]);
    commit_staged(root, "wip commit").unwrap();

    // Amending last commit without new staged changes updates message cleanly.
    commit_staged_with_options(root, "refined commit", true).unwrap();
    let msg = String::from_utf8(checked(root, &["log", "-1", "--format=%s"]).unwrap()).unwrap();
    assert_eq!(msg.trim(), "refined commit");

    // Undoing last commit moves its diff back to the staging area.
    undo_last_commit_to_staged(root).unwrap();
    let head_msg =
        String::from_utf8(checked(root, &["log", "-1", "--format=%s"]).unwrap()).unwrap();
    assert_eq!(head_msg.trim(), "initial commit");
    let staged = String::from_utf8(checked(root, &["diff", "--cached", "--name-only"]).unwrap())
        .unwrap();
    assert_eq!(staged.trim(), "a.txt");
}

pub fn git_ok(root: &Path, args: &[&str]) {
    let out = crate::child_process::command("git")
        .current_dir(root)
        .args([
            "-c",
            "user.name=Workspace Test",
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
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
}
#[test]
fn branch_headers_cover_unborn_named_and_detached_head() {
    let dir = tempfile::tempdir().unwrap();
    git_ok(dir.path(), &["init", "-b", "feature/sidebar"]);
    assert_eq!(
        inventory(dir.path()).unwrap().branch.as_deref(),
        Some("feature/sidebar")
    );
    std::fs::write(dir.path().join("file.txt"), "test").unwrap();
    git_ok(dir.path(), &["add", "."]);
    git_ok(dir.path(), &["commit", "-m", "initial"]);
    assert_eq!(
        inventory(dir.path()).unwrap().branch.as_deref(),
        Some("feature/sidebar")
    );
    git_ok(dir.path(), &["checkout", "--detach"]);
    assert!(
        inventory(dir.path())
            .unwrap()
            .branch
            .unwrap()
            .starts_with("游离 HEAD · ")
    );
}

#[test]
fn deletion_rechecks_untracked_status_and_only_removes_requested_file() {
    let dir = tempfile::tempdir().unwrap();
    git_ok(dir.path(), &["init"]);
    let path = dir.path().join("中文 [1].txt");
    let keep = dir.path().join("keep.txt");
    std::fs::write(&path, "delete me").unwrap();
    std::fs::write(&keep, "keep me").unwrap();
    let data = inventory(dir.path()).unwrap();
    let source = data
        .sources
        .values()
        .find(|s| s.label == "中文 [1].txt")
        .unwrap()
        .clone();
    git_ok(dir.path(), &["add", "--", "中文 [1].txt"]);
    assert!(delete_untracked(&source).is_err());
    assert!(path.exists());
    git_ok(dir.path(), &["rm", "--cached", "--", "中文 [1].txt"]);
    delete_untracked(&source).unwrap();
    assert!(!path.exists());
    assert_eq!(std::fs::read_to_string(keep).unwrap(), "keep me");
}

#[test]
fn discard_restores_index_and_worktree_and_preserves_other_files() {
    let dir = many_files(1);
    let path = dir.path().canonicalize().unwrap().join("vendor/0000.rs");
    std::fs::write(&path, "staged edit\n").unwrap();
    let label = path
        .strip_prefix(dir.path().canonicalize().unwrap())
        .unwrap()
        .to_string_lossy()
        .replace('\\', "/");
    git_ok(dir.path(), &["add", "--", &label]);
    std::fs::write(&path, "unstaged edit\n").unwrap();
    let keep = dir.path().join("untracked.txt");
    std::fs::write(&keep, "keep me").unwrap();
    let data = inventory(dir.path()).unwrap();
    let source = data.sources.get(&path).unwrap();
    assert!(source.staged && source.unstaged);
    std::fs::write(&path, "new edit after confirmation opened\n").unwrap();
    assert!(discard_tracked(source).is_err());
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        "new edit after confirmation opened\n"
    );
    let current = inventory(dir.path()).unwrap();
    discard_tracked(&current.sources[&path]).unwrap();
    let restored = std::fs::read(&path).unwrap();
    assert_eq!(
        restored,
        checked(dir.path(), &["show", &format!("HEAD:{label}")]).unwrap()
    );
    assert_eq!(std::fs::read_to_string(keep).unwrap(), "keep me");
    assert!(!inventory(dir.path()).unwrap().sources.contains_key(&path));
    assert!(discard_tracked(data.sources.values().find(|s| s.untracked).unwrap()).is_err());
}

#[test]
fn discard_handles_rename_deletion_addition_and_unborn_branch() {
    let dir = tempfile::tempdir().unwrap();
    git_ok(dir.path(), &["init", "-b", "main"]);
    let original = dir.path().join("中文 [1].txt");
    std::fs::write(&original, "base\n").unwrap();
    git_ok(dir.path(), &["add", "."]);
    let data = inventory(dir.path()).unwrap();
    discard_tracked(data.sources.values().next().unwrap()).unwrap();
    assert!(!original.exists());
    std::fs::write(&original, "base\n").unwrap();
    git_ok(dir.path(), &["add", "."]);
    git_ok(dir.path(), &["commit", "-m", "baseline"]);
    git_ok(dir.path(), &["mv", "中文 [1].txt", "renamed.txt"]);
    let data = inventory(dir.path()).unwrap();
    discard_tracked(data.sources.values().next().unwrap()).unwrap();
    assert_eq!(std::fs::read_to_string(&original).unwrap(), "base\n");
    assert!(!dir.path().join("renamed.txt").exists());
    std::fs::remove_file(&original).unwrap();
    let data = inventory(dir.path()).unwrap();
    discard_tracked(data.sources.values().next().unwrap()).unwrap();
    assert!(original.exists());
    let added = dir.path().join("added [2].txt");
    std::fs::write(&added, "new\n").unwrap();
    git_ok(dir.path(), &["add", "."]);
    let data = inventory(dir.path()).unwrap();
    discard_tracked(data.sources.values().next().unwrap()).unwrap();
    assert!(!added.exists());
    assert!(inventory(dir.path()).unwrap().files.is_empty());
}

pub fn many_files(count: usize) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    git_ok(dir.path(), &["init", "-b", "main"]);
    git_ok(dir.path(), &["config", "core.autocrlf", "false"]);
    std::fs::create_dir(dir.path().join("vendor")).unwrap();
    for i in 0..count {
        std::fs::write(
            dir.path().join(format!("vendor/{i:04}.rs")),
            "fn before() {}\n",
        )
        .unwrap();
    }
    git_ok(dir.path(), &["add", "."]);
    git_ok(dir.path(), &["commit", "-m", "baseline"]);
    for i in 0..count {
        std::fs::write(
            dir.path().join(format!("vendor/{i:04}.rs")),
            format!("fn before() {{}}\n// changed {i}\n"),
        )
        .unwrap();
    }
    dir
}

#[test]
fn thousands_of_files_load_metadata_with_three_git_processes_and_no_content_snapshots() {
    let dir = many_files(3089);
    let calls = GIT_CALLS.with(|count| count.get());
    let started = std::time::Instant::now();
    let mut data = inventory(dir.path()).unwrap();
    let listing_time = started.elapsed();
    assert_eq!(GIT_CALLS.with(|count| count.get()) - calls, 1);
    assert_eq!(data.files.len(), 3089);
    assert!(
        data.files
            .iter()
            .all(|file| file.before.is_none() && file.after.is_empty())
    );
    assert!(data.sources.values().all(|source| source.stats.is_none()));
    let ids: Vec<_> = data.files.iter().map(|file| file.id).collect();
    let started = std::time::Instant::now();
    let counts = statistics(&data.root, data.head.as_deref()).unwrap();
    let statistics_time = started.elapsed();
    apply_statistics(&mut data.files, &mut data.sources, &counts);
    assert_eq!(GIT_CALLS.with(|count| count.get()) - calls, 2);
    assert!(
        data.files
            .iter()
            .all(|file| file.added == 1 && file.removed == 0 && file.after.is_empty())
    );
    assert_eq!(
        data.files.iter().map(|file| file.id).collect::<Vec<_>>(),
        ids
    );
    let before_load = GIT_CALLS.with(|count| count.get());
    let file = load(&data.sources[&data.files[2500].path]).unwrap();
    assert_eq!(GIT_CALLS.with(|count| count.get()) - before_load, 1);
    assert_eq!((file.added, file.removed), (1, 0));
    assert!(file.after.contains("// changed 2500"));

    // Path-scoped lookup avoids scanning the entire repository.
    let before_single = GIT_CALLS.with(|count| count.get());
    let single = source_for_path(dir.path(), &data.files[2500].path)
        .unwrap()
        .unwrap();
    assert_eq!(GIT_CALLS.with(|count| count.get()) - before_single, 1);
    assert_eq!(single.label, data.files[2500].label);
    eprintln!(
        "3089 tracked changes: metadata={listing_time:?}, deferred statistics={statistics_time:?}, snapshots before disclosure=0 bytes"
    );
}

#[test]
fn lazy_reads_preserve_staged_rename_delete_unborn_and_binary_semantics() {
    let dir = many_files(1);
    assert_eq!(
        inventory(dir.path())
            .unwrap()
            .sources
            .values()
            .next()
            .unwrap()
            .status,
        FileStatus::Modified
    );
    git_ok(dir.path(), &["mv", "vendor/0000.rs", "renamed 中文 [1].rs"]);
    let mut data = inventory(dir.path()).unwrap();
    let counts = statistics(&data.root, data.head.as_deref()).unwrap();
    apply_statistics(&mut data.files, &mut data.sources, &counts);
    let file = &data.files[0];
    assert_eq!(data.sources[&file.path].status, FileStatus::Renamed);
    assert_eq!(file.label, "renamed 中文 [1].rs");
    assert!(data.sources[&file.path].stats.is_none());
    assert_eq!(load(&data.sources[&file.path]).unwrap().added, 1);
    git_ok(dir.path(), &["add", "."]);
    git_ok(dir.path(), &["commit", "-m", "rename"]);
    std::fs::remove_file(dir.path().join("renamed 中文 [1].rs")).unwrap();
    let data = inventory(dir.path()).unwrap();
    assert_eq!(
        data.sources[&data.files[0].path].status,
        FileStatus::Deleted
    );
    assert_eq!(load(&data.sources[&data.files[0].path]).unwrap().removed, 2);

    let unborn = tempfile::tempdir().unwrap();
    git_ok(unborn.path(), &["init"]);
    std::fs::write(unborn.path().join("first.txt"), "first\n").unwrap();
    let data = inventory(unborn.path()).unwrap();
    assert_eq!(
        data.sources[&data.files[0].path].status,
        FileStatus::Untracked
    );
    assert_eq!(load(&data.sources[&data.files[0].path]).unwrap().added, 1);
    git_ok(unborn.path(), &["add", "first.txt"]);
    assert_eq!(
        inventory(unborn.path())
            .unwrap()
            .sources
            .values()
            .next()
            .unwrap()
            .status,
        FileStatus::Added
    );
    std::fs::write(unborn.path().join("first.txt"), [0, 1, 2]).unwrap();
    assert!(
        load(&data.sources[&data.files[0].path])
            .unwrap_err()
            .contains("二进制")
    );
    assert!(
        load(&data.sources[&data.files[0].path].for_layer(false))
            .unwrap_err()
            .contains("二进制")
    );
}

#[test]
fn versions_detect_index_only_edits_and_linked_worktree_index_changes() {
    let dir = many_files(1);
    let path = dir.path().join("vendor/0000.rs");
    git_ok(dir.path(), &["add", "."]);
    std::fs::write(&path, "working tree stays unchanged\n").unwrap();
    let before = inventory(dir.path()).unwrap();
    let source = before.sources.values().next().unwrap();
    let blob_file = dir.path().join("index-blob.txt");
    std::fs::write(&blob_file, "different index content\n").unwrap();
    let oid = checked(dir.path(), &["hash-object", "-w", "index-blob.txt"]).unwrap();
    let oid = String::from_utf8(oid).unwrap();
    git_ok(
        dir.path(),
        &[
            "update-index",
            "--cacheinfo",
            "100644",
            oid.trim(),
            "vendor/0000.rs",
        ],
    );
    let after = inventory(dir.path()).unwrap();
    let next = after
        .sources
        .values()
        .find(|s| s.label == source.label)
        .unwrap();
    assert!(
        !source.same_version(next),
        "same MM status and worktree metadata still detect index content changes"
    );
    assert_eq!(
        load(&next.for_layer(true)).unwrap().after.as_ref(),
        "different index content\n"
    );
    let parent = tempfile::tempdir().unwrap();
    let linked = parent.path().join("linked worktree");
    git_ok(
        dir.path(),
        &["worktree", "add", "-b", "linked", linked.to_str().unwrap()],
    );
    let stamp = repository_stamp(&linked).unwrap();
    std::fs::write(linked.join("vendor/0000.rs"), "linked change\n").unwrap();
    git_ok(&linked, &["add", "."]);
    assert_ne!(repository_stamp(&linked).unwrap(), stamp);
}

#[test]
fn stage_updates_only_selected_paths_and_reports_clean_files() {
    let dir = many_files(3);
    let inventory = inventory(dir.path()).unwrap();
    let path = inventory.root.join("vendor/0001.rs");
    let source = inventory.sources[&path].clone();
    let update = stage_and_refresh(&[source], true).unwrap();
    assert_eq!(update.affected, [path.clone()].into_iter().collect());
    assert_eq!(update.inventory.files.len(), 1);
    assert!(
        update
            .inventory
            .files
            .iter()
            .all(|file| file.before.is_none() && file.after.is_empty())
    );
    let source = update.inventory.sources[&path].clone();
    assert!(source.staged && !source.unstaged);
    assert_eq!(source.staged_stats, Some((1, 0)));
    std::fs::write(&path, "fn before() {}\n").unwrap();
    let update = stage_and_refresh(&[source], true).unwrap();
    assert_eq!(update.affected, [path.clone()].into_iter().collect());
    assert!(update.inventory.files.is_empty());
    assert!(update.inventory.sources.is_empty());
    assert!(
        checked(dir.path(), &["diff", "--cached", "--name-only"])
            .unwrap()
            .is_empty()
    );
    assert!(dir.path().join("vendor/0002.rs").exists());
}

#[test]
fn partial_staging_previews_and_group_actions_preserve_worktree() {
    let dir = many_files(1);
    let path = dir.path().join("vendor/0000.rs");
    git_ok(dir.path(), &["add", "vendor/0000.rs"]);
    std::fs::write(&path, "fn before() {}\n// changed 0\n// unstaged\n").unwrap();
    let data = inventory(dir.path()).unwrap();
    let source = data.sources.values().next().unwrap();
    assert!(source.staged && source.unstaged);
    let staged = load(&source.for_layer(true)).unwrap();
    let unstaged = load(&source.for_layer(false)).unwrap();
    assert_eq!((staged.added, staged.removed), (1, 0));
    assert_eq!((unstaged.added, unstaged.removed), (1, 0));
    assert!(!staged.after.contains("unstaged"));
    assert!(unstaged.after.contains("unstaged"));
    assert_eq!(unstaged.before.as_deref(), Some(staged.after.as_ref()));
    let (staged_stats, unstaged_stats) = layer_statistics(dir.path()).unwrap();
    assert_eq!(staged_stats["vendor/0000.rs"], (1, 0));
    assert_eq!(unstaged_stats["vendor/0000.rs"], (1, 0));
    set_staged(&[source.clone()], true).unwrap();
    let data = inventory(dir.path()).unwrap();
    let source = data.sources.values().next().unwrap();
    assert!(source.staged && !source.unstaged);
    let before = std::fs::read(&path).unwrap();
    set_staged(&[source.clone()], false).unwrap();
    let data = inventory(dir.path()).unwrap();
    let source = data.sources.values().next().unwrap();
    assert!(!source.staged && source.unstaged);
    assert_eq!(std::fs::read(&path).unwrap(), before);
}

#[test]
fn checkbox_handles_unborn_literal_paths_renames_and_deletions() {
    let dir = tempfile::tempdir().unwrap();
    git_ok(dir.path(), &["init"]);
    git_ok(dir.path(), &["config", "core.autocrlf", "false"]);
    for label in ["中文 [1].txt", "other.txt"] {
        std::fs::write(dir.path().join(label), "base\n").unwrap();
    }
    let data = inventory(dir.path()).unwrap();
    let sources: Vec<_> = data.sources.into_values().collect();
    set_staged(&sources, true).unwrap();
    let data = inventory(dir.path()).unwrap();
    assert!(data.sources.values().all(|s| s.staged && !s.unstaged));
    let sources: Vec<_> = data.sources.into_values().collect();
    set_staged(&sources, false).unwrap();
    assert!(
        inventory(dir.path())
            .unwrap()
            .sources
            .values()
            .all(|s| !s.staged && s.unstaged)
    );
    set_staged(&sources, true).unwrap();
    git_ok(dir.path(), &["commit", "-m", "baseline"]);
    git_ok(dir.path(), &["mv", "中文 [1].txt", "renamed.txt"]);
    std::fs::write(dir.path().join("renamed.txt"), "base\nnew\n").unwrap();
    let data = inventory(dir.path()).unwrap();
    let source = data.sources.values().next().unwrap();
    assert_eq!(source.for_layer(true).status, FileStatus::Renamed);
    assert_eq!(source.for_layer(false).status, FileStatus::Modified);
    assert_eq!(load(&source.for_layer(true)).unwrap().added, 0);
    assert_eq!(load(&source.for_layer(false)).unwrap().added, 1);
    set_staged(&[source.clone()], false).unwrap();
    let data = inventory(dir.path()).unwrap();
    assert!(data.sources.values().all(|s| !s.staged));
    let sources: Vec<_> = data.sources.into_values().collect();
    set_staged(&sources, true).unwrap();
    assert!(!dir.path().join("中文 [1].txt").exists());
    assert_eq!(
        std::fs::read_to_string(dir.path().join("renamed.txt")).unwrap(),
        "base\nnew\n"
    );
}

#[test]
fn large_text_requires_manual_loading_for_worktree_index_and_head() {
    let dir = tempfile::tempdir().unwrap();
    git_ok(dir.path(), &["init", "-b", "main"]);
    git_ok(dir.path(), &["config", "core.autocrlf", "false"]);
    let path = dir.path().join("large.yaml");
    let base = "key: original value\n".repeat(120_000);
    assert!(base.len() > 2 * 1024 * 1024);
    std::fs::write(&path, &base).unwrap();
    let data = inventory(dir.path()).unwrap();
    let source = data.sources.values().next().unwrap();
    assert!(matches!(
        load_with_options(source, false),
        Err(LoadError::LargeFile(_))
    ));
    let added = load_with_options(source, true).unwrap();
    assert_eq!(added.after.as_ref(), base);
    git_ok(dir.path(), &["add", "."]);
    git_ok(dir.path(), &["commit", "-m", "large baseline"]);
    let staged = format!("{base}staged: yes\n");
    std::fs::write(&path, &staged).unwrap();
    git_ok(dir.path(), &["add", "."]);
    let worktree = format!("{staged}unstaged: yes\n");
    std::fs::write(&path, &worktree).unwrap();
    let data = inventory(dir.path()).unwrap();
    let source = data.sources.values().next().unwrap();
    for staged_layer in [true, false] {
        let layer = source.for_layer(staged_layer);
        // Large tracked files automatically fall back to unified hunk diff without reading full blobs.
        let hunk_change = load_with_options(&layer, false).unwrap();
        assert_eq!((hunk_change.added, hunk_change.removed), (1, 0));
        assert!(hunk_change.before.is_none());
        let change = load_with_options(&layer, true).unwrap();
        assert_eq!(
            change.before.as_deref().unwrap(),
            if staged_layer { &base } else { &staged }
        );
        assert_eq!(
            change.after.as_ref(),
            if staged_layer { &staged } else { &worktree }
        );
        assert_eq!((change.added, change.removed), (1, 0));
    }
    let full = load_with_options(source, true).unwrap();
    assert_eq!(full.before.as_deref(), Some(base.as_str()));
    assert_eq!(full.after.as_ref(), worktree);
    // Manual loading never relaxes binary-file validation.
    std::fs::write(&path, vec![0; 3 * 1024 * 1024]).unwrap();
    assert!(matches!(
        load_with_options(source, true),
        Err(LoadError::Binary(_))
    ));
}

#[test]
fn large_untracked_files_are_listed_without_reading_or_diffing_their_contents() {
    let dir = tempfile::tempdir().unwrap();
    git_ok(dir.path(), &["init"]);
    std::fs::File::create(dir.path().join("large.txt"))
        .unwrap()
        .set_len(8 * 1024 * 1024)
        .unwrap();
    let data = inventory(dir.path()).unwrap();
    assert_eq!(data.files.len(), 1);
    assert!(data.files[0].after.is_empty());
    assert!(
        load(&data.sources[&data.files[0].path])
            .unwrap_err()
            .contains("大文件")
    );
}

#[test]
fn discard_directory_restores_tracked_and_deletes_untracked_under_target_only() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    git_ok(&root, &["init", "-b", "main"]);
    git_ok(&root, &["config", "user.name", "Test"]);
    git_ok(&root, &["config", "user.email", "test@example.com"]);
    git_ok(&root, &["config", "core.autocrlf", "false"]);
    std::fs::create_dir_all(root.join("vendor/sub")).unwrap();
    std::fs::create_dir_all(root.join("other")).unwrap();
    std::fs::write(root.join("vendor/a.txt"), "a\n").unwrap();
    std::fs::write(root.join("vendor/sub/b.txt"), "b\n").unwrap();
    std::fs::write(root.join("other/c.txt"), "c\n").unwrap();
    git_ok(&root, &["add", "."]);
    git_ok(&root, &["commit", "-m", "baseline"]);

    // Staged modification, unstaged modification, and untracked file under vendor/
    std::fs::write(root.join("vendor/a.txt"), "a-staged\n").unwrap();
    git_ok(&root, &["add", "vendor/a.txt"]);
    std::fs::write(root.join("vendor/sub/b.txt"), "b-unstaged\n").unwrap();
    std::fs::write(root.join("vendor/new.txt"), "new\n").unwrap();
    // Unrelated change in other/ must remain untouched.
    std::fs::write(root.join("other/c.txt"), "c-modified\n").unwrap();

    let data = inventory(&root).unwrap();
    let sources: Vec<_> = data
        .sources
        .values()
        .filter(|s| s.label.starts_with("vendor/"))
        .cloned()
        .collect();
    assert_eq!(sources.len(), 3);

    discard_directory(&root, "vendor", &sources).unwrap();

    assert_eq!(
        std::fs::read_to_string(root.join("vendor/a.txt")).unwrap(),
        "a\n"
    );
    assert_eq!(
        std::fs::read_to_string(root.join("vendor/sub/b.txt")).unwrap(),
        "b\n"
    );
    assert!(!root.join("vendor/new.txt").exists());
    assert_eq!(
        std::fs::read_to_string(root.join("other/c.txt")).unwrap(),
        "c-modified\n"
    );
}

#[test]
fn tree_git_statuses_reports_files_ignored_dirs_and_ancestor_priority() {
    use gpui_glint::components::TreeGitStatus;

    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    git_ok(root, &["init", "-b", "main"]);
    git_ok(root, &["config", "user.name", "Test"]);
    git_ok(root, &["config", "user.email", "test@example.com"]);
    std::fs::create_dir_all(root.join("crates/app/src")).unwrap();
    std::fs::create_dir_all(root.join("target/debug")).unwrap();
    std::fs::write(root.join(".gitignore"), "/target/\n").unwrap();
    std::fs::write(root.join("crates/app/src/main.rs"), "fn main() {}\n").unwrap();
    std::fs::write(root.join("crates/app/src/clean.rs"), "fn clean() {}\n").unwrap();
    git_ok(root, &["add", "."]);
    git_ok(root, &["commit", "-m", "init"]);

    // Ignored dir, untracked file, added file, and modified file in shared ancestors.
    std::fs::write(root.join("target/debug/bin"), "bin").unwrap();
    std::fs::write(root.join("crates/app/src/new_untracked.rs"), "fn u() {}\n").unwrap();
    std::fs::write(root.join("crates/app/src/added.rs"), "fn a() {}\n").unwrap();
    git_ok(root, &["add", "crates/app/src/added.rs"]);
    std::fs::write(root.join("crates/app/src/main.rs"), "fn main() { 1; }\n").unwrap();

    let statuses = tree_git_statuses(root).unwrap();
    let key = |rel: &str| {
        rel.split('/')
            .fold(root.to_path_buf(), |path, part| path.join(part))
            .to_string_lossy()
            .into_owned()
    };
    assert_eq!(
        statuses.get(&key("crates/app/src/main.rs")).copied(),
        Some(TreeGitStatus::Modified)
    );
    assert_eq!(
        statuses.get(&key("crates/app/src/added.rs")).copied(),
        Some(TreeGitStatus::Added)
    );
    assert_eq!(
        statuses
            .get(&key("crates/app/src/new_untracked.rs"))
            .copied(),
        Some(TreeGitStatus::Untracked)
    );
    assert_eq!(statuses.get(&key("crates/app/src/clean.rs")).copied(), None);
    assert_eq!(
        statuses.get(&key("target")).copied(),
        Some(TreeGitStatus::Ignored)
    );
    // Modified (5) beats Added (3) and Untracked (2) on ancestor directories.
    assert_eq!(
        statuses.get(&key("crates/app/src")).copied(),
        Some(TreeGitStatus::Modified)
    );
    assert_eq!(
        statuses.get(&key("crates/app")).copied(),
        Some(TreeGitStatus::Modified)
    );
    assert_eq!(
        statuses.get(&key("crates")).copied(),
        Some(TreeGitStatus::Modified)
    );
}
