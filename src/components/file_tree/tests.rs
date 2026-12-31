use super::*;
use crate::components::{Icon, TreeGitStatus};
use gpui::{div, prelude::*, px, size};
use std::cell::RefCell;
use std::collections::HashMap;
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
fn local_file_tree_loader_sorts_truncates_filters_and_propagates_git_status() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    run_git_ok(root, &["init", "-b", "main"]);
    run_git_ok(root, &["config", "user.name", "Glint Bot"]);
    run_git_ok(root, &["config", "user.email", "bot@example.test"]);

    std::fs::write(root.join(".gitignore"), "ignored.log\n").unwrap();
    std::fs::create_dir(root.join("src")).unwrap();
    std::fs::write(root.join("src/main.rs"), "fn main() {}\n").unwrap();
    std::fs::write(root.join("README.md"), "# demo\n").unwrap();
    run_git_ok(root, &["add", "."]);
    run_git_ok(root, &["commit", "-m", "init"]);

    std::fs::write(root.join("src/main.rs"), "fn main() { println!(\"hi\"); }\n").unwrap();
    std::fs::write(root.join("new.txt"), "untracked\n").unwrap();
    std::fs::write(root.join("ignored.log"), "noise\n").unwrap();

    let loader = LocalFileTreeLoader {
        max_entries: 100,
        show_hidden: false,
        load_git_status: true,
    };
    let page = futures::executor::block_on(
        loader.read_directory(root.to_path_buf(), root.to_string_lossy().into_owned()),
    )
    .unwrap();
    assert!(!page.truncated);
    assert_eq!(page.entries[0].name, "src");
    assert!(page.entries[0].directory);
    assert!(!page.entries.iter().any(|e| e.name.starts_with('.')));

    let truncated_loader = LocalFileTreeLoader {
        max_entries: 2,
        show_hidden: true,
        load_git_status: true,
    };
    let limited = futures::executor::block_on(
        truncated_loader.read_directory(root.to_path_buf(), root.to_string_lossy().into_owned()),
    )
    .unwrap();
    assert!(limited.truncated);
    assert_eq!(limited.entries.len(), 2);

    let statuses =
        futures::executor::block_on(loader.load_git_statuses(root.to_path_buf())).unwrap();
    let src_key = root.join("src").to_string_lossy().into_owned();
    let main_key = root.join("src/main.rs").to_string_lossy().into_owned();
    let new_key = root.join("new.txt").to_string_lossy().into_owned();
    let ignored_key = root.join("ignored.log").to_string_lossy().into_owned();
    assert_eq!(statuses.get(&src_key), Some(&TreeGitStatus::Modified));
    assert_eq!(statuses.get(&main_key), Some(&TreeGitStatus::Modified));
    assert_eq!(statuses.get(&new_key), Some(&TreeGitStatus::Untracked));
    assert_eq!(statuses.get(&ignored_key), Some(&TreeGitStatus::Ignored));
}

struct MockTreeLoader {
    reads: Arc<Mutex<Vec<String>>>,
}

impl FileTreeLoader for MockTreeLoader {
    fn read_directory(&self, root: PathBuf, dir_path: String) -> FileTreeFuture<FileTreeLoadPage> {
        let reads = self.reads.clone();
        Box::pin(async move {
            reads.lock().unwrap().push(dir_path.clone());
            let root_str = root.to_string_lossy().into_owned();
            if dir_path == root_str {
                Ok(FileTreeLoadPage {
                    entries: vec![
                        FileTreeEntry {
                            name: "src".into(),
                            path: format!("{root_str}/src"),
                            directory: true,
                            previewable: false,
                        },
                        FileTreeEntry {
                            name: "README.md".into(),
                            path: format!("{root_str}/README.md"),
                            directory: false,
                            previewable: true,
                        },
                    ],
                    truncated: false,
                })
            } else {
                Ok(FileTreeLoadPage {
                    entries: vec![FileTreeEntry {
                        name: "lib.rs".into(),
                        path: format!("{dir_path}/lib.rs"),
                        directory: false,
                        previewable: true,
                    }],
                    truncated: false,
                })
            }
        })
    }

    fn load_git_statuses(&self, root: PathBuf) -> FileTreeFuture<HashMap<String, TreeGitStatus>> {
        Box::pin(async move {
            let root_str = root.to_string_lossy().into_owned();
            let mut map = HashMap::new();
            map.insert(format!("{root_str}/src"), TreeGitStatus::Modified);
            map.insert(format!("{root_str}/src/lib.rs"), TreeGitStatus::Modified);
            Ok(map)
        })
    }
}

#[gpui::test]
fn file_tree_panel_supports_slots_expand_open_silent_refresh_and_git_status(
    cx: &mut gpui::TestAppContext,
) {
    cx.executor().allow_parking();
    let reads = Arc::new(Mutex::new(Vec::new()));
    let loader: Arc<dyn FileTreeLoader> = Arc::new(MockTreeLoader {
        reads: reads.clone(),
    });
    let events: Rc<RefCell<Vec<FileTreePanelEvent>>> = Rc::new(RefCell::new(Vec::new()));
    let events_sub = events.clone();

    let (panel, window) = cx.add_window_view(|_, cx| {
        let mut panel = FileTreePanel::with_config(
            FileTreePanelConfig {
                root: Some(PathBuf::from("/mock/repo")),
                loader: Some(loader),
                ..Default::default()
            },
            cx,
        );
        panel.register_toolbar_item(
            FileTreeToolbarItem::custom("custom-a", |_, _, _| div().child("A").into_any_element())
                .order(10),
            cx,
        );
        panel.register_toolbar_icon("custom-b", Icon::Search, "Search", |_, _| {}, cx);
        panel
    });
    window.update(|_, cx| {
        cx.subscribe(&panel, move |_, event: &FileTreePanelEvent, _| {
            events_sub.borrow_mut().push(event.clone());
        })
        .detach();
    });
    window.simulate_resize(size(px(320.), px(480.)));
    window.run_until_parked();

    panel.read_with(window, |p, _| {
        assert_eq!(p.toolbar_item_ids(), vec!["custom-b", "custom-a"]);
        assert!(p.has_git_changes());
    });
    panel.update(window, |p, cx| {
        assert!(p.unregister_toolbar_item("custom-b", cx));
        assert_eq!(p.toolbar_item_ids(), vec!["custom-a"]);
    });

    assert!(window.debug_bounds("preview-git-status:/mock/repo/src").is_some());
    let src_bounds = window.debug_bounds("preview-entry:/mock/repo/src").unwrap();
    window.simulate_click(src_bounds.center(), Default::default());
    window.run_until_parked();

    panel.read_with(window, |p, _| {
        assert_eq!(p.expanded_directory_paths(), vec!["/mock/repo/src"]);
    });
    let lib_bounds = window.debug_bounds("preview-entry:/mock/repo/src/lib.rs").unwrap();
    window.simulate_click(lib_bounds.center(), Default::default());
    window.run_until_parked();
    assert!(events.borrow().iter().any(|e| {
        matches!(e, FileTreePanelEvent::OpenFile(p) if p == "/mock/repo/src/lib.rs")
    }));

    panel.update(window, |p, cx| p.refresh_silent(cx));
    window.run_until_parked();
    panel.read_with(window, |p, _| {
        assert_eq!(p.expanded_directory_paths(), vec!["/mock/repo/src"]);
    });
    assert!(events.borrow().iter().any(|e| {
        matches!(e, FileTreePanelEvent::DirectoryRefreshed { silent: true, .. })
    }));

    let collapse = window.debug_bounds("glint-file-tree-collapse-all").unwrap();
    window.simulate_click(collapse.center(), Default::default());
    window.run_until_parked();
    panel.read_with(window, |p, _| {
        assert!(p.expanded_directory_paths().is_empty());
    });
}
