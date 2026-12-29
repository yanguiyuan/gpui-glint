use super::*;

#[test]
fn reference_columns_use_utf16_and_results_stay_in_project() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("src");
    std::fs::create_dir(&root).unwrap();
    let file = root.join("sample.ts");
    let outside = dir.path().join("ignored.ts");
    for path in [&file, &outside] {
        std::fs::write(path, "hello🙂hello").unwrap();
    }
    let location = |path: &Path| {
        json!({
            "uri": file_uri(path).unwrap().as_str(),
            "range": {"start":{"line":0,"character":7},"end":{"line":0,"character":12}}
        })
    };
    let result = parse_references(
        json!({"result":[location(&file),location(&outside)]}),
        &root,
    )
    .unwrap();
    assert_eq!(result.matches.len(), 1);
    assert_eq!(result.matches[0].match_range, Some(9..14));
}

#[tokio::test]
#[ignore = "requires Go and gopls on PATH"]
async fn go_definitions_reuses_the_session_and_observes_file_edits() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().canonicalize().unwrap();
    let router = root.join("router.go");
    let handler = root.join("handler.go");
    let call = "package fixture\nfunc route(h *Handler) { _ = \"中文🙂\"; _ = h.handle }\n";
    let declaration = "package fixture\ntype Handler struct{}\nfunc (*Handler) handle() {}\n";
    std::fs::write(root.join("go.mod"), "module example.com/fixture\ngo 1.21\n").unwrap();
    std::fs::write(&router, call).unwrap();
    std::fs::write(&handler, declaration).unwrap();

    let server = crate::language_tools::Tools::default()
        .server(&router)
        .unwrap();
    let client = GoDefinitions::start(server, root, router.clone()).unwrap();
    let lookup = || {
        client
            .lookup(
                router.to_string_lossy().into_owned(),
                call.into(),
                call.find("handle").unwrap(),
            )
            .unwrap()
    };
    let expected_path = handler.to_string_lossy().into_owned();
    assert_eq!(lookup().result().await.unwrap(), (expected_path.clone(), 3));

    std::fs::write(
        &handler,
        declaration.replace("type Handler", "\n\ntype Handler"),
    )
    .unwrap();
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            if lookup().result().await.unwrap() == (expected_path.clone(), 5) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("gopls should receive the definition file change");
}
