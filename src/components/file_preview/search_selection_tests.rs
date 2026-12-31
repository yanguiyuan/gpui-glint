use super::*;

#[gpui::test]
fn ctrl_f_seeds_in_file_search_from_selected_text_at_matching_occurrence(
    cx: &mut gpui::TestAppContext,
) {
    let source = "type DomainQueryClientConfig struct{}\n\
                  cfg := &DomainQueryClientConfig{}\n\
                  var _ *DomainQueryClientConfig = cfg\n";
    let second_start = source
        .match_indices("DomainQueryClientConfig")
        .nth(1)
        .expect("second occurrence should exist")
        .0;
    let second_end = second_start + "DomainQueryClientConfig".len();

    let (view, window) = cx.add_window_view(|_, cx| {
        let mut preview = FilePreview::new(cx).editable(true);
        preview.set_content_only(true, cx);
        preview.set_expanded(true, cx);
        preview.set_file(
            "/project/domain_test.go".into(),
            None,
            "go".into(),
            source.into(),
            cx,
        );
        preview
    });

    let editor = view.update(window, |view, cx| {
        let Page::File(Some(editor)) = &view.page else {
            panic!("file editor expected");
        };
        editor.update(cx, |editor, cx| {
            editor.set_selection_range(second_start..second_end, cx);
        });
        editor.clone()
    });
    window.focus(&editor);
    window.run_until_parked();

    window.simulate_keystrokes("ctrl-f");
    window.run_until_parked();

    view.read_with(window, |view, cx| {
        assert!(view.search_open);
        assert_eq!(view.search.read(cx).value(), "DomainQueryClientConfig");
        assert_eq!(view.search_match, Some((1, 3)));
        let Page::File(Some(editor)) = &view.page else {
            panic!("file editor expected");
        };
        assert_eq!(editor.read(cx).search_query(), "DomainQueryClientConfig");
    });
}
