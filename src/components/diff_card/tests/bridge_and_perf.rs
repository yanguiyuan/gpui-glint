use super::*;

#[test]
fn normalized_alignment_handles_deletions_and_duplicate_lines() {
    let lines = diff_lines(
        "\t重复 = 1;\n\tremoved = 0;\n\t重复 = 1;\n\tlast = 2;\n",
        "\t重复  = 1;\n\t重复  = 1;\n\tlast  = 2;\n",
    );
    let rows = unified_rows(&lines);
    assert_eq!(rows.len(), 4);
    assert_eq!(
        rows.iter()
            .filter(|row| matches!(row, Row::Whitespace(_, _)))
            .count(),
        3
    );
    assert!(
        rows.iter()
            .any(|row| matches!(row, Row::Line(i) if lines[*i].text.contains("removed")))
    );
    let split = split_rows(rows, &lines);
    assert_eq!(
        split
            .iter()
            .filter(|row| matches!(row, Row::Pair(Some(_), None)))
            .count(),
        1
    );
}

#[gpui::test]
fn grouped_replacements_pair_positionally_for_whitespace_detection(
    cx: &mut gpui::TestAppContext,
) {
    // A whole-block replace emits D D A A; alignment pairs 0↔2 and 1↔3.
    let (card, window) = cx.add_window_view(|_, cx| {
        DiffCard::new(
            cx,
            "text",
            "alpha = 1;\nbeta = 2;\n",
            "alpha =  1;\ngamma = 3;\n",
        )
    });
    window.run_until_parked();
    card.read_with(window, |card, _| {
        assert_eq!(card.whitespace_changed_pairs(), 1);
        assert!(card.whitespace_pairs.contains(&0) && card.whitespace_pairs.contains(&2));
        assert!(!card.whitespace_pairs.contains(&1));
    });
}

#[gpui::test]
fn whitespace_only_pairs_toggle_between_dimmed_and_context(cx: &mut gpui::TestAppContext) {
    let old = "keep\nalpha = 1;\nmid\nbeta = 2;\ntail\n";
    let new = "keep\nalpha =  1;\nmid\ngamma = 3;\ntail\n";
    let (card, window) = cx.add_window_view(|_, cx| DiffCard::new(cx, "text", old, new));
    window.run_until_parked();
    card.update(window, |card, cx| {
        // Line 1/2 differ only in alignment; 3/4 rename a constant.
        assert_eq!(card.whitespace_changed_pairs(), 1);
        assert!(card.whitespace_pairs.contains(&1) && card.whitespace_pairs.contains(&2));
        let rows = card.rows.as_ref().unwrap().clone();
        assert!(rows.iter().any(|row| matches!(row, Row::Whitespace(1, 2))));
        assert_eq!(card.stats(), (2, 2));
        card.set_hide_whitespace(true, cx);
    });
    window.run_until_parked();
    card.update(window, |card, cx| {
        let rows = card.rows.as_ref().unwrap().clone();
        assert!(
            rows.iter()
                .all(|row| !matches!(row, Row::Line(1) | Row::Line(2)))
        );
        assert!(rows.iter().any(|row| matches!(row, Row::Line(3))));
        // Formatting is retained as context, so hiding it never silently
        // drops source lines or loses the old/new origins.
        assert!(rows.iter().any(|row| matches!(row, Row::Whitespace(1, 2))));
        // Raw stats keep counting the whitespace churn.
        assert_eq!(card.stats(), (2, 2));
        card.set_hide_whitespace(false, cx);
    });
    window.run_until_parked();
    let pill = window.debug_bounds("diff-card-whitespace-toggle").unwrap();
    window.simulate_click(pill.center(), gpui::Modifiers::default());
    window.run_until_parked();
    card.read_with(window, |card, _| {
        assert!(card.hide_whitespace_enabled());
        // The pill click must not fold the diff body.
        assert!(card.body_visible);
    });
}

#[test]
fn bridge_layout_builds_compact_streams_and_syncs_scroll_monotonically() {
    let mut old = String::new();
    let mut new = String::new();
    // Leading context + pure insertion of 8 lines
    for i in 1..=6 {
        old.push_str(&format!("let line_{i} = {i};\n"));
        new.push_str(&format!("let line_{i} = {i};\n"));
    }
    for i in 1..=8 {
        new.push_str(&format!("let added_{i} = {i};\n"));
    }
    // Long unchanged context that creates a fold
    for i in 1..=20 {
        old.push_str(&format!("let middle_{i} = {i};\n"));
        new.push_str(&format!("let middle_{i} = {i};\n"));
    }
    // Replacement block + deletion block
    old.push_str("let old_value = 1;\nlet deleted_extra = 2;\n");
    new.push_str("let new_value = 99;\n");
    for i in 1..=6 {
        old.push_str(&format!("let tail_{i} = {i};\n"));
        new.push_str(&format!("let tail_{i} = {i};\n"));
    }

    let lines = diff_lines(&old, &new);
    let card = DiffCard::with_lines("rust".into(), lines);
    let hunks = card.hunks();
    let layout = bridge::BridgeLayout::build(&hunks, &card.lines, false);

    // Pure insertion must not add blank spacer rows to the left stream.
    let added_block = layout
        .blocks
        .iter()
        .find(|b| b.kind == bridge::BridgeBlockKind::Added)
        .expect("added block");
    assert_eq!(added_block.left_y.start, added_block.left_y.end);
    assert_eq!(
        (added_block.right_y.end - added_block.right_y.start).round(),
        (8. * LINE_HEIGHT).round()
    );
    // Modified block has 2 left lines and 1 right line.
    let mod_block = layout
        .blocks
        .iter()
        .find(|b| b.kind == bridge::BridgeBlockKind::Modified)
        .expect("modified block");
    assert_eq!(
        (mod_block.left_y.end - mod_block.left_y.start).round(),
        (2. * LINE_HEIGHT).round()
    );
    assert_eq!(
        (mod_block.right_y.end - mod_block.right_y.start).round(),
        LINE_HEIGHT.round()
    );

    let vh = 200.;
    let max_m = (layout.master_total - vh).max(0.);
    assert_eq!(layout.pane_scrolls(0., vh), (0., 0.));

    let mut prev = (0f32, 0f32);
    for step in 1..=10 {
        let y = max_m * (step as f32 / 10.);
        let current = layout.pane_scrolls(y, vh);
        assert!(current.0 >= prev.0 - 0.01);
        assert!(current.1 >= prev.1 - 0.01);
        prev = current;
    }
    let left_max = (layout.left_offsets.last().copied().unwrap_or(0.) - vh).max(0.);
    let right_max = (layout.right_offsets.last().copied().unwrap_or(0.) - vh).max(0.);
    let end = layout.pane_scrolls(max_m, vh);
    assert!((end.0 - left_max).abs() < 0.01);
    assert!((end.1 - right_max).abs() < 0.01);
}

#[gpui::test]
fn bridge_diff_renders_curves_navigates_hunks_and_expands_folds(cx: &mut gpui::TestAppContext) {
    let mut old = String::new();
    let mut new = String::new();
    for i in 1..=4 {
        old.push_str(&format!("let head_{i} = {i};\n"));
        new.push_str(&format!("let head_{i} = {i};\n"));
    }
    new.push_str("let first_change = true;\n");
    for i in 1..=20 {
        old.push_str(&format!("let mid_{i} = {i};\n"));
        new.push_str(&format!("let mid_{i} = {i};\n"));
    }
    old.push_str("let old_second = 10;\n");
    new.push_str("let new_second = 20;\n");
    for i in 1..=4 {
        old.push_str(&format!("let end_{i} = {i};\n"));
        new.push_str(&format!("let end_{i} = {i};\n"));
    }

    let (card, window) = cx.add_window_view(|_, cx| {
        DiffCard::new(cx, "rust", old, new)
            .path("src/demo.rs")
            .left_title("HEAD")
            .right_title("工作区")
            .diff_style(DiffStyle::Bridge)
            .header_visible(false)
    });
    window.simulate_resize(gpui::size(px(1100.), px(720.)));
    window.run_until_parked();

    assert!(window.debug_bounds("diff-bridge-canvas").is_some());
    assert!(window.debug_bounds("diff-bridge-hunk-counter").is_some());

    let next = window
        .debug_bounds("diff-bridge-next-change")
        .expect("next change button");
    window.simulate_click(next.center(), gpui::Modifiers::default());
    window.run_until_parked();
    card.read_with(window, |card, _| {
        assert_eq!(card.active_change, 1);
        assert!(card.scroll.offset().y <= px(0.));
    });

    let prev = window
        .debug_bounds("diff-bridge-prev-change")
        .expect("prev change button");
    window.simulate_click(prev.center(), gpui::Modifiers::default());
    window.run_until_parked();
    card.read_with(window, |card, _| {
        assert_eq!(card.active_change, 0);
    });

    let fold = window
        .debug_bounds("diff-bridge-fold-left-0")
        .expect("folded context bar");
    let before_rows = card.read_with(window, |card, _| {
        card.bridge.as_ref().unwrap().left_rows.len()
    });
    window.simulate_click(fold.center(), gpui::Modifiers::default());
    window.run_until_parked();
    card.read_with(window, |card, _| {
        assert!(card.expanded_hunks.get(&0).is_some_and(|e| e.all));
        assert!(card.bridge.as_ref().unwrap().left_rows.len() > before_rows);
    });
    assert!(window.debug_bounds("diff-bridge-fold-right-0").is_none());
}

#[test]
fn bridge_snap_y_eliminates_fractional_dpi_row_drift() {
    for scale in [1.0_f32, 1.25, 1.5, 1.75, 2.0] {
        let scroll = 37.3_f32;
        let mut prev_bottom = bridge::snap_y(-scroll, scale);
        for row in 0..120 {
            let raw_y0 = row as f32 * LINE_HEIGHT - scroll;
            let raw_y1 = (row + 1) as f32 * LINE_HEIGHT - scroll;
            let y0 = bridge::snap_y(raw_y0, scale);
            let y1 = bridge::snap_y(raw_y1, scale);
            assert!(
                (y0 - prev_bottom).abs() < 1e-5,
                "adjacent rows must share exact snapped boundary at scale {scale}"
            );
            assert!(
                ((y1 - y0) * scale - ((y1 - y0) * scale).round()).abs() < 1e-3,
                "row height must be an integer number of device pixels at scale {scale}"
            );
            prev_bottom = y1;
        }
        let expected_end = bridge::snap_y(120. * LINE_HEIGHT - scroll, scale);
        assert!(
            (prev_bottom - expected_end).abs() < 1e-5,
            "row 120 bottom must match block endpoint with zero drift at scale {scale}"
        );
    }
}

#[gpui::test]
fn soft_wrap_wraps_long_lines_in_classic_split_and_bridge_without_horizontal_scrollbar(
    cx: &mut gpui::TestAppContext,
) {
    let old = format!(
        "let alpha_old = \"{}\";\nlet second = 2;\n",
        "word_old ".repeat(24)
    );
    let new = format!(
        "let alpha_new = \"{}\";\nlet second = 2;\n",
        "word_new ".repeat(24)
    );
    let (card, window) = cx.add_window_view(|_, cx| {
        DiffCard::new(cx, "rust", old, new).header_visible(false)
    });
    window.simulate_resize(gpui::size(px(420.), px(520.)));
    window.run_until_parked();

    // Classic mode wraps and hides horizontal scrollbar
    assert!(
        window
            .debug_bounds("diff-card-horizontal-scrollbar")
            .is_none()
    );
    card.read_with(window, |card, _| {
        let total = card.row_offsets.last().copied().unwrap_or(0.);
        assert!(
            total > card.rows.as_ref().unwrap().len() as f32 * LINE_HEIGHT,
            "classic wrapped height {total} should exceed single-line row heights"
        );
    });

    // Dragging across wrapped sub-lines copies the unbroken source line
    let body = window.debug_bounds("glass-diff-card-body").unwrap();
    let start = gpui::point(body.left() + px(110.), body.top() + px(LINE_HEIGHT * 0.5));
    let end = gpui::point(body.left() + px(220.), body.top() + px(LINE_HEIGHT * 1.5));
    window.simulate_mouse_down(start, gpui::MouseButton::Left, Default::default());
    window.simulate_mouse_move(end, gpui::MouseButton::Left, Default::default());
    window.simulate_mouse_up(end, gpui::MouseButton::Left, Default::default());
    window.run_until_parked();
    window.simulate_keystrokes("cmd-c");
    let copied = window.read_from_clipboard().unwrap().text().unwrap();
    assert!(!copied.contains('\n'), "soft wrap must not insert newlines");
    assert!(copied.contains("word_old"));

    // Split mode wraps without horizontal scrollbar
    card.update(window, |card, cx| {
        card.set_diff_style(DiffStyle::Split, cx);
    });
    window.run_until_parked();
    assert!(
        window
            .debug_bounds("diff-card-horizontal-scrollbar")
            .is_none()
    );
    card.read_with(window, |card, _| {
        let total = card.row_offsets.last().copied().unwrap_or(0.);
        assert!(
            total > card.rows.as_ref().unwrap().len() as f32 * LINE_HEIGHT,
            "split wrapped height {total} should exceed single-line row heights"
        );
    });

    // Bridge mode wraps and keeps ribbon blocks aligned with offsets
    card.update(window, |card, cx| {
        card.set_diff_style(DiffStyle::Bridge, cx);
    });
    window.run_until_parked();
    assert!(
        window
            .debug_bounds("diff-card-horizontal-scrollbar")
            .is_none()
    );
    card.read_with(window, |card, _| {
        let bridge = card.bridge.as_ref().expect("bridge layout");
        let left_total = bridge.left_offsets.last().copied().unwrap_or(0.);
        let right_total = bridge.right_offsets.last().copied().unwrap_or(0.);
        assert!(left_total > bridge.left_rows.len() as f32 * LINE_HEIGHT);
        assert!(right_total > bridge.right_rows.len() as f32 * LINE_HEIGHT);
        assert_eq!(bridge.blocks.last().unwrap().left_y.end, left_total);
        assert_eq!(bridge.blocks.last().unwrap().right_y.end, right_total);
    });
}

#[gpui::test]
fn primary_changed_line_resolves_added_deleted_and_active_hunks(cx: &mut gpui::TestAppContext) {
    let old = (1..=30)
        .map(|i| format!("line {i}"))
        .collect::<Vec<_>>()
        .join("\n");
    let new = (1..=30)
        .map(|i| match i {
            10 => "line 10 modified".to_owned(),
            25 => "line 25 modified".to_owned(),
            _ => format!("line {i}"),
        })
        .collect::<Vec<_>>()
        .join("\n");
    let (card, window) = cx.add_window_view(|_, cx| DiffCard::new(cx, "rs", old, new));
    window.run_until_parked();

    // Defaults to the first changed hunk (line 10).
    card.read_with(window, |card, _| {
        assert_eq!(card.primary_changed_line(), Some(10));
    });

    // Stepping to the second change hunk targets line 25.
    card.update(window, |card, _| {
        card.active_change = 1;
    });
    card.read_with(window, |card, _| {
        assert_eq!(card.primary_changed_line(), Some(25));
    });

    // Pure deletion maps to the adjacent new-file line.
    card.update(window, |card, cx| {
        card.set_diff("a\nb\nc\nd\n", "a\nc\nd\n", cx);
    });
    card.read_with(window, |card, _| {
        assert_eq!(card.primary_changed_line(), Some(2));
    });
}

#[gpui::test]
fn partial_context_expansion_reveals_ten_lines_from_either_edge(cx: &mut gpui::TestAppContext) {
    let old = (1..=40)
        .map(|i| format!("line {i}"))
        .collect::<Vec<_>>()
        .join("\n");
    let new = (1..=40)
        .map(|i| {
            if i == 40 {
                "line 40 modified".to_owned()
            } else {
                format!("line {i}")
            }
        })
        .collect::<Vec<_>>()
        .join("\n");
    let (card, window) = cx.add_window_view(|_, cx| DiffCard::new(cx, "rs", old, new));
    window.simulate_resize(gpui::size(px(900.), px(900.)));
    window.run_until_parked();

    let hidden_count = |card: &DiffCard| {
        card.hunks().into_iter().find_map(|row| match row {
            Row::Hunk { count, .. } => Some(count),
            _ => None,
        })
    };

    let initial = card.read_with(window, |card, _| hidden_count(card)).unwrap();
    assert!(initial > CONTEXT_STEP * 2);

    let top_btn = window.debug_bounds("glass-diff-hunk-0-top").unwrap();
    window.simulate_click(top_btn.center(), gpui::Modifiers::default());
    window.run_until_parked();
    assert_eq!(
        card.read_with(window, |card, _| hidden_count(card)),
        Some(initial - CONTEXT_STEP)
    );

    let bottom_btn = window.debug_bounds("glass-diff-hunk-0-bottom").unwrap();
    window.simulate_click(bottom_btn.center(), gpui::Modifiers::default());
    window.run_until_parked();
    assert_eq!(
        card.read_with(window, |card, _| hidden_count(card)),
        Some(initial - CONTEXT_STEP * 2)
    );

    let expand_all = window.debug_bounds("glass-diff-hunk-0").unwrap();
    window.simulate_click(expand_all.center(), gpui::Modifiers::default());
    window.run_until_parked();
    assert_eq!(card.read_with(window, |card, _| hidden_count(card)), None);
}

#[gpui::test]
fn double_and_triple_click_select_word_and_line_across_diff_styles(
    cx: &mut gpui::TestAppContext,
) {
    let old = "    external_status_bar: bool,\n    next_document_id: u64,\n";
    let new = "    external_status_bar: bool,\n    next_document_id: usize,\n";
    let (card, window) = cx.add_window_view(|_, cx| {
        DiffCard::new(cx, "rust", old, new).header_visible(false)
    });
    window.simulate_resize(gpui::size(px(1000.), px(400.)));

    for style in [DiffStyle::Classic, DiffStyle::Split, DiffStyle::Bridge] {
        card.update(window, |card, cx| {
            card.set_diff_style(style, cx);
            card.selection = None;
        });
        window.run_until_parked();

        let body = window.debug_bounds("glass-diff-card-body").unwrap();
        let line0_y = body.top() + px(LINE_HEIGHT / 2.);
        let line1_y = line0_y + px(LINE_HEIGHT);
        let text_x = match style {
            DiffStyle::Classic => body.left() + px(130.),
            DiffStyle::Split => body.left() + px(95.),
            DiffStyle::Bridge => body.left() + px(55.),
        };

        // Double click on `external_status_bar` selects the whole identifier.
        window.simulate_event(gpui::MouseDownEvent {
            position: gpui::point(text_x, line0_y),
            button: gpui::MouseButton::Left,
            click_count: 2,
            ..Default::default()
        });
        window.simulate_mouse_up(
            gpui::point(text_x, line0_y),
            gpui::MouseButton::Left,
            Default::default(),
        );
        window.run_until_parked();
        let selected_word = card.read_with(window, |card, _| card.selected_text());
        assert_eq!(
            selected_word.as_deref(),
            Some("external_status_bar"),
            "double-click should select identifier in {style:?}"
        );
        window.simulate_keystrokes("cmd-c");
        assert_eq!(
            window.read_from_clipboard().unwrap().text().unwrap(),
            "external_status_bar"
        );

        // Triple click on row 0 selects the full row; dragging to row 1 extends to both full rows.
        window.simulate_event(gpui::MouseDownEvent {
            position: gpui::point(text_x, line0_y),
            button: gpui::MouseButton::Left,
            click_count: 3,
            ..Default::default()
        });
        window.run_until_parked();
        let selected_line = card.read_with(window, |card, _| card.selected_text());
        assert_eq!(
            selected_line.as_deref(),
            Some("    external_status_bar: bool,"),
            "triple-click should select full line in {style:?}"
        );

        window.simulate_mouse_move(
            gpui::point(text_x, line1_y),
            gpui::MouseButton::Left,
            Default::default(),
        );
        window.simulate_mouse_up(
            gpui::point(text_x, line1_y),
            gpui::MouseButton::Left,
            Default::default(),
        );
        window.run_until_parked();
        let selected_lines = card.read_with(window, |card, _| card.selected_text());
        assert_eq!(
            selected_lines.as_deref(),
            Some("    external_status_bar: bool,\n    next_document_id: u64,"),
            "triple-click + drag should extend by full lines in {style:?}"
        );
    }
}

#[gpui::test]
fn bridge_wrap_toggle_and_hidden_topbar_work(cx: &mut gpui::TestAppContext) {
    let old = format!(
        "let alpha_old = \"{}\";\nlet mid = 1;\nlet beta_old = 2;\n",
        "word_old ".repeat(24)
    );
    let new = format!(
        "let alpha_new = \"{}\";\nlet mid = 1;\nlet beta_new = 3;\n",
        "word_new ".repeat(24)
    );
    let (card, window) = cx.add_window_view(|_, cx| {
        DiffCard::new(cx, "rust", old.clone(), new.clone())
            .diff_style(DiffStyle::Bridge)
            .header_visible(false)
    });
    window.simulate_resize(gpui::size(px(640.), px(480.)));
    window.run_until_parked();

    assert!(window.debug_bounds("diff-bridge-topbar").is_some());
    assert!(card.read_with(window, |c, _| c.soft_wrap_enabled()));
    assert!(
        window
            .debug_bounds("diff-card-horizontal-scrollbar")
            .is_none()
    );

    let toggle = window
        .debug_bounds("diff-card-wrap-toggle")
        .expect("wrap toggle pill");
    window.simulate_click(toggle.center(), gpui::Modifiers::default());
    window.run_until_parked();
    assert!(!card.read_with(window, |c, _| c.soft_wrap_enabled()));
    assert!(
        window
            .debug_bounds("diff-card-horizontal-scrollbar")
            .is_some()
    );

    window.simulate_click(toggle.center(), gpui::Modifiers::default());
    window.run_until_parked();
    assert!(card.read_with(window, |c, _| c.soft_wrap_enabled()));
    assert!(
        window
            .debug_bounds("diff-card-horizontal-scrollbar")
            .is_none()
    );

    let (hidden, window2) = cx.add_window_view(|_, cx| {
        DiffCard::new(cx, "rust", old, new)
            .diff_style(DiffStyle::Bridge)
            .header_visible(false)
            .bridge_topbar_visible(false)
    });
    window2.simulate_resize(gpui::size(px(640.), px(480.)));
    window2.run_until_parked();
    assert!(window2.debug_bounds("diff-bridge-topbar").is_none());
    let (idx, total) = hidden.read_with(window2, |c, _| c.change_progress());
    assert_eq!(idx, 0);
    assert_eq!(total, 2);
    hidden.update(window2, |c, cx| c.jump_change(1, cx));
    window2.run_until_parked();
    assert_eq!(hidden.read_with(window2, |c, _| c.change_progress().0), 1);
}

#[gpui::test]
fn bridge_empty_tail_renders_on_shorter_side(cx: &mut gpui::TestAppContext) {
    let old = "let a = 1;\nlet b = 2;\n".to_owned();
    let mut new = old.clone();
    for i in 0..20 {
        new.push_str(&format!("let added_{i} = {i};\n"));
    }
    let (_card, window) = cx.add_window_view(|_, cx| {
        DiffCard::new(cx, "rust", old, new)
            .diff_style(DiffStyle::Bridge)
            .header_visible(false)
            .fill_height(true)
    });
    window.simulate_resize(gpui::size(px(800.), px(480.)));
    window.run_until_parked();

    assert!(
        window
            .debug_bounds("diff-bridge-empty-tail-left")
            .is_some(),
        "shorter left pane should render empty-tail shading"
    );
    assert!(
        window
            .debug_bounds("diff-bridge-empty-tail-right")
            .is_none(),
        "longer right pane filling the viewport should not render empty-tail shading"
    );
}

#[test]
fn large_300k_line_diff_prepares_and_queries_viewport_fast() {
    use std::time::Instant;

    // Synthesize a 300k-line diff (~180k added, ~120k deleted, 1,000 hunks)
    // mirroring huge generated files like schemas.go.
    let hunks = 1_000usize;
    let mut lines = Vec::with_capacity(hunks * 303);
    let mut old_no = 1usize;
    let mut new_no = 1usize;
    let mut hunk_actions = Vec::with_capacity(hunks);
    for h in 0..hunks {
        for c in 0..3 {
            lines.push(DiffLine {
                kind: DiffLineKind::Context,
                old_number: Some(old_no),
                new_number: Some(new_no),
                text: format!("// hunk {h} context {c}").into(),
            });
            old_no += 1;
            new_no += 1;
        }
        let h_old_start = old_no;
        let h_new_start = new_no;
        for d in 0..120 {
            lines.push(DiffLine {
                kind: DiffLineKind::Deleted,
                old_number: Some(old_no),
                new_number: None,
                text: format!("    FieldOld_{h}_{d} string `json:\"old_{d}\"`").into(),
            });
            old_no += 1;
        }
        for a in 0..180 {
            lines.push(DiffLine {
                kind: DiffLineKind::Added,
                old_number: None,
                new_number: Some(new_no),
                text: format!("    FieldNew_{h}_{a} string `json:\"new_{a}\"`").into(),
            });
            new_no += 1;
        }
        hunk_actions.push(DiffHunkAction {
            index: h,
            old_start: h_old_start,
            old_count: 120,
            new_start: h_new_start,
            new_count: 180,
            primary_label: "暂存".into(),
            secondary_label: Some("撤销".into()),
        });
    }

    let t0 = Instant::now();
    let prepared = DiffCard::prepare(lines, true);
    let prepare_ms = t0.elapsed().as_secs_f64() * 1000.0;
    assert_eq!(prepared.totals, (180_000, 120_000));

    // Build BridgeLayout and verify viewport binary search & hunk lookup.
    let mut card = DiffCard::with_lines("go".into(), prepared.lines);
    card.paired_line = prepared.paired_line;
    card.line_columns = prepared.line_columns;
    card.max_columns = prepared.max_columns;
    card.totals = prepared.totals;
    card.whitespace_pairs = prepared.whitespace_pairs;
    card.base_unified_rows = Some(Rc::new(prepared.base_unified_rows));
    card.cached_hunk_count = prepared.cached_hunk_count;
    card.hunk_actions = hunk_actions;

    // Word tints start completely empty (lazy).
    assert!(card.word_tints.is_empty());

    let t1 = Instant::now();
    let layout = card.bridge_layout_wrapped(None, px(8.));
    let bridge_ms = t1.elapsed().as_secs_f64() * 1000.0;
    assert_eq!(layout.change_blocks.len(), hunks);

    // Simulate 100 viewport scroll frames querying visible blocks & hunk actions.
    let t2 = Instant::now();
    let mut matched_hunks = 0usize;
    for step in 0..100 {
        let scroll_y = (step as f32) * 15_000.0;
        let (left_scroll, right_scroll) = layout.pane_scrolls(scroll_y, 800.0);
        let visible = layout.visible_block_range(left_scroll, right_scroll, 800.0);
        assert!(
            visible.len() < 64,
            "visible block slice should stay viewport-bounded, got {}",
            visible.len()
        );
        for block in &layout.blocks[visible] {
            if block.change_id.is_some()
                && card
                    .hunk_action_for_lines(block.first_old_line, block.first_new_line)
                    .is_some()
            {
                matched_hunks += 1;
            }
        }
    }
    let frames_100_ms = t2.elapsed().as_secs_f64() * 1000.0;
    assert!(matched_hunks > 0);

    // Lazy word tint on one visible line computes only that pair.
    let ranges = card.ensure_word_ranges(3);
    assert!(ranges.is_some());
    assert_eq!(card.word_tints.len(), 2);

    eprintln!(
        "[300k diff] prepare={prepare_ms:.1}ms, bridge_layout={bridge_ms:.1}ms, 100_viewport_frames={frames_100_ms:.2}ms"
    );
}
