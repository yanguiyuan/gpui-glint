use super::*;
use gpui_glint::components::GitCommitFile;

fn sample_view(file_count: usize) -> CommitTabView {
    let details = GitCommitDetails {
        id: "abcdef1234567890abcdef1234567890abcdef12".into(),
        parents: vec!["1111111111111111111111111111111111111111".into()],
        author: "Alice".into(),
        authored_at: "2026-12-29T16:30:00+08:00".into(),
        committer: "Alice".into(),
        committed_at: "2026-12-29T16:30:00+08:00".into(),
        message: "feat: add commit tab\n\nDetailed body line".into(),
        files: (0..file_count)
            .map(|i| GitCommitFile {
                path: format!("src/file_{i}.rs"),
                additions: Some(i + 1),
                deletions: Some(i),
                status: Some(ChangeStatus::Modified),
            })
            .collect(),
    };
    let files = details
        .files
        .iter()
        .enumerate()
        .map(|(idx, f)| CommitFileItem {
            path: f.path.clone(),
            additions: f.additions,
            deletions: f.deletions,
            status: f.status,
            collapsed: idx >= AUTO_EXPAND_LIMIT,
            loading: false,
            diff: CommitDiff::new(details.id.clone(), f.path.clone()),
        })
        .collect();
    CommitTabView {
        root: PathBuf::from("."),
        commit: details.id.clone(),
        theme: ThemePreset::default(),
        diff_style: DiffStyle::Bridge,
        soft_wrap: false,
        details: Some(details),
        error: None,
        files,
        scroll: ScrollHandle::new(),
        body_editor: None,
        copied_hash: false,
        copied_message: false,
        _details_task: None,
        file_tasks: Vec::new(),
    }
}

#[test]
fn commit_tab_matches_short_and_full_hash_and_formats_metadata() {
    let view = sample_view(12);
    assert!(view.matches_commit("abcdef1"));
    assert!(view.matches_commit("ABCDEF1234"));
    assert!(view.matches_commit("abcdef1234567890abcdef1234567890abcdef12"));
    assert!(!view.matches_commit("9999999"));
    assert!(!view.matches_commit("abc"));
    assert_eq!(view.short_hash(), "abcdef1");
    assert_eq!(view.subject(), Some("feat: add commit tab"));
    assert_eq!(view.body().as_deref(), Some("Detailed body line"));
    assert_eq!(view.tab_title(), "feat: add commit tab");
    assert!(view.tab_tooltip().contains("Alice · 2026-12-29 16:30"));
    assert!(!view.files[0].collapsed);
    assert!(!view.files[9].collapsed);
    assert!(view.files[10].collapsed);
    assert!(view.files[11].collapsed);
    let (label, content) = view.chat_summary();
    assert_eq!(label, "abcdef1.commit");
    assert!(content.contains("src/file_0.rs"));
}
