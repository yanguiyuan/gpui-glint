    use super::*;
    use gpui::AppContext;

    #[gpui::test]
    fn drag_copies_original_text_in_unified_and_split_diffs(cx: &mut gpui::TestAppContext) {
        let (card, window) = cx.add_window_view(|_, cx| {
            DiffCard::new(cx, "text", "旧  value\nnext\n", "旧 value\nnext\n")
        });
        window.simulate_resize(gpui::size(px(600.), px(400.)));
        window.run_until_parked();
        let drag = |window: &mut gpui::VisualTestContext, from_x: Pixels, to_x: Pixels| {
            let body = window.debug_bounds("glass-diff-card-body").unwrap();
            let start = gpui::point(from_x, body.top() + px(LINE_HEIGHT / 2.));
            let end = gpui::point(to_x, start.y + px(LINE_HEIGHT));
            window.simulate_mouse_down(start, gpui::MouseButton::Left, Default::default());
            window.simulate_mouse_move(end, gpui::MouseButton::Left, Default::default());
            window.simulate_mouse_up(end, gpui::MouseButton::Left, Default::default());
            window.run_until_parked();
        };

        let body = window.debug_bounds("glass-diff-card-body").unwrap();
        drag(window, body.left() + px(94.), body.left() + px(250.));
        window.simulate_keystrokes("ctrl-c");
        assert_eq!(
            window.read_from_clipboard().unwrap().text().unwrap(),
            "旧 value\nnext"
        );

        card.update(window, |card, cx| card.set_side_by_side(true, cx));
        window.run_until_parked();
        let body = window.debug_bounds("glass-diff-card-body").unwrap();
        drag(window, body.left() + px(50.), body.right() - px(20.));
        window.simulate_keystrokes("cmd-c");
        assert_eq!(
            window.read_from_clipboard().unwrap().text().unwrap(),
            "旧  value\nnext"
        );
    }

    #[gpui::test]
    fn background_preparation_installs_cached_rows_and_keeps_virtual_rendering(
        cx: &mut gpui::TestAppContext,
    ) {
        let prepared = std::thread::spawn(|| {
            let old = "context: original value\n".repeat(100_000);
            let new = format!("{old}changed: yes\n");
            DiffCard::prepare(diff_lines(&old, &new), true)
        })
        .join()
        .unwrap();
        assert_eq!(prepared.totals, (1, 0));
        assert!(
            prepared.rows.len() < 20,
            "unchanged context stays collapsed"
        );
        let (card, window) = cx.add_window_view(|_, cx| {
            DiffCard::from_prepared(cx, "yaml", prepared).side_by_side(true)
        });
        card.read_with(window, |card, _| {
            assert_eq!(card.stats(), (1, 0));
            assert!(card.side_by_side);
            assert!(card.rows.is_some());
            assert!(card.runs.len() < 64);
            assert!(card.rendered_rows.len() < 64);
        });
    }

    #[gpui::test]
    fn fill_height_respects_host_height_instead_of_window_height(cx: &mut gpui::TestAppContext) {
        struct Host {
            card: gpui::Entity<DiffCard>,
            height: Pixels,
        }
        impl Render for Host {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                div()
                    .w(px(600.))
                    .h(self.height)
                    .flex()
                    .flex_col()
                    .child(div().h(px(48.)).flex_shrink_0())
                    .child(self.card.clone())
                    .child(
                        div()
                            .debug_selector(|| "bounded-diff-footer".into())
                            .h(px(24.))
                            .flex_shrink_0(),
                    )
            }
        }
        let card = cx.new(|cx| {
            DiffCard::new(cx, "text", "", "changed\n".repeat(1000))
                .side_by_side(true)
                .fill_height(true)
                .header_visible(false)
        });
        let (host, window) = cx.add_window_view(|_, _| Host {
            card: card.clone(),
            height: px(260.),
        });
        for height in [260., 180., 420.] {
            host.update(window, |host, cx| {
                host.height = px(height);
                cx.notify();
            });
            window.run_until_parked();
            let body = window.debug_bounds("glass-diff-card-body").unwrap();
            assert!(
                window
                    .debug_bounds("diff-card-horizontal-scrollbar")
                    .is_none()
            );
            let footer = window.debug_bounds("bounded-diff-footer").unwrap();
            assert!(body.size.height > px(20.));
            assert!(body.bottom() <= footer.top() + px(1.));
            assert!(footer.bottom() <= px(height) + px(1.));
            card.read_with(window, |card, _| {
                assert!(card.scroll.max_offset().y > px(1000.))
            });
        }
    }

    #[gpui::test]
    fn diff_scrollbars_reveal_long_lines_and_drag_virtual_rows_to_both_ends(
        cx: &mut gpui::TestAppContext,
    ) {
        let old = (0..300)
            .map(|i| format!("old_{i} = \"{}\";\n", "a".repeat(400)))
            .collect::<String>();
        let new = (0..300)
            .map(|i| format!("new_{i} = \"{}\";\n", "b".repeat(400)))
            .collect::<String>();
        let (card, window) = cx.add_window_view(|_, cx| {
            DiffCard::new(cx, "rust", old, new)
                .side_by_side(true)
                .soft_wrap(false)
        });
        window.simulate_resize(gpui::size(px(800.), px(500.)));
        window.run_until_parked();
        let body = window.debug_bounds("glass-diff-card-body").unwrap();
        let horizontal = window
            .debug_bounds("diff-card-horizontal-scrollbar")
            .unwrap();
        let vertical = window.debug_bounds("diff-card-vertical-scrollbar").unwrap();
        assert_eq!(horizontal.size.height, px(12.));
        assert_eq!(vertical.size.width, px(12.));
        assert!(vertical.size.height > px(100.));
        window.simulate_event(gpui::ScrollWheelEvent {
            position: body.center(),
            delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(-120.))),
            modifiers: gpui::Modifiers {
                shift: true,
                ..Default::default()
            },
            ..Default::default()
        });
        window.run_until_parked();
        card.read_with(window, |card, _| {
            assert!(card.horizontal_scroll.offset().x < px(0.));
            assert_eq!(
                card.scroll.offset().y,
                px(0.),
                "Shift+wheel only scrolls horizontally"
            );
        });
        for (start, end, right) in [
            (
                horizontal.left() + px(3.),
                horizontal.right() + px(80.),
                true,
            ),
            (
                horizontal.right() - px(3.),
                horizontal.left() - px(80.),
                false,
            ),
        ] {
            let from = gpui::point(start, horizontal.center().y);
            let to = gpui::point(end, horizontal.center().y + px(35.));
            window.simulate_mouse_down(from, gpui::MouseButton::Left, Default::default());
            window.simulate_mouse_move(to, gpui::MouseButton::Left, Default::default());
            window.simulate_mouse_up(to, gpui::MouseButton::Left, Default::default());
            window.run_until_parked();
            card.read_with(window, |card, _| {
                if right {
                    assert!(card.horizontal_scroll.offset().x < px(-1000.));
                } else {
                    assert_eq!(card.horizontal_scroll.offset().x, px(0.));
                }
            });
        }
        for (start, end, bottom) in [
            (vertical.top() + px(3.), vertical.bottom() + px(80.), true),
            (vertical.bottom() - px(3.), vertical.top() - px(80.), false),
        ] {
            let from = gpui::point(vertical.center().x, start);
            let to = gpui::point(vertical.center().x + px(35.), end);
            window.simulate_mouse_down(from, gpui::MouseButton::Left, Default::default());
            window.simulate_mouse_move(to, gpui::MouseButton::Left, Default::default());
            window.simulate_mouse_up(to, gpui::MouseButton::Left, Default::default());
            window.run_until_parked();
            card.read_with(window, |card, _| {
                if bottom {
                    assert_eq!(card.rendered_rows.end, 300);
                    assert!(card.scroll.offset().y < px(-1000.));
                } else {
                    assert_eq!(card.scroll.offset().y, px(0.));
                }
                assert!(
                    card.rendered_rows.len() < 80,
                    "dragging keeps row virtualization"
                );
            });
        }
    }

    #[gpui::test]
    fn tabs_keep_indentation_and_source_offsets_in_diff_lines(cx: &mut gpui::TestAppContext) {
        let (_, window) =
            cx.add_window_view(|_, cx| DiffCard::new(cx, "go", "\treturn nil", "\t\treturn err"));
        window.update(|window, cx| {
            let text: SharedString = "\t \t中文 return".into();
            let mut element = DiffLineElement {
                selection: None,
                runs: dim_runs(&text, 0x555555),
                text: text.clone(),
                shaped: None,
                horizontal: None,
                measurement: None,
            };
            let mut spaces = DiffLineElement {
                selection: None,
                runs: dim_runs("        中文 return", 0x555555),
                text: "        中文 return".into(),
                shaped: None,
                horizontal: None,
                measurement: None,
            };
            let tabbed = element
                .prepaint(None, None, Bounds::default(), &mut (), window, cx)
                .line
                .unwrap();
            let spaced = spaces
                .prepaint(None, None, Bounds::default(), &mut (), window, cx)
                .line
                .unwrap();
            assert!(tabbed.x_for_index(1) > tabbed.x_for_index(0));
            assert_eq!(tabbed.x_for_index(3), spaced.x_for_index(8));
            assert_eq!(tabbed.len(), text.len());
            assert_eq!(
                element.text, text,
                "display expansion must not alter copy/source data"
            );
        });
    }

    #[gpui::test]
    fn clickable_title_emits_navigation_without_folding_diff(cx: &mut gpui::TestAppContext) {
        use std::{cell::Cell, rc::Rc};
        let (card, window) = cx.add_window_view(|_, cx| {
            DiffCard::new(cx, "rust", "old", "new")
                .name("src/main.rs")
                .title_clickable(true)
        });
        let count = Rc::new(Cell::new(0));
        let hits = count.clone();
        window.update(|_, cx| {
            cx.subscribe(&card, move |_, _: &DiffCardEvent, _| {
                hits.set(hits.get() + 1)
            })
            .detach()
        });
        let title = window.debug_bounds("diff-card-title").unwrap();
        window.simulate_click(title.center(), gpui::Modifiers::default());
        window.run_until_parked();
        assert_eq!(count.get(), 1);
        card.read_with(window, |card, _| assert!(card.body_visible));
        let header = window.debug_bounds("diff-card-header").unwrap();
        window.simulate_click(
            gpui::point(header.right() - px(10.), header.center().y),
            gpui::Modifiers::default(),
        );
        window.run_until_parked();
        card.read_with(window, |card, _| assert!(!card.body_visible));
        assert_eq!(count.get(), 1);
    }

    #[gpui::test]
    fn long_diff_only_builds_visible_rows_reuses_highlights_and_scrolls_to_end(
        cx: &mut gpui::TestAppContext,
    ) {
        let text = (0..3000)
            .map(|index| format!("let item_{index} = {index};\n"))
            .collect::<String>();
        let (card, window) = cx.add_window_view(|_, cx| DiffCard::new(cx, "rust", "", text));
        window.run_until_parked();
        let rows = card.update(window, |card, cx| {
            assert!(card.rendered_rows.len() < 50);
            assert!(card.runs.len() < 50);
            assert!(card.scroll.max_offset().y > px(50_000.));
            let rows = card.rows.as_ref().unwrap().clone();
            cx.notify();
            rows
        });
        window.run_until_parked();
        let bounds = window.debug_bounds("glass-diff-card-body").unwrap();
        window.simulate_event(gpui::ScrollWheelEvent {
            position: bounds.center(),
            delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(-2000.))),
            ..Default::default()
        });
        window.run_until_parked();
        card.update(window, |card, _| assert!(card.rendered_rows.start > 50));
        card.update(window, |card, cx| {
            assert!(Rc::ptr_eq(&rows, card.rows.as_ref().unwrap()));
            card.scroll.scroll_to_bottom();
            cx.notify();
        });
        window.run_until_parked();
        card.update(window, |card, cx| {
            assert_eq!(card.rendered_rows.end, 3000);
            assert!(card.rendered_rows.len() < 50);
            assert!(card.runs.contains_key(&2999));
            card.set_lines(Vec::new(), cx);
        });
        window.run_until_parked();
        card.update(window, |card, _| {
            assert_eq!(card.stats(), (0, 0));
            assert_eq!(card.row_offsets, vec![0.]);
            assert!(card.runs.is_empty());
        });
    }

    #[test]
    fn minified_word_diff_has_bounded_cost() {
        let old = "a + ".repeat(2000);
        let new = "b + ".repeat(2000);
        let (deleted, added) = changed_word_ranges(&old, &new);
        assert_eq!(deleted, vec![0..old.len()]);
        assert_eq!(added, vec![0..new.len()]);
    }

    #[test]
    fn diff_produces_context_and_pairs() {
        let old = "mod a;\npub use b::{One, Two};\nmod c;\n";
        let new = "mod a;\npub use b::{One, Two};\nmod d;\n\nmod e;\n";
        let lines = diff_lines(old, new);
        let kinds: Vec<DiffLineKind> = lines.iter().map(|line| line.kind).collect();
        assert_eq!(
            kinds,
            vec![
                DiffLineKind::Context,
                DiffLineKind::Context,
                DiffLineKind::Deleted,
                DiffLineKind::Added,
                DiffLineKind::Added,
                DiffLineKind::Added,
            ]
        );
        // Context rows carry the new numbering; deleted keep the old one.
        assert_eq!(lines[0].new_number, Some(1));
        assert_eq!(lines[2].old_number, Some(3));
        assert_eq!(lines[3].new_number, Some(3));
        assert_eq!(lines[3].old_number, None);
    }

    #[test]
    fn side_by_side_aligns_replacements_and_pads_unequal_change_groups() {
        let lines = diff_lines("same\nold1\nold2\ntail\n", "same\nnew\ntail\nextra\n");
        let rows = split_rows((0..lines.len()).map(Row::Line).collect(), &lines);
        let pairs: Vec<_> = rows
            .into_iter()
            .map(|row| match row {
                Row::Pair(left, right) => (
                    left.map(|i| lines[i].text.to_string()),
                    right.map(|i| lines[i].text.to_string()),
                ),
                _ => panic!("expected paired lines"),
            })
            .collect();
        assert_eq!(
            pairs,
            vec![
                (Some("same".into()), Some("same".into())),
                (Some("old1".into()), Some("new".into())),
                (Some("old2".into()), None),
                (Some("tail".into()), Some("tail".into())),
                (None, Some("extra".into())),
            ]
        );
    }

    #[gpui::test]
    fn side_by_side_reuses_hunk_disclosures_and_virtualizes_rows(cx: &mut gpui::TestAppContext) {
        let old = (0..3000).map(|i| format!("line {i}\n")).collect::<String>();
        let new = old.replace("line 1500\n", "changed\n");
        let (card, window) =
            cx.add_window_view(|_, cx| DiffCard::new(cx, "text", old, new).side_by_side(true));
        window.run_until_parked();
        card.update(window, |card, cx| {
            assert!(
                card.rows
                    .as_ref()
                    .unwrap()
                    .iter()
                    .any(|row| matches!(row, Row::Hunk { .. }))
            );
            card.expand_all(cx);
        });
        window.run_until_parked();
        card.update(window, |card, cx| {
            assert_eq!(card.rows.as_ref().unwrap().len(), 3000);
            assert!(card.rendered_rows.len() < 100);
            card.set_side_by_side(false, cx);
        });
        window.run_until_parked();
        card.update(window, |card, _| {
            assert!(
                card.rows
                    .as_ref()
                    .unwrap()
                    .iter()
                    .all(|row| matches!(row, Row::Line(_)))
            );
        });
    }

    #[test]
    fn word_ranges_mark_only_changed_tokens() {
        let (deleted, added) = changed_word_ranges("mod compound_input;", "mod select_field;");
        assert_eq!(deleted, vec![4..18]); // compound_input
        assert_eq!(added, vec![4..16]); // select_field
    }

    fn legacy_changed_word_ranges(
        deleted: &str,
        added: &str,
    ) -> (Vec<Range<usize>>, Vec<Range<usize>>) {
        fn words(text: &str) -> Vec<(Range<usize>, &str)> {
            let mut result = Vec::new();
            let mut start = None;
            let mut wordlike = false;
            for (index, ch) in text.char_indices() {
                let current = ch.is_alphanumeric() || ch == '_';
                if current != wordlike
                    && let Some(begin) = start.take()
                {
                    result.push((begin..index, &text[begin..index]));
                }
                if current != wordlike || start.is_none() {
                    start = Some(index);
                }
                wordlike = current;
            }
            if let Some(begin) = start {
                result.push((begin..text.len(), &text[begin..]));
            }
            result
        }
        let old_words = words(deleted);
        let new_words = words(added);
        if old_words.len().saturating_mul(new_words.len()) > 100_000 {
            return (vec![0..deleted.len()], vec![0..added.len()]);
        }
        let mut lcs = vec![vec![0u32; new_words.len() + 1]; old_words.len() + 1];
        for i in (0..old_words.len()).rev() {
            for j in (0..new_words.len()).rev() {
                lcs[i][j] = if old_words[i].1 == new_words[j].1 {
                    lcs[i + 1][j + 1] + 1
                } else {
                    lcs[i + 1][j].max(lcs[i][j + 1])
                };
            }
        }
        let mut deleted_changed = Vec::new();
        let mut added_changed = Vec::new();
        let (mut i, mut j) = (0, 0);
        while i < old_words.len() && j < new_words.len() {
            if old_words[i].1 == new_words[j].1 {
                i += 1;
                j += 1;
            } else if lcs[i + 1][j] >= lcs[i][j + 1] {
                deleted_changed.push(old_words[i].0.clone());
                i += 1;
            } else {
                added_changed.push(new_words[j].0.clone());
                j += 1;
            }
        }
        while i < old_words.len() {
            deleted_changed.push(old_words[i].0.clone());
            i += 1;
        }
        while j < new_words.len() {
            added_changed.push(new_words[j].0.clone());
            j += 1;
        }
        (deleted_changed, added_changed)
    }

    #[test]
    fn word_ranges_optimized_matches_legacy_across_edge_cases() {
        let cases = [
            ("", ""),
            ("same line", "same line"),
            ("", "inserted"),
            ("deleted", ""),
            ("mod compound_input;", "mod compare_input;"),
            ("foo", "foo_bar"),
            ("foo_bar", "bar"),
            ("a = b;", "a += b;"),
            ("a   b", "a b"),
            ("a b a", "a a"),
            ("a b b", "a b"),
            ("x x y", "x y"),
            ("let v = foo(a, b, c);", "let v = bar(a, x, c, d);"),
            ("中文_旧变量 + 数值 == 1", "中文_新变量 + 数值 != 2"),
            ("let msg = \"你好 世界\";", "let msg = \"你好 Rust 世界\";"),
            ("🚀 a b c", "🚀 a x c"),
        ];
        for (old, new) in cases {
            assert_eq!(
                changed_word_ranges(old, new),
                legacy_changed_word_ranges(old, new),
                "mismatch for old={old:?}, new={new:?}"
            );
        }

        // Larger flat-Vec DP path (> 2048 cells): 60 tokens x 60 tokens = 3721 cells.
        let big_old = (0..60)
            .map(|i| if i % 7 == 0 { format!("old_{i}") } else { format!("tok_{i}") })
            .collect::<Vec<_>>()
            .join(" ");
        let big_new = (0..60)
            .map(|i| if i % 7 == 0 { format!("new_{i}") } else { format!("tok_{i}") })
            .collect::<Vec<_>>()
            .join(" ");
        assert_eq!(
            changed_word_ranges(&big_old, &big_new),
            legacy_changed_word_ranges(&big_old, &big_new)
        );
    }

    #[test]
    #[ignore = "manual performance benchmark"]
    fn diff_word_ranges_performance() {
        use std::time::Instant;

        fn median_ms(samples: &mut [f64]) -> f64 {
            samples.sort_by(f64::total_cmp);
            samples[samples.len() / 2]
        }

        // (a) 1,000 realistic code-edit pairs (~120 chars, 1-3 edited tokens).
        let realistic: Vec<(String, String)> = (0..1000)
            .map(|i| {
                let old = format!(
                    "    pub fn handle_request_batch_{i}(&mut self, state: &AppState, timeout_ms: u64, retry_count: usize) -> Result<ResponsePayload, ServiceError> {{"
                );
                let new = format!(
                    "    pub fn handle_request_batch_{i}(&mut self, state: &AppState, timeout_ms: u128, max_retries: usize) -> Result<ResponsePayload, ServiceError> {{"
                );
                (old, new)
            })
            .collect();

        let mut old_t = Vec::new();
        let mut new_t = Vec::new();
        for _ in 0..7 {
            let t0 = Instant::now();
            let mut old_out = 0usize;
            for (a, b) in &realistic {
                let (d, ad) = legacy_changed_word_ranges(a, b);
                old_out += d.len() + ad.len();
            }
            old_t.push(t0.elapsed().as_secs_f64() * 1000.0);

            let t1 = Instant::now();
            let mut new_out = 0usize;
            for (a, b) in &realistic {
                let (d, ad) = changed_word_ranges(a, b);
                new_out += d.len() + ad.len();
            }
            new_t.push(t1.elapsed().as_secs_f64() * 1000.0);
            assert_eq!(new_out, old_out);
        }
        let om = median_ms(&mut old_t);
        let nm = median_ms(&mut new_t);
        eprintln!(
            "[word_diff realistic 1000 pairs] {:.3}ms -> {:.3}ms ({:.1}x)",
            om,
            nm,
            om / nm.max(1e-6)
        );

        // (b) 400 heavy multi-edit line pairs (~50 tokens/line, ~15 changed tokens).
        let heavy: Vec<(String, String)> = (0..400)
            .map(|row| {
                let old = (0..50)
                    .map(|i| {
                        if i % 3 == 0 {
                            format!("old_{row}_{i}")
                        } else {
                            format!("keep_{i}")
                        }
                    })
                    .collect::<Vec<_>>()
                    .join(" ");
                let new = (0..50)
                    .map(|i| {
                        if i % 3 == 0 {
                            format!("new_{row}_{i}")
                        } else {
                            format!("keep_{i}")
                        }
                    })
                    .collect::<Vec<_>>()
                    .join(" ");
                (old, new)
            })
            .collect();

        let mut hold_t = Vec::new();
        let mut hnew_t = Vec::new();
        for _ in 0..7 {
            let t0 = Instant::now();
            let mut old_out = 0usize;
            for (a, b) in &heavy {
                let (d, ad) = legacy_changed_word_ranges(a, b);
                old_out += d.len() + ad.len();
            }
            hold_t.push(t0.elapsed().as_secs_f64() * 1000.0);

            let t1 = Instant::now();
            let mut new_out = 0usize;
            for (a, b) in &heavy {
                let (d, ad) = changed_word_ranges(a, b);
                new_out += d.len() + ad.len();
            }
            hnew_t.push(t1.elapsed().as_secs_f64() * 1000.0);
            assert_eq!(new_out, old_out);
        }
        let hom = median_ms(&mut hold_t);
        let hnm = median_ms(&mut hnew_t);
        eprintln!(
            "[word_diff heavy 400x50tok] {:.3}ms -> {:.3}ms ({:.1}x)",
            hom,
            hnm,
            hom / hnm.max(1e-6)
        );

        // (c) End-to-end DiffCard::prepare on 2,000-line diff with 500 replaced line pairs.
        let mut lines = Vec::with_capacity(2000);
        for i in 0..500 {
            lines.push(DiffLine {
                kind: DiffLineKind::Context,
                old_number: Some(i * 3 + 1),
                new_number: Some(i * 3 + 1),
                text: format!("    let unchanged_{i} = compute_value(alpha, beta, gamma);").into(),
            });
            lines.push(DiffLine {
                kind: DiffLineKind::Deleted,
                old_number: Some(i * 3 + 2),
                new_number: None,
                text: format!(
                    "    let result_{i} = dispatch_handler(ctx, timeout_ms, retry_limit, payload);"
                )
                .into(),
            });
            lines.push(DiffLine {
                kind: DiffLineKind::Added,
                old_number: None,
                new_number: Some(i * 3 + 2),
                text: format!(
                    "    let result_{i} = dispatch_handler(ctx, timeout_ms, max_retries, payload);"
                )
                .into(),
            });
            lines.push(DiffLine {
                kind: DiffLineKind::Context,
                old_number: Some(i * 3 + 3),
                new_number: Some(i * 3 + 3),
                text: "}".into(),
            });
        }
        let mut prep_t = Vec::new();
        for _ in 0..7 {
            let cloned = lines.clone();
            let t0 = Instant::now();
            let prepared = DiffCard::prepare(cloned, true);
            prep_t.push(t0.elapsed().as_secs_f64() * 1000.0);
            assert_eq!(prepared.totals, (500, 500));
        }
        eprintln!(
            "[DiffCard::prepare 2000 lines / 500 pairs] {:.3}ms",
            median_ms(&mut prep_t)
        );
    }

    #[test]
    fn trailing_newline_yields_no_phantom_line() {
        let lines = diff_lines("a\n", "a\n");
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0].kind, DiffLineKind::Context);
    }

    #[test]
    fn whitespace_only_detection_ignores_spacing_but_not_content() {
        assert!(is_whitespace_only_change("let a  = 1;", "let a = 1;"));
        assert!(is_whitespace_only_change("\tx = y;", "        x = y;"));
        assert!(is_whitespace_only_change("a  b", "a b  "));
        // Identical text is not a change, and punctuation is content.
        assert!(!is_whitespace_only_change("let a = 1;", "let a = 1;"));
        assert!(!is_whitespace_only_change("a.b", "a,b"));
        assert!(!is_whitespace_only_change("let a = 1;", "let a = 2;"));
    }

    #[test]
    fn visualize_whitespace_marks_spaces_and_tabs() {
        assert_eq!(visualize_whitespace("a  b\tc"), "a··b→c");
    }

    #[gpui::test]
    fn alignment_changes_with_insertions_keep_pairs_and_source_numbers(
        cx: &mut gpui::TestAppContext,
    ) {
        // Reproduce the Go constant block: 47 realigned constants, with three
        // new definitions inserted at new lines 665..667 after 14 old entries.
        let prefix = (1..=650)
            .map(|i| format!("// context {i}\n"))
            .collect::<String>();
        let mut old = prefix.clone();
        let mut new = prefix;
        for i in 0..47 {
            old.push_str(&format!("\tMLangItem{i:<2} = \"item_{i}\"\n"));
            if i == 14 {
                for name in ["Layout", "VerticalSpacing", "HorizontalSpacing"] {
                    new.push_str(&format!("\tMLangContainer{name} = \"container_{name}\"\n"));
                }
            }
            new.push_str(&format!("\tMLangItem{i:<2}  = \"item_{i}\"\n"));
        }
        let (card, window) = cx.add_window_view(|_, cx| DiffCard::new(cx, "go", old, new));
        window.run_until_parked();
        card.update(window, |card, cx| {
            assert_eq!(card.whitespace_changed_pairs(), 47);
            assert_eq!(card.stats(), (50, 47));
            let rows = unified_rows(&card.lines);
            assert_eq!(rows.len(), 700);
            let added: Vec<_> = rows
                .iter()
                .filter_map(|row| match row {
                    Row::Line(i) if card.lines[*i].kind == DiffLineKind::Added => {
                        card.lines[*i].new_number
                    }
                    _ => None,
                })
                .collect();
            assert_eq!(added, vec![665, 666, 667]);
            assert!(rows.iter().any(|row| match *row {
                Row::Whitespace(old, new) =>
                    card.lines[old].old_number == Some(665)
                        && card.lines[new].new_number == Some(668),
                _ => false,
            }));
            let split = split_rows(rows, &card.lines);
            assert_eq!(split.len(), 700);
            assert_eq!(
                split
                    .iter()
                    .filter(|row| matches!(row, Row::Pair(None, Some(_))))
                    .count(),
                3
            );
            card.set_hide_whitespace(true, cx);
        });
        window.run_until_parked();
        card.update(window, |card, cx| {
            assert!(card.hunks().iter().any(
                |row| matches!(row, Row::Hunk { whitespace_count, .. } if *whitespace_count > 0)
            ));
            card.expand_all(cx);
            assert_eq!(card.hunks().len(), 700);
        });
    }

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
