    use super::*;

    #[test]
    fn template_reference_colors_preserve_syntax_utf8_and_ime_underlines() {
        let source = "\"中文{{chat_id}}{{missing}}后缀\"";
        let resolver: TextReferenceResolver = Rc::new(|expression| {
            if expression == "{{chat_id}}" {
                Ok("chat-123".into())
            } else {
                Err("未定义变量".into())
            }
        });
        let refs = references(source, &resolver);
        for theme in [ThemePreset::Moonstone, ThemePreset::DarkObsidian] {
            let original = TextRun {
                len: source.len(),
                color: gpui::rgb_to_hsla(rgb(0xaabbcc)),
                underline: Some(UnderlineStyle {
                    thickness: px(1.),
                    ..Default::default()
                }),
                ..Default::default()
            };
            let runs = reference_runs(vec![original.clone()], 0, &refs, theme);
            assert_eq!(runs.iter().map(|run| run.len).sum::<usize>(), source.len());
            assert_eq!(runs.len(), 4);
            assert_eq!(runs[0].len, "\"中文".len());
            assert_eq!(runs[0].color, original.color);
            assert_eq!(runs[3].color, original.color);
            for (run, warning) in [(&runs[1], false), (&runs[2], true)] {
                let (foreground, background) = reference_colors(theme, warning);
                assert_eq!(run.color, gpui::rgb_to_hsla(rgb(foreground)));
                assert_eq!(
                    run.background_color,
                    Some(gpui::rgb_to_hsla(rgb(background)))
                );
                assert!(run.underline.is_some());
            }
        }
    }

    #[cfg(feature = "markdown")]
    #[gpui::test]
    fn read_only_preview_links_activate_on_click_but_not_selection(cx: &mut gpui::TestAppContext) {
        let (editor, window) = cx.add_window_view(|_, cx| {
            let mut editor = CodeCard::new(cx, "text", "")
                .rich_text("前 [src/main.rs (line 42)](src/main.rs#L42) 后")
                .read_only(true);
            editor.set_preview_links(true, cx);
            editor
        });
        let events = Rc::new(std::cell::RefCell::new(Vec::new()));
        let received = events.clone();
        let _observer = window.new(|cx: &mut Context<()>| {
            cx.subscribe(&editor, move |_, _, event: &CodeCardEvent, _| {
                if let CodeCardEvent::LinkActivated(url) = event {
                    received.borrow_mut().push(url.clone());
                }
            })
            .detach();
        });
        window.run_until_parked();
        let at = |offset: usize, window: &mut gpui::VisualTestContext| {
            editor.read_with(window, |editor, _| {
                let (start, line, bounds) = editor
                    .last_lines
                    .iter()
                    .find(|(start, line, _)| offset >= *start && offset <= *start + line.len())
                    .unwrap();
                point(
                    bounds.left() + line.x_for_index(offset - start),
                    bounds.center().y,
                )
            })
        };
        let offset = editor.read_with(window, |editor, _| editor.content.find("src/").unwrap());
        let from = at(offset + 1, window);
        let to = at(offset + 5, window);
        window.simulate_click(from, Default::default());
        assert_eq!(events.borrow().as_slice(), &["src/main.rs#L42"]);
        window.simulate_mouse_down(from, MouseButton::Left, Default::default());
        window.simulate_mouse_move(to, MouseButton::Left, Default::default());
        window.simulate_mouse_up(to, MouseButton::Left, Default::default());
        assert_eq!(events.borrow().len(), 1);
        let icon = editor.read_with(window, |editor, _| {
            // The reserved icon spaces live outside the link mark.
            let rich = editor.rich.as_ref().unwrap();
            let (range, url) = rich.file_links().next().unwrap();
            assert_eq!(file_link_icon(url), super::super::Icon::Rust);
            assert_eq!(
                rich.copy_text(0..editor.content().len()),
                "前 src/main.rs (line 42) 后"
            );
            let (start, line, bounds) = &editor.last_lines[0];
            link_icon_bounds(
                line,
                range.start - start,
                rich.icon_slot(range.start),
                bounds.origin,
                bounds.size.height,
            )
            .unwrap()
            .center()
        });
        window.simulate_click(icon, Default::default());
        assert_eq!(events.borrow().as_slice(), &["src/main.rs#L42"; 2]);
    }

    #[cfg(feature = "markdown")]
    #[gpui::test]
    fn web_link_icons_reserve_slot_invoke_resolver_and_activate_on_click(
        cx: &mut gpui::TestAppContext,
    ) {
        let called = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let called_flag = called.clone();
        crate::components::set_web_link_icon_resolver(std::sync::Arc::new(move |url, _, _| {
            if url == "https://news.sina.com.cn" {
                called_flag.store(true, std::sync::atomic::Ordering::SeqCst);
            }
            None
        }));
        let (editor, window) = cx.add_window_view(|_, cx| {
            let mut editor = CodeCard::new(cx, "text", "")
                .web_link_icons(true)
                .rich_text("来源：[新浪](https://news.sina.com.cn)")
                .read_only(true);
            editor.set_preview_links(true, cx);
            editor
        });
        let events = Rc::new(std::cell::RefCell::new(Vec::new()));
        let received = events.clone();
        let _observer = window.new(|cx: &mut Context<()>| {
            cx.subscribe(&editor, move |_, _, event: &CodeCardEvent, _| {
                if let CodeCardEvent::LinkActivated(url) = event {
                    received.borrow_mut().push(url.clone());
                }
            })
            .detach();
        });
        window.run_until_parked();
        assert!(called.load(std::sync::atomic::Ordering::SeqCst));
        let icon = editor.read_with(window, |editor, _| {
            let rich = editor.rich.as_ref().unwrap();
            let (range, _) = rich.web_links().next().unwrap();
            assert_eq!(rich.copy_text(0..editor.content().len()), "来源：新浪");
            let (start, line, bounds) = &editor.last_lines[0];
            let icon_bounds = web_link_icon_bounds(
                line,
                range.start - start,
                rich.icon_slot(range.start),
                bounds.origin,
                bounds.size.height,
            )
            .unwrap();
            assert!(
                icon_bounds.size.width >= px(12.) && icon_bounds.size.width <= px(15.),
                "expected crisp body-height web icon, got {:?}",
                icon_bounds.size.width
            );
            icon_bounds.center()
        });
        window.simulate_click(icon, Default::default());
        assert_eq!(events.borrow().as_slice(), &["https://news.sina.com.cn"]);
    }

    #[gpui::test]
    fn read_only_code_card_hugs_content_instead_of_editor_minimum(cx: &mut gpui::TestAppContext) {
        struct Host(Entity<CodeCard>);
        impl Render for Host {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                div().w(px(600.)).flex().flex_col().child(self.0.clone())
            }
        }
        // Body height = 13px top/bottom padding + one 21px row per source line.
        let one_line = px(26.) + px(LINE_HEIGHT);
        let body_height = |lines: usize| one_line + px(LINE_HEIGHT * (lines as f32 - 1.));
        for (content, lines, read_only) in [
            ("6a57e7e..2d6a26f  main -> main", 1, true),
            ("a\nb\nc\nd", 4, true),
            ("6a57e7e..2d6a26f  main -> main", 1, false),
        ] {
            let editor = cx.new(|cx| {
                let card = CodeCard::new(cx, "text", content).show_header(false);
                if read_only {
                    card.read_only(true)
                } else {
                    card
                }
            });
            let (_, window) = cx.add_window_view(|_, _| Host(editor));
            window.run_until_parked();
            let body = window
                .debug_bounds("code-card-source")
                .expect("code card body bounds")
                .size
                .height;
            // Editable cards keep the 89px editor minimum; previews hug content.
            let expected = if read_only {
                body_height(lines)
            } else {
                px(89.).max(body_height(lines))
            };
            assert!(
                (body - expected).abs() < px(0.5),
                "read_only={read_only} lines={lines}: body height {body:?}, expected {expected:?}"
            );
        }
    }

    #[gpui::test]
    fn template_references_resolve_refresh_and_preserve_editing_and_copy(
        cx: &mut gpui::TestAppContext,
    ) {
        cx.update(bind_code_card_keys);
        struct Viewer(Entity<CodeCard>);
        impl Render for Viewer {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                div().w(px(500.)).h(px(180.)).child(self.0.clone())
            }
        }
        let source = "{\n  \"中文\": \"{{chat_id}}\",\n  \"other\": \"{{missing}}\"\n}";
        let selector: &'static str = Box::leak(
            format!("code-reference-{}", source.find("{{chat_id}}").unwrap()).into_boxed_str(),
        );
        for viewport in [false, true] {
            let editor = cx.new(|cx| {
                let mut editor = CodeCard::new(cx, "json", source).show_header(false);
                if viewport {
                    editor = editor.read_only(true).viewport();
                }
                editor.set_reference_resolver(
                    Some(Rc::new(|expression| match expression {
                        "{{chat_id}}" => Ok("chat-123".into()),
                        _ => Err("未定义变量".into()),
                    })),
                    cx,
                );
                editor
            });
            let (_, window) = cx.add_window_view(|_, _| Viewer(editor.clone()));
            let reference = window.debug_bounds(selector).unwrap();
            editor.update(window, |editor, _| {
                let refs = editor.resolved_references();
                assert_eq!(refs[0].value, Ok("chat-123".into()));
                assert!(refs[1].value.is_err());
                let (start, line, bounds) = editor
                    .last_lines
                    .iter()
                    .find(|(start, line, _)| {
                        refs[0].range.start >= *start && refs[0].range.end <= *start + line.len()
                    })
                    .unwrap();
                assert!(
                    (reference.left()
                        - (bounds.left() + line.x_for_index(refs[0].range.start - start)))
                    .abs()
                        < px(1.),
                    "reference hover bounds follow the source glyphs"
                );
            });
            window.simulate_click(reference.center(), gpui::Modifiers::default());
            window.simulate_keystrokes("ctrl-a ctrl-c");
            assert_eq!(
                window.read_from_clipboard().unwrap().text().unwrap(),
                source
            );
            if !viewport {
                window.simulate_input("改");
                editor.read_with(window, |editor, _| assert_eq!(editor.content(), "改"));
                window.simulate_keystrokes("ctrl-z");
            }
            editor.update(window, |editor, cx| {
                editor.set_reference_resolver(Some(Rc::new(|_| Ok("chat-456".into()))), cx);
            });
            window.run_until_parked();
            editor.update(window, |editor, cx| {
                assert_eq!(editor.content(), source);
                assert_eq!(editor.resolved_references()[0].value, Ok("chat-456".into()));
                editor.set_content("前缀 {{unfinished", cx);
            });
            window.run_until_parked();
            editor.update(window, |editor, cx| {
                assert!(editor.resolved_references()[0].value.is_err());
                editor.set_reference_resolver(None, cx);
                assert!(editor.resolved_references().is_empty());
            });
        }
    }

    #[gpui::test]
    fn shared_prose_editor_keeps_geometry_for_each_window(cx: &mut gpui::TestAppContext) {
        struct View {
            editor: Entity<CodeCard>,
            width: f32,
        }
        impl Render for View {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                div()
                    .w(px(self.width))
                    .h(px(250.))
                    .child(self.editor.clone())
            }
        }
        let (view, window) = cx.add_window_view(|_, cx| View {
            editor: cx.new(|cx| {
                CodeCard::new(cx, "text", "长段落 shared content ".repeat(50)).prose(true)
            }),
            width: 420.,
        });
        let editor = view.read_with(window, |view, _| view.editor.clone());
        let shared = editor.clone();
        let other = window.update(|_, cx| {
            cx.open_window(gpui::WindowOptions::default(), |_, cx| {
                cx.new(|_| View {
                    editor: shared,
                    width: 220.,
                })
            })
            .unwrap()
        });
        window.run_until_parked();
        for _ in 0..3 {
            editor.update(window, |_, cx| cx.notify());
            window.run_until_parked();
        }
        editor.read_with(window, |editor, _| {
            assert_eq!(editor.window_layouts.len(), 1);
            let other_width = editor.window_layouts.values().next().unwrap().wrap_width;
            assert!(other_width > px(0.));
            assert_ne!(editor.wrap_width, other_width);
            assert_eq!(editor.content(), "长段落 shared content ".repeat(50));
        });
        other
            .update(window, |_, window, _| window.remove_window())
            .unwrap();
    }

    #[gpui::test]
    fn clipboard_shortcuts_support_cmd_and_ctrl(cx: &mut gpui::TestAppContext) {
        cx.update(bind_code_card_keys);
        let source = "curl https://example.test \\\r\n  --data '中文'";
        let normalized = source.replace("\r\n", "\n");
        for modifier in ["cmd", "ctrl"] {
            let (editor, window) =
                cx.add_window_view(|_, cx| CodeCard::new(cx, "bash", "original"));
            window.update(|window, cx| {
                cx.write_to_clipboard(gpui::ClipboardItem::new_string(source.into()));
                window.focus(&editor.read(cx).focus_handle(cx), cx);
            });
            window.simulate_keystrokes(&format!("{modifier}-a {modifier}-v"));
            editor.update(window, |editor, _| assert_eq!(editor.content(), normalized));
            window.simulate_keystrokes(&format!("{modifier}-z"));
            editor.update(window, |editor, _| assert_eq!(editor.content(), "original"));
            window.simulate_keystrokes(&format!("{modifier}-shift-z"));
            editor.update(window, |editor, _| assert_eq!(editor.content(), normalized));
            window.update(|_, cx| {
                cx.write_to_clipboard(gpui::ClipboardItem::new_string("sentinel".into()));
            });
            window.simulate_keystrokes(&format!("{modifier}-a {modifier}-c"));
            assert_eq!(
                window.read_from_clipboard().unwrap().text().unwrap(),
                normalized
            );
            window.simulate_keystrokes(&format!("{modifier}-x"));
            editor.update(window, |editor, _| assert_eq!(editor.content(), ""));
            assert_eq!(
                window.read_from_clipboard().unwrap().text().unwrap(),
                normalized
            );
            window.simulate_keystrokes(&format!("{modifier}-v"));
            editor.update(window, |editor, _| assert_eq!(editor.content(), normalized));
        }
    }

    #[gpui::test]
    fn double_click_selects_and_copies_words_in_editable_and_readonly_cards(
        cx: &mut gpui::TestAppContext,
    ) {
        cx.update(bind_code_card_keys);
        let source =
            "{\n  \"chat_id_list\": [\"chat_example_001\"],\n  \"label\": \"中文 👨‍👩‍👧‍👦\"\n}\n\n";
        for (readonly, viewport) in [(false, false), (true, false), (true, true)] {
            let (editor, window) = cx.add_window_view(|_, cx| {
                let editor = CodeCard::new(cx, "json", source).read_only(readonly);
                if viewport { editor.viewport() } else { editor }
            });
            let position_at = |offset, window: &mut gpui::VisualTestContext| {
                editor.update(window, |editor, _| {
                    let (start, line, bounds) = editor
                        .last_lines
                        .iter()
                        .find(|(start, line, _)| *start <= offset && offset <= start + line.len())
                        .unwrap();
                    point(
                        bounds.left() + line.x_for_index(offset - start),
                        bounds.center().y,
                    )
                })
            };
            for (offset, expected) in [
                (source.find("chat_id_list").unwrap() + 4, "chat_id_list"),
                (
                    source.find("chat_example_001").unwrap() + 6,
                    "chat_example_001",
                ),
                (source.find("中文").unwrap(), "中"),
                (source.find("👨").unwrap(), "👨‍👩‍👧‍👦"),
                (source.find('"').unwrap(), "\""),
                (3, "  "),
                (1, "{"), // Clicking at a line's end must not select the newline.
                (source.len(), ""),
            ] {
                let position = position_at(offset, window);
                window.simulate_event(MouseDownEvent {
                    position,
                    button: MouseButton::Left,
                    click_count: 2,
                    ..Default::default()
                });
                // Small pointer motion before release must preserve the whole word.
                window.simulate_mouse_move(position, MouseButton::Left, gpui::Modifiers::default());
                window.simulate_mouse_up(position, MouseButton::Left, gpui::Modifiers::default());
                editor.update(window, |editor, _| {
                    assert_eq!(&editor.content[editor.selected_range.clone()], expected);
                    assert!(!editor.selection_reversed);
                    assert_eq!(editor.content(), source);
                    assert!(editor.history.is_empty());
                });
                if !expected.is_empty() {
                    window.simulate_keystrokes("cmd-c");
                    assert_eq!(
                        window.read_from_clipboard().unwrap().text().unwrap(),
                        expected
                    );
                }
            }

            let offset = source.find("chat_id_list").unwrap();
            let from = position_at(offset + 1, window);
            let to = position_at(offset + 5, window);
            window.simulate_mouse_down(from, MouseButton::Left, gpui::Modifiers::default());
            window.simulate_mouse_move(to, MouseButton::Left, gpui::Modifiers::default());
            window.simulate_mouse_up(to, MouseButton::Left, gpui::Modifiers::default());
            editor.update(window, |editor, _| {
                assert_eq!(editor.selected_range, offset + 1..offset + 5);
            });
            let to = position_at(offset + 7, window);
            window.simulate_click(
                to,
                gpui::Modifiers {
                    shift: true,
                    ..Default::default()
                },
            );
            editor.update(window, |editor, _| {
                assert_eq!(editor.selected_range, offset + 1..offset + 7);
            });
        }
    }

    #[gpui::test]
    fn template_completion_in_json_preserves_suffix_and_undo(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| bind_code_card_keys(cx));
        let (editor, window) = cx.add_window_view(|_, cx| {
            let mut editor = CodeCard::new(cx, "json", r#"{"token":"{{to}}"}"#);
            editor.set_completions(vec![TextCompletion::new("token", "环境变量")], cx);
            editor
        });
        window.update(|window, cx| {
            editor.update(cx, |editor, cx| {
                editor.move_to(r#"{"token":"{{to"#.len(), cx);
                window.focus(&editor.focus_handle, cx);
            });
        });
        assert!(window.debug_bounds("template-completion-menu").is_some());
        window.simulate_keystrokes("enter");
        editor.update(window, |editor, _| {
            assert_eq!(editor.content(), r#"{"token":"{{token}}"}"#)
        });
        window.simulate_keystrokes("cmd-z");
        editor.update(window, |editor, _| {
            assert_eq!(editor.content(), r#"{"token":"{{to}}"}"#)
        });
        window.simulate_keystrokes("escape");
        assert!(window.debug_bounds("template-completion-menu").is_none());
    }

    #[gpui::test]
    fn viewport_search_reveals_distant_unicode_matches_without_changing_selection(
        cx: &mut gpui::TestAppContext,
    ) {
        let content = format!(
            "let visible = Rust 关键词\n{}{}关键词 RUST",
            "plain\n".repeat(500),
            "x".repeat(300)
        );
        let (editor, window) = cx.add_window_view(|_, cx| {
            CodeCard::new(cx, "text", content.clone())
                .read_only(true)
                .viewport()
        });
        window.simulate_resize(gpui::size(px(640.), px(400.)));
        editor.update(window, |editor, cx| {
            editor.set_search_query("关键词", cx);
            assert!(editor.reveal_search_match(0, cx));
        });
        window.run_until_parked();
        editor.read_with(window, |editor, _| {
            assert_eq!(editor.scroll.offset().x, px(0.));
        });
        editor.update(window, |editor, cx| {
            editor.set_search_query("关键词", cx);
            assert_eq!(editor.search_match_count(), 2);
            assert!(editor.reveal_search_match(1, cx));
            assert!(!editor.reveal_search_match(2, cx));
        });
        window.run_until_parked();
        editor.update(window, |editor, cx| {
            assert!(editor.viewport_scroll.0.borrow().base_handle.offset().y < px(-1000.));
            assert!(editor.scroll.offset().x < px(-1000.));
            assert_eq!(editor.selected_range, content.len()..content.len());
            assert_eq!(editor.content(), content);
            editor.set_search_query("rust", cx);
            assert_eq!(editor.search_match_count(), 2);
            assert!(editor.active_search_match.is_none());
            editor.set_content("RUST 新响应", cx);
            assert_eq!(editor.search_match_count(), 1);
            editor.set_search_query("", cx);
            assert_eq!(editor.search_match_count(), 0);
        });
    }
    #[test]
    fn html_highlights_multiline_markup_raw_text_and_preserves_unicode() {
        let source = "<!-- 注释\n中文 -->\n<DIV data-name=\"多行\n属性 >\">雾 &amp; 夜</DIV><style>p { color: #fff; margin: 12px; }</style><script>const text = '<div>'; // 中文\n</script>";
        let ranges = tokens(source, "HTML");
        assert!(
            ranges
                .iter()
                .any(|(r, k)| *k == TokenKind::Comment && source[r.clone()].contains("注释\n中文"))
        );
        assert!(
            ranges
                .iter()
                .any(|(r, k)| *k == TokenKind::String && &source[r.clone()] == "\"多行\n属性 >\"")
        );
        assert!(
            ranges
                .iter()
                .any(|(r, k)| *k == TokenKind::Key && &source[r.clone()] == "data-name")
        );
        assert!(
            ranges
                .iter()
                .any(|(r, k)| *k == TokenKind::Key && &source[r.clone()] == "color")
        );
        assert!(
            ranges
                .iter()
                .any(|(r, k)| *k == TokenKind::Key && &source[r.clone()] == "const")
        );
        assert!(
            ranges
                .iter()
                .any(|(r, k)| *k == TokenKind::String && &source[r.clone()] == "'<div>'")
        );
        let mut end = 0;
        for (r, _) in ranges {
            assert_eq!(r.start, end);
            assert!(source.is_char_boundary(r.end));
            end = r.end;
        }
        assert_eq!(end, source.len());
        for source in [
            "<div title=\"未完成",
            "<!-- 未完成",
            "<style>p { color: red",
            "中文 &amp; <",
            "<script>let a = '</scripture>'; </script>",
        ] {
            let mut end = 0;
            for (r, _) in tokens(source, "html") {
                assert_eq!(r.start, end);
                assert!(r.end > r.start && source.is_char_boundary(r.end));
                end = r.end;
            }
            assert_eq!(end, source.len());
        }
    }

    #[gpui::test]
    fn json_folding_clicks_preserve_source_copy_and_reveal_search_hits(
        cx: &mut gpui::TestAppContext,
    ) {
        cx.update(bind_code_card_keys);
        struct Viewer(Entity<CodeCard>);
        impl Render for Viewer {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                div().w(px(500.)).h(px(300.)).child(self.0.clone())
            }
        }
        let source = r#"{
  "items": [
    {
      "name": "needle 中文"
    },
    {
      "id": 2
    }
  ],
  "count": 2
}"#
        .to_owned();
        let editor = cx.new(|cx| {
            CodeCard::new(cx, "json", source.clone())
                .read_only(true)
                .show_header(false)
                .viewport()
                .json_folding(true)
        });
        let (_, window) = cx.add_window_view(|_, _| Viewer(editor.clone()));
        let item = window.debug_bounds("json-fold-3").unwrap();
        window.simulate_click(item.center(), gpui::Modifiers::default());
        editor.update(window, |editor, _| {
            assert!(editor.collapsed_json.contains(&2));
            assert_eq!(
                editor.viewport_cache.as_ref().unwrap().visible,
                vec![0, 1, 2, 5, 6, 7, 8, 9, 10]
            );
            assert_eq!(editor.content(), source);
        });
        let items = window.debug_bounds("json-fold-2").unwrap();
        window.simulate_click(items.center(), gpui::Modifiers::default());
        editor.update(window, |editor, _| {
            assert_eq!(
                editor.viewport_cache.as_ref().unwrap().visible,
                vec![0, 1, 9, 10]
            )
        });
        window.update(|window, cx| {
            let focus = editor.read(cx).focus_handle.clone();
            window.focus(&focus, cx);
        });
        window.simulate_keystrokes("cmd-a cmd-c");
        assert_eq!(
            window.read_from_clipboard().unwrap().text().unwrap(),
            source
        );
        editor.update(window, |editor, cx| {
            editor.set_search_query("needle", cx);
            assert_eq!(editor.search_match_count(), 1);
            assert!(editor.reveal_search_match(0, cx));
            assert!(editor.collapsed_json.is_empty());
        });
        editor.update(window, |editor, _| {
            assert_eq!(editor.viewport_cache.as_ref().unwrap().visible.len(), 11)
        });
        let item = window.debug_bounds("json-fold-3").unwrap();
        window.simulate_click(item.center(), gpui::Modifiers::default());
        editor.update(window, |editor, cx| editor.set_json_folding(false, cx));
        assert!(window.debug_bounds("json-fold-3").is_none());
        editor.update(window, |editor, cx| {
            assert_eq!(editor.viewport_cache.as_ref().unwrap().visible.len(), 11);
            editor.set_json_folding(true, cx);
        });
        editor.update(window, |editor, cx| {
            assert_eq!(editor.viewport_cache.as_ref().unwrap().visible.len(), 9);
            editor.set_content(
                "{\n  \"new\": []\n}"
                    .replace("\\n", "\n")
                    .replace("\\\"", "\""),
                cx,
            );
        });
        editor.update(window, |editor, _| {
            assert!(editor.collapsed_json.is_empty());
            assert_eq!(editor.viewport_cache.as_ref().unwrap().visible.len(), 3);
        });
    }

    #[gpui::test]
    fn json_folding_copy_expands_collapsed_block(cx: &mut gpui::TestAppContext) {
        cx.update(bind_code_card_keys);
        struct Viewer(Entity<CodeCard>);
        impl Render for Viewer {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                div().w(px(640.)).h(px(320.)).child(self.0.clone())
            }
        }
        let source =
            "{\n  \"rule\": {\n    \"id\": 1,\n    \"name\": \"alpha\"\n  },\n  \"ok\": true\n}";
        let editor = cx.new(|cx| {
            CodeCard::new(cx, "json", source)
                .read_only(true)
                .show_header(false)
                .viewport()
                .json_folding(true)
        });
        let (_, window) = cx.add_window_view(|_, _| Viewer(editor.clone()));
        let fold = window.debug_bounds("json-fold-2").unwrap();
        window.simulate_click(fold.center(), gpui::Modifiers::default());
        window.update(|window, cx| {
            let focus = editor.read(cx).focus_handle.clone();
            window.focus(&focus, cx);
        });
        // Selecting a collapsed line through its opening `{` copies the entire folded block.
        editor.update(window, |editor, cx| {
            let ranges = &editor.viewport_cache.as_ref().unwrap().ranges;
            let key_start = source.find("\"rule\"").unwrap();
            editor.selected_range = key_start..ranges[1].end;
            cx.notify();
        });
        window.simulate_keystrokes("cmd-c");
        assert_eq!(
            window.read_from_clipboard().unwrap().text().unwrap(),
            "\"rule\": {\n    \"id\": 1,\n    \"name\": \"alpha\"\n  },"
        );
        // Selecting only `"rule"` without the `{` still copies just `"rule"`.
        editor.update(window, |editor, cx| {
            let key_start = source.find("\"rule\"").unwrap();
            editor.selected_range = key_start..key_start + "\"rule\"".len();
            cx.notify();
        });
        window.simulate_keystrokes("cmd-c");
        assert_eq!(
            window.read_from_clipboard().unwrap().text().unwrap(),
            "\"rule\""
        );
    }

    #[gpui::test]
    fn readonly_viewport_renders_tabs_without_changing_source_offsets(
        cx: &mut gpui::TestAppContext,
    ) {
        let source = "\t \t中文\n        中文";
        let (editor, window) =
            cx.add_window_view(|_, cx| CodeCard::new(cx, "go", source).read_only(true).viewport());
        editor.read_with(window, |editor, _| {
            let cache = editor.viewport_cache.as_ref().unwrap();
            let tabs = &cache.lines[&0];
            let spaces = &cache.lines[&1];
            assert!(tabs.x_for_index(1) > tabs.x_for_index(0));
            assert_eq!(tabs.x_for_index(3), spaces.x_for_index(8));
            assert_eq!(tabs.closest_index_for_x(tabs.x_for_index(3)), 3);
            assert_eq!(tabs.len(), "\t \t中文".len());
            assert_eq!(editor.content(), source);
        });
    }

    #[gpui::test]
    fn large_readonly_viewport_shapes_visible_rows_and_scrolls(cx: &mut gpui::TestAppContext) {
        // Four/five digit line numbers need their own width rather than wrapping
        // inside the fixed gutter used by short editable snippets.
        assert_eq!(viewport_gutter_width(6749), px(52.));
        assert_eq!(viewport_gutter_width(20_001), px(60.));
        struct Viewer(Entity<CodeCard>);
        impl Render for Viewer {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                div().w(px(400.)).h(px(160.)).child(self.0.clone())
            }
        }
        let source = (0..20_000)
            .map(|i| format!("<div class=\"row\" data-index=\"{i}\">中文 &amp; content</div>\n"))
            .collect::<String>();
        let started = std::time::Instant::now();
        let mut editor = None;
        let (_, window) = cx.add_window_view(|_, cx| {
            let input = cx.new(|cx| {
                CodeCard::new(cx, "html", source)
                    .read_only(true)
                    .show_header(false)
                    .viewport()
            });
            editor = Some(input.clone());
            Viewer(input)
        });
        let editor = editor.unwrap();
        editor.update(window, |input, _| {
            let cache = input.viewport_cache.as_ref().unwrap();
            assert_eq!(cache.ranges.len(), 20_001);
            assert!(cache.lines.len() < 40, "shaped {} rows", cache.lines.len());
            assert!(input.line_cache.is_none());
            eprintln!(
                "1.2 MiB HTML first layout: {:?}, {} shaped rows",
                started.elapsed(),
                cache.lines.len()
            );
        });
        let bounds = editor.update(window, |input, _| {
            input.viewport_scroll.0.borrow().base_handle.bounds()
        });
        window.simulate_event(gpui::ScrollWheelEvent {
            position: bounds.center(),
            delta: gpui::ScrollDelta::Pixels(point(px(0.), px(-300.))),
            ..Default::default()
        });
        window.run_until_parked();
        editor.update(window, |input, cx| {
            assert!(input.viewport_scroll.0.borrow().base_handle.offset().y < px(0.));
            assert!(input.last_lines.iter().any(|(start, _, _)| *start > 0));
            let revision = input.layout_revision;
            let content = input.content.clone();
            input.set_content(content, cx);
            input.set_language("html", cx);
            assert_eq!(input.layout_revision, revision);
            assert!(input.history.is_empty());
            assert!(input.viewport_cache.as_ref().unwrap().lines.len() < 80);
        });
        let before_y = editor.read_with(window, |input, _| {
            input.viewport_scroll.0.borrow().base_handle.offset().y
        });
        window.simulate_event(gpui::ScrollWheelEvent {
            position: bounds.center(),
            delta: gpui::ScrollDelta::Pixels(point(px(-150.), px(-80.))),
            modifiers: gpui::Modifiers {
                shift: true,
                ..Default::default()
            },
            ..Default::default()
        });
        window.run_until_parked();
        editor.update(window, |input, _| {
            assert!(input.scroll.offset().x < px(0.));
            assert_eq!(
                input.viewport_scroll.0.borrow().base_handle.offset().y,
                before_y
            );
        });
        let selection = editor.read_with(window, |editor, _| editor.selected_range.clone());
        editor.update(window, |editor, cx| editor.reveal_line(10_000, cx));
        window.run_until_parked();
        editor.read_with(window, |editor, _| {
            assert!(editor.viewport_scroll.0.borrow().base_handle.offset().y < px(-10_000.));
            assert_eq!(editor.selected_range, selection);
        });
        editor.update(window, |editor, cx| {
            editor.set_selected_lines(Some((10, 25)), cx);
        });
        editor.read_with(window, |editor, _| {
            assert_eq!(editor.selected_lines(), Some((10, 25)));
            assert_eq!(editor.selected_line(), Some(10));
            assert!(!editor.is_line_selected(9));
            assert!(editor.is_line_selected(10));
            assert!(editor.is_line_selected(18));
            assert!(editor.is_line_selected(25));
            assert!(!editor.is_line_selected(26));
        });
        editor.update(window, |editor, cx| {
            editor.reveal_line_range(120, 135, cx);
            assert!(editor.pending_reveal.is_some());
        });
        window.run_until_parked();
        editor.read_with(window, |editor, _| {
            assert!(editor.pending_reveal.is_none());
            let y = editor.viewport_scroll.0.borrow().base_handle.offset().y;
            assert!(
                y < px(-1_000.) && y > px(-5_000.),
                "unexpected scroll offset: {y:?}"
            );
        });
    }

    #[gpui::test]
    fn viewport_wheel_at_vertical_edges_reaches_parent_scroll(cx: &mut gpui::TestAppContext) {
        struct Nested {
            editor: Entity<CodeCard>,
            scroll: ScrollHandle,
        }
        impl Render for Nested {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                div()
                    .id("outer-scroll")
                    .h(px(300.))
                    .w(px(400.))
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .child(div().h(px(500.)).flex_shrink_0())
                            .child(div().h(px(180.)).flex_shrink_0().child(self.editor.clone()))
                            .child(div().h(px(500.)).flex_shrink_0()),
                    )
            }
        }
        let (host, window) = cx.add_window_view(|_, cx| Nested {
            editor: cx.new(|cx| {
                CodeCard::new(cx, "javascript", "const value = 1;\n".repeat(9))
                    .show_header(false)
                    .read_only(true)
                    .viewport()
            }),
            scroll: ScrollHandle::new(),
        });
        host.update(window, |host, cx| {
            host.scroll.set_offset(point(px(0.), px(-450.)));
            cx.notify();
        });
        window.run_until_parked();
        let editor = host.read_with(window, |host, _| host.editor.clone());
        let initial = host.read_with(window, |host, _| host.scroll.offset().y);
        let viewport = editor.read_with(window, |editor, _| {
            editor.viewport_scroll.0.borrow().base_handle.bounds()
        });
        for _ in 0..3 {
            window.simulate_event(gpui::ScrollWheelEvent {
                position: viewport.center(),
                delta: gpui::ScrollDelta::Pixels(point(px(0.), px(-120.))),
                ..Default::default()
            });
            window.run_until_parked();
        }
        assert!(
            host.read_with(window, |host, _| host.scroll.offset().y) < initial - px(10.),
            "an exhausted code viewport must not trap the parent scroll"
        );
    }

    #[gpui::test]
    fn short_json_long_line_scrolls_with_shift_wheel_and_draggable_bar(
        cx: &mut gpui::TestAppContext,
    ) {
        struct Preview(Entity<CodeCard>);
        impl Render for Preview {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                div().w(px(320.)).h(px(200.)).child(self.0.clone())
            }
        }
        let (preview, window) = cx.add_window_view(|_, cx| {
            Preview(cx.new(|cx| {
                CodeCard::new(
                    cx,
                    "json",
                    format!(
                        "{{\n  \"message\": \"{}TAIL\"\n}}",
                        "long error message ".repeat(80)
                    ),
                )
                .read_only(true)
                .show_header(false)
                .viewport()
            }))
        });
        let editor = preview.read_with(window, |preview, _| preview.0.clone());
        let rail = window
            .debug_bounds("code-card-horizontal-scrollbar")
            .unwrap();
        let viewport = editor.read_with(window, |editor, _| {
            editor.viewport_scroll.0.borrow().base_handle.bounds()
        });
        window.simulate_event(gpui::ScrollWheelEvent {
            position: viewport.center(),
            delta: gpui::ScrollDelta::Pixels(point(px(0.), px(-120.))),
            modifiers: gpui::Modifiers {
                shift: true,
                ..Default::default()
            },
            ..Default::default()
        });
        window.run_until_parked();
        editor.read_with(window, |editor, _| {
            assert!(editor.scroll.offset().x < px(0.))
        });
        for (start, end, right) in [
            (rail.left() + px(3.), rail.right() + px(100.), true),
            (rail.right() - px(3.), rail.left() - px(100.), false),
        ] {
            window.simulate_mouse_move(point(start, rail.center().y), None, Default::default());
            window.simulate_event(MouseDownEvent {
                position: point(start, rail.center().y),
                button: MouseButton::Left,
                click_count: 1,
                ..Default::default()
            });
            let target = point(end, rail.center().y + px(50.));
            window.simulate_event(MouseMoveEvent {
                position: target,
                pressed_button: Some(MouseButton::Left),
                ..Default::default()
            });
            window.simulate_event(MouseUpEvent {
                position: target,
                button: MouseButton::Left,
                click_count: 1,
                ..Default::default()
            });
            editor.read_with(window, |editor, _| {
                assert!(editor.scrollbar_drag.get().is_none());
                if right {
                    assert!(editor.scroll.offset().x < px(-1000.));
                } else {
                    assert_eq!(editor.scroll.offset().x, px(0.));
                }
            });
        }
    }

    #[gpui::test]
    fn viewport_vertical_scrollbar_drags_to_both_ends_without_selecting_text(
        cx: &mut gpui::TestAppContext,
    ) {
        struct Preview(Entity<CodeCard>);
        impl Render for Preview {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                div().w(px(480.)).h(px(240.)).child(self.0.clone())
            }
        }
        let (preview, window) = cx.add_window_view(|_, cx| {
            Preview(cx.new(|cx| {
                CodeCard::new(
                    cx,
                    "rust",
                    (0..1000)
                        .map(|i| format!("let value_{i} = {i};\n"))
                        .collect::<String>(),
                )
                .read_only(true)
                .show_header(false)
                .viewport()
            }))
        });
        window.run_until_parked();
        let editor = preview.read_with(window, |preview, _| preview.0.clone());
        let rail = window.debug_bounds("code-card-vertical-scrollbar").unwrap();
        assert_eq!(rail.size.width, px(12.));
        for (start, end, bottom) in [
            (rail.top() + px(4.), rail.bottom() + px(100.), true),
            (rail.bottom() - px(4.), rail.top() - px(100.), false),
        ] {
            let from = point(rail.center().x, start);
            let to = point(rail.center().x + px(50.), end);
            window.simulate_mouse_down(from, MouseButton::Left, Default::default());
            window.simulate_mouse_move(to, MouseButton::Left, Default::default());
            window.simulate_mouse_up(to, MouseButton::Left, Default::default());
            window.run_until_parked();
            editor.read_with(window, |editor, _| {
                let scroll = editor.viewport_scroll.0.borrow().base_handle.clone();
                assert!(editor.vertical_scrollbar_drag.get().is_none());
                assert!(!editor.is_selecting && editor.selected_range.is_empty());
                assert_eq!(editor.scroll.offset().x, px(0.));
                if bottom {
                    assert!(scroll.offset().y <= -scroll.max_offset().y + px(1.));
                    assert!(editor.last_lines.iter().any(|(line, _, _)| *line >= 990));
                } else {
                    assert_eq!(scroll.offset().y, px(0.));
                }
            });
        }
    }

    #[cfg(feature = "markdown")]
    #[gpui::test]
    fn heading_line_height_grows_with_the_font_size(cx: &mut gpui::TestAppContext) {
        struct Heading(Entity<CodeCard>);
        impl Render for Heading {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                div()
                    .w(px(320.))
                    .text_size(px(28.))
                    .line_height(px(24.))
                    .child(self.0.clone())
            }
        }
        let mut editor = None;
        let (_, window) = cx.add_window_view(|_, cx| {
            let input = cx.new(|cx| CodeCard::new(cx, "text", "").rich_text("gpui-glint 标题"));
            editor = Some(input.clone());
            Heading(input)
        });
        editor.unwrap().update(window, |editor, _| {
            assert!(!editor.last_lines.is_empty());
            for (_, _, bounds) in &editor.last_lines {
                assert!(
                    bounds.size.height >= px(39.),
                    "heading line bounds: {bounds:?}"
                );
            }
        });
    }

    #[cfg(feature = "markdown")]
    #[gpui::test]
    fn prose_wraps_to_its_own_viewport_instead_of_the_window(cx: &mut gpui::TestAppContext) {
        struct NarrowEditor(Entity<CodeCard>);
        impl Render for NarrowEditor {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                div().w(px(320.)).child(self.0.clone())
            }
        }
        let mut editor = None;
        let (_, window) = cx.add_window_view(|_, cx| {
            let input = cx.new(|cx| {
                CodeCard::new(cx, "text", "").rich_text(&"中文正文和 **粗体关键词** ".repeat(30))
            });
            editor = Some(input.clone());
            NarrowEditor(input)
        });
        editor.unwrap().update(window, |editor, _| {
            let viewport = editor.scroll.bounds().size.width;
            assert!(viewport <= px(320.));
            assert_eq!(editor.wrap_width, viewport);
            assert!(editor.line_cache.as_ref().unwrap().width <= viewport + px(1.));
        });
    }

    #[gpui::test]
    fn long_code_scrolls_inside_a_narrow_card(cx: &mut gpui::TestAppContext) {
        struct NarrowEditor(Entity<CodeCard>, ScrollHandle);
        impl Render for NarrowEditor {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                div()
                    .id("document-scroll-test")
                    .w(px(320.))
                    .h(px(180.))
                    .overflow_y_scroll()
                    .track_scroll(&self.1)
                    .child(self.0.clone())
                    .child(div().h(px(1000.)))
            }
        }
        let mut editor = None;
        let parent_scroll = ScrollHandle::new();
        let (_, window) = cx.add_window_view(|_, cx| {
            let input = cx.new(|cx| CodeCard::new(cx, "rust", &"long_identifier ".repeat(30)));
            editor = Some(input.clone());
            NarrowEditor(input, parent_scroll.clone())
        });
        let editor = editor.unwrap();
        let position = editor.update(window, |editor, _| {
            let bounds = editor.scroll.bounds();
            assert!(bounds.size.width <= px(320.));
            assert!(editor.line_cache.as_ref().unwrap().width > bounds.size.width);
            bounds.center()
        });
        window.simulate_event(gpui::ScrollWheelEvent {
            position,
            delta: gpui::ScrollDelta::Pixels(point(px(-200.), px(-50.))),
            touch_phase: gpui::TouchPhase::Started,
            modifiers: gpui::Modifiers {
                shift: true,
                ..Default::default()
            },
            ..Default::default()
        });
        editor.update(window, |editor, _| {
            assert!(editor.scroll.offset().x < px(0.));
        });
        assert_eq!(parent_scroll.offset().y, px(0.));
        // A later vertical-dominant event cannot switch the horizontal gesture.
        window.simulate_event(gpui::ScrollWheelEvent {
            position,
            delta: gpui::ScrollDelta::Pixels(point(px(-1.), px(-100.))),
            modifiers: gpui::Modifiers {
                shift: true,
                ..Default::default()
            },
            ..Default::default()
        });
        assert_eq!(parent_scroll.offset().y, px(0.));
        let x = editor.update(window, |editor, _| editor.scroll.offset().x);
        window.simulate_event(gpui::ScrollWheelEvent {
            position,
            delta: gpui::ScrollDelta::Pixels(point(px(-50.), px(-30.))),
            touch_phase: gpui::TouchPhase::Ended,
            modifiers: gpui::Modifiers {
                shift: true,
                ..Default::default()
            },
            ..Default::default()
        });
        assert_eq!(parent_scroll.offset().y, px(0.));
        let ended_x = editor.update(window, |editor, _| editor.scroll.offset().x);
        assert!(ended_x < x);
        window.simulate_event(gpui::ScrollWheelEvent {
            position,
            delta: gpui::ScrollDelta::Pixels(point(px(-50.), px(-30.))),
            touch_phase: gpui::TouchPhase::Started,
            modifiers: gpui::Modifiers {
                shift: true,
                ..Default::default()
            },
            ..Default::default()
        });
        // Repeated horizontal gestures, including at the end, never leak vertically.
        window.simulate_event(gpui::ScrollWheelEvent {
            position,
            delta: gpui::ScrollDelta::Pixels(point(px(-100000.), px(-20.))),
            modifiers: gpui::Modifiers {
                shift: true,
                ..Default::default()
            },
            ..Default::default()
        });
        assert_eq!(parent_scroll.offset().y, px(0.));
        let x = editor.update(window, |editor, _| editor.scroll.offset().x);
        window.simulate_event(gpui::ScrollWheelEvent {
            position,
            delta: gpui::ScrollDelta::Pixels(point(px(-10.), px(-40.))),
            touch_phase: gpui::TouchPhase::Started,
            ..Default::default()
        });
        assert!(parent_scroll.offset().y < px(0.));
        editor.update(window, |editor, _| assert_eq!(editor.scroll.offset().x, x));
    }

    #[gpui::test]
    #[ignore = "Changes the application-wide code font; run in isolation"]
    fn changing_code_font_invalidates_viewport_layout_cache(cx: &mut gpui::TestAppContext) {
        let (card, window) = cx.add_window_view(|_, cx| {
            CodeCard::new(cx, "rust", "fn main() {}\n")
                .read_only(true)
                .viewport()
        });
        window.run_until_parked();
        let original = crate::code_font::family();
        crate::code_font::set_family(Some("Consolas"));
        window.update(|_, cx| cx.refresh_windows());
        window.run_until_parked();
        card.read_with(window, |card, _| {
            assert_eq!(
                card.viewport_cache
                    .as_ref()
                    .unwrap()
                    .key
                    .font
                    .family
                    .as_ref(),
                "Consolas"
            );
        });
        crate::code_font::set_family(Some(&original));
    }

    #[cfg(feature = "markdown")]
    #[gpui::test]
    fn line_cache_reuses_layout_but_refreshes_for_formatting_content_and_width(
        cx: &mut gpui::TestAppContext,
    ) {
        let (editor, window) = cx.add_window_view(|_, cx| {
            CodeCard::new(cx, "text", "")
                .rich_text("文字关键词和 **粗体**")
                .prose(true)
        });
        let cached = editor.update(window, |editor, cx| {
            let cached = editor.line_cache.as_ref().unwrap().lines.clone();
            editor.set_search_query("关键词", cx);
            cached
        });
        window.run_until_parked();
        editor.update(window, |editor, cx| {
            assert!(Rc::ptr_eq(
                &cached,
                &editor.line_cache.as_ref().unwrap().lines
            ));
            assert_eq!(editor.search_cache.as_ref().unwrap().2.len(), 1);
            editor
                .rich
                .as_mut()
                .unwrap()
                .toggle(0..6, Some(Format::Italic));
            editor.changed(cx);
        });
        window.run_until_parked();
        let formatted = editor.update(window, |editor, cx| {
            assert!(!Rc::ptr_eq(
                &cached,
                &editor.line_cache.as_ref().unwrap().lines
            ));
            let formatted = editor.line_cache.as_ref().unwrap().lines.clone();
            editor.set_content("改过的关键词", cx);
            formatted
        });
        window.run_until_parked();
        editor.update(window, |editor, _| {
            assert!(!Rc::ptr_eq(
                &formatted,
                &editor.line_cache.as_ref().unwrap().lines
            ));
        });
        window.simulate_resize(size(px(500.), px(400.)));
        window.run_until_parked();
        editor.update(window, |editor, _| {
            assert_eq!(
                editor.line_cache.as_ref().unwrap().key.wrap_width,
                editor.wrap_width
            );
        });
    }

    #[test]
    fn midnight_separates_rust_fields_from_calls_and_ranges() {
        let source = "session.images.push(item); start..end";
        let colors = CodeColors::DARK_MIDNIGHT;
        let spans = rust_tokens(source);
        let color_at = |word: &str| {
            let offset = source.find(word).unwrap();
            spans
                .iter()
                .find(|(r, _)| r.contains(&offset))
                .unwrap()
                .1
                .color(colors)
        };
        assert_eq!(color_at("images"), 0xffbdc8);
        assert_eq!(color_at("push"), colors.key);
        assert_eq!(color_at("end"), colors.text);
        assert_eq!(
            TokenKind::Field.color(CodeColors::LIGHT),
            CodeColors::LIGHT.text
        );
    }

    #[test]
    fn rust_highlights_literals_lifetimes_macros_and_nested_comments() {
        let source = "pub fn render<'a>(value: &'a str) -> Option<u32> {\n /* outer /* 中文 */ end */\n let text = br##\"raw \\\" 中文\ntext\"##; let ch = '\\u{4e2d}';\n println!(\"{}\", text); let n = 0xff_u32; let range = 1..=3;\n let r#type = '中'; // comment\n}";
        let ranges = tokens(source, "Rust");
        for (text, kind) in [
            ("pub", TokenKind::Keyword),
            ("fn", TokenKind::Keyword),
            ("render", TokenKind::Function),
            ("'a", TokenKind::Type),
            ("str", TokenKind::Type),
            ("Option", TokenKind::Type),
            ("/* outer /* 中文 */ end */", TokenKind::Comment),
            ("br##\"raw \\\" 中文\ntext\"##", TokenKind::String),
            ("'\\u{4e2d}'", TokenKind::String),
            ("'中'", TokenKind::String),
            ("println", TokenKind::Function),
            ("0xff_u32", TokenKind::Number),
            ("1", TokenKind::Number),
            ("3", TokenKind::Number),
            ("// comment", TokenKind::Comment),
        ] {
            assert!(
                ranges
                    .iter()
                    .any(|(range, actual)| &source[range.clone()] == text && *actual == kind),
                "missing {text:?}: {ranges:?}"
            );
        }
        assert!(ranges.iter().any(
            |(range, kind)| source[range.clone()].contains("..=") && *kind == TokenKind::Plain
        ));
        assert_eq!(ranges, tokens(source, "rs"));
        let mut end = 0;
        for (range, _) in ranges {
            assert_eq!(range.start, end);
            assert!(source.is_char_boundary(range.end));
            end = range.end;
        }
        assert_eq!(end, source.len());
    }

    #[test]
    fn rust_incomplete_source_stays_highlightable_while_typing() {
        for source in [
            "/* 未完成 /* 嵌套 */",
            "r###\"未完成",
            "b\"未完成\\",
            "'",
            "'static",
            "r#type",
            "'\\u{",
            "c\"文本\"",
            "1.5e-3f64",
        ] {
            let ranges = tokens(source, "rust");
            assert_eq!(ranges.first().unwrap().0.start, 0);
            assert_eq!(ranges.last().unwrap().0.end, source.len());
            for (range, _) in &ranges {
                assert!(source.get(range.clone()).is_some());
            }
        }
    }

    #[test]
    fn json_keys_escapes_numbers_and_unicode() {
        let source = r#"{"名字":"a\"b", "enabled":true,"limit":-2.5e+3,"empty":null}"#;
        let ranges = tokens(source, "json");
        assert_eq!(
            ranges
                .iter()
                .map(|(r, _)| &source[r.clone()])
                .collect::<String>(),
            source
        );
        assert!(
            ranges
                .iter()
                .any(|(r, k)| &source[r.clone()] == "\"名字\"" && *k == TokenKind::Key)
        );
        assert!(
            ranges
                .iter()
                .any(|(r, k)| &source[r.clone()] == "-2.5e+3" && *k == TokenKind::Number)
        );
        assert!(
            ranges
                .iter()
                .any(|(r, k)| &source[r.clone()] == r#""a\"b""# && *k == TokenKind::String)
        );
    }

    #[test]
    fn go_multiline_comments_and_raw_strings() {
        let source = "/* 中文\ncomment */\nfunc Run() {\n  text := `hello\nworld` // done\n}";
        let ranges = tokens(source, "go");
        assert!(
            ranges
                .iter()
                .any(|(r, k)| &source[r.clone()] == "/* 中文\ncomment */"
                    && *k == TokenKind::Comment)
        );
        assert!(
            ranges
                .iter()
                .any(|(r, k)| &source[r.clone()] == "`hello\nworld`" && *k == TokenKind::String)
        );
        assert!(
            ranges
                .iter()
                .any(|(r, k)| &source[r.clone()] == "Run" && *k == TokenKind::Function)
        );
    }

    #[test]
    fn jetbrains_dark_separates_keywords_functions_types_fields_and_numbers() {
        let source = "pub fn render(item: Option<u32>) { item.value; 42 }";
        let colors = CodeColors::JETBRAINS_DARK;
        let spans = rust_tokens(source);
        let color_at = |word: &str| {
            let offset = source.find(word).unwrap();
            spans
                .iter()
                .find(|(r, _)| r.contains(&offset))
                .unwrap()
                .1
                .color(colors)
        };
        assert_eq!(color_at("pub"), 0xcf8e6d);
        assert_eq!(color_at("fn"), 0xcf8e6d);
        assert_eq!(color_at("render"), crate::theme::jetbrains::FUNCTION);
        assert_eq!(color_at("Option"), colors.type_name);
        assert_eq!(color_at("value"), crate::theme::jetbrains::FIELD);
        assert_eq!(color_at("42"), colors.number);
    }

    #[test]
    fn unknown_language_is_plain_text() {
        assert_eq!(
            tokens("<div>中文</div>", "unknown"),
            vec![(0.."<div>中文</div>".len(), TokenKind::Plain)]
        );
    }

    #[test]
    fn ime_offsets_are_relative_to_composition() {
        assert_eq!(utf16_range("中😀文", &(1..3)), 3..7);
    }

    #[gpui::test]
    fn language_dropdown_switches_language_and_emits_event(cx: &mut gpui::TestAppContext) {
        let events = Rc::new(std::cell::RefCell::new(Vec::new()));
        let recorded = events.clone();
        let (editor, window) = cx.add_window_view(|_, cx| CodeCard::new(cx, "go", "{\"a\":1}"));
        let _observer = window.new(|cx: &mut Context<()>| {
            cx.subscribe(&editor, move |_, _, event: &CodeCardEvent, _| {
                if let CodeCardEvent::LanguageChanged(lang) = event {
                    recorded.borrow_mut().push(lang.to_string());
                }
            })
            .detach();
        });
        window.simulate_resize(size(px(640.), px(400.)));
        window.run_until_parked();
        let trigger = window
            .debug_bounds("code-card-language-trigger")
            .expect("language trigger");
        window.simulate_click(trigger.center(), gpui::Modifiers::default());
        window.run_until_parked();
        let option = window
            .debug_bounds("code-card-language-option:json")
            .expect("json option in language menu");
        window.simulate_click(option.center(), gpui::Modifiers::default());
        window.run_until_parked();
        editor.read_with(window, |editor, _| {
            assert_eq!(editor.language.as_ref(), "json");
            assert!(!editor.language_menu_open);
        });
        assert_eq!(events.borrow().as_slice(), &["json"]);
    }

    #[cfg(feature = "markdown")]
    #[test]
    fn link_tooltip_strips_windows_verbatim_prefix() {
        let root = std::path::Path::new(r"\\?\D:\Workspace\IM");
        assert_eq!(
            link_tooltip_label(
                "admin/internal/service/service_handle_user_status_delete.go#L114",
                Some(root),
                &[],
            ),
            r"D:\Workspace\IM\admin\internal\service\service_handle_user_status_delete.go（第 114 行）"
        );
        assert_eq!(
            link_tooltip_label(r"\\?\D:\Workspace\IM\main.go#L10", None, &[]),
            r"D:\Workspace\IM\main.go（第 10 行）"
        );
        assert_eq!(
            link_tooltip_label(r"\?\D:\Workspace\IM\main.go#L123", Some(root), &[]),
            r"D:\Workspace\IM\main.go（第 123 行）"
        );
        assert_eq!(
            link_tooltip_label(r"file://\?\D:\Workspace\IM\main.go#L123", Some(root), &[]),
            r"D:\Workspace\IM\main.go（第 123 行）"
        );
        assert_eq!(
            link_tooltip_label(r"file:///\\?\D:\Workspace\IM\main.go#L123", Some(root), &[]),
            r"D:\Workspace\IM\main.go（第 123 行）"
        );
    }

    #[cfg(feature = "markdown")]
    #[test]
    fn link_tooltip_resolves_relative_links_against_fallback_roots() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("agentspace");
        let sibling = dir.path().join("qn-auto");
        std::fs::create_dir_all(&home).unwrap();
        std::fs::create_dir_all(sibling.join("docs")).unwrap();
        let target = sibling.join("docs/todo.md");
        std::fs::write(&target, "todo").unwrap();

        let expected = format!("{}（第 12 行）", crate::paths::display_path(&target));
        assert_eq!(
            link_tooltip_label("docs/todo.md#L12", Some(&home), &[sibling]),
            expected
        );
    }

    #[test]
    fn sticky_scopes_pins_enclosing_blocks_when_scrolled() {
        let source = "\
impl Workbench {
    pub fn oauth_before_send(&mut self) -> bool {
        self.sending = Some(spawn(|| {
            match result {
                Ok(v) => {
                    let a = 1;
                    let b = 2;
                    let c = 3;
                    let d = 4;
                    let e = 5;
                    let f = 6;
                    println!(\"{v} {a} {b} {c} {d} {e} {f}\");
                }
                Err(e) => {
                    println!(\"{e}\");
                }
            }
        }));
        true
    }
}
";
        let mut ranges = Vec::new();
        let mut start = 0usize;
        for (idx, byte) in source.bytes().enumerate() {
            if byte == b'\n' {
                ranges.push(start..idx);
                start = idx + 1;
            }
        }
        assert!(
            CodeCard::sticky_scopes_for_scroll(source, &ranges, 0.0, 20.0, None, None).is_empty()
        );
        let scopes = CodeCard::sticky_scopes_for_scroll(
            source,
            &ranges,
            20.0 * 5.2,
            20.0,
            None,
            None,
        );
        assert_eq!(scopes, vec![0, 1, 2, 3, 4]);
    }

    #[gpui::test]
    fn editable_viewport_accepts_text_input_after_scrolling(cx: &mut gpui::TestAppContext) {
        let source = (1..=80)
            .map(|n| format!("let line_{n} = {n};"))
            .collect::<Vec<_>>()
            .join("\n");
        let (editor, window) = cx.add_window_view(|_, cx| {
            CodeCard::new(cx, "rust", source)
                .show_header(false)
                .read_only(false)
                .viewport()
        });
        window.simulate_resize(size(px(600.), px(240.)));
        editor.update(window, |editor, cx| {
            editor.reveal_line_range(60, 60, cx);
        });
        window.update(|window, cx| {
            let focus = editor.read(cx).focus_handle.clone();
            window.focus(&focus, cx);
        });
        window.run_until_parked();
        window.simulate_input("abc");
        window.run_until_parked();
        editor.read_with(window, |editor, _| {
            assert!(editor.content().contains("abc"));
        });
    }

    #[gpui::test]
    fn sticky_scope_line_numbers_align_with_folded_gutter(cx: &mut gpui::TestAppContext) {
        let mut lines = vec!["fn outer() {".to_owned()];
        for i in 1..=40 {
            lines.push(format!("    let item_{i} = {i};"));
        }
        lines.push("}".to_owned());
        let source = lines.join("\n");
        let (editor, window) = cx.add_window_view(|_, cx| {
            CodeCard::new(cx, "rust", source)
                .show_header(false)
                .read_only(true)
                .viewport()
                .json_folding(true)
        });
        window.simulate_resize(size(px(600.), px(200.)));
        editor.update(window, |editor, cx| {
            editor.reveal_line_range(15, 15, cx);
        });
        window.run_until_parked();
        editor.update(window, |_, cx| cx.notify());
        window.run_until_parked();
        let sticky_num = window
            .debug_bounds("code-sticky-line-number:0")
            .expect("sticky line number should be rendered");
        let body_num = window
            .debug_bounds("code-line-number:15")
            .expect("body line number should be rendered");
        assert_eq!(sticky_num.right(), body_num.right());
    }

    #[gpui::test]
    fn fold_pill_click_expands_collapsed_block(cx: &mut gpui::TestAppContext) {
        let source = "fn demo() {\n    let a = 1;\n    let b = 2;\n}\n";
        let (editor, window) = cx.add_window_view(|_, cx| {
            CodeCard::new(cx, "rust", source)
                .show_header(false)
                .read_only(true)
                .viewport()
                .json_folding(true)
        });
        window.simulate_resize(size(px(600.), px(200.)));
        window.run_until_parked();
        let fold_btn = window
            .debug_bounds("json-fold-1")
            .expect("fold toggle should be rendered");
        window.simulate_click(fold_btn.center(), gpui::Modifiers::default());
        window.run_until_parked();
        editor.read_with(window, |editor, _| {
            assert!(editor.collapsed_json.contains(&0));
        });
        let pill = window
            .debug_bounds("code-fold-pill-1")
            .expect("collapsed fold pill should be rendered");
        window.simulate_click(pill.center(), gpui::Modifiers::default());
        window.run_until_parked();
        editor.read_with(window, |editor, _| {
            assert!(editor.collapsed_json.is_empty());
        });
        assert!(window.debug_bounds("code-fold-pill-1").is_none());
    }

    #[gpui::test]
    fn soft_wrap_viewport_wraps_long_lines_and_copies_original_text(
        cx: &mut gpui::TestAppContext,
    ) {
        cx.update(bind_code_card_keys);
        struct NarrowHost(Entity<CodeCard>);
        impl Render for NarrowHost {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                div().w(px(280.)).h(px(220.)).child(self.0.clone())
            }
        }
        let long_line = format!("let message = \"{}\";", "segment_token ".repeat(20));
        let source = format!("{long_line}\nlet short = 1;");
        let (host, window) = cx.add_window_view(|_, cx| {
            NarrowHost(cx.new(|cx| {
                CodeCard::new(cx, "rust", source.clone())
                    .show_header(false)
                    .read_only(true)
                    .viewport()
                    .soft_wrap(true)
            }))
        });
        window.run_until_parked();
        assert!(
            window
                .debug_bounds("code-card-horizontal-scrollbar")
                .is_none()
        );
        let editor = host.read_with(window, |host, _| host.0.clone());
        let line0_bounds = editor.read_with(window, |editor, _| {
            let cache = editor.viewport_cache.as_ref().unwrap();
            let total = cache.row_offsets.last().copied().unwrap_or(0.);
            assert!(
                total > 2. * LINE_HEIGHT,
                "wrapped height {total} should exceed 2 single lines"
            );
            editor.last_lines[0].2
        });
        assert!(line0_bounds.size.height > px(LINE_HEIGHT));
        let start = point(line0_bounds.left() + px(12.), line0_bounds.top() + px(10.));
        let end = point(
            line0_bounds.left() + px(160.),
            line0_bounds.top() + px(LINE_HEIGHT * 1.5),
        );
        window.simulate_mouse_down(start, MouseButton::Left, Default::default());
        window.simulate_mouse_move(end, MouseButton::Left, Default::default());
        window.simulate_mouse_up(end, MouseButton::Left, Default::default());
        window.run_until_parked();
        window.simulate_keystrokes("cmd-c");
        let copied = window.read_from_clipboard().unwrap().text().unwrap();
        assert!(!copied.contains('\n'), "soft wrap must not add newlines: {copied:?}");
        assert!(
            copied.contains("segment_token"),
            "expected copied text to include wrapped token, got {copied:?}"
        );
    }

    #[gpui::test]
    fn soft_wrap_viewport_reveals_distant_line_on_initial_render(
        cx: &mut gpui::TestAppContext,
    ) {
        struct NarrowHost(Entity<CodeCard>);
        impl Render for NarrowHost {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                div().w(px(300.)).h(px(240.)).child(self.0.clone())
            }
        }
        let target_line = 320usize;
        let source = (1..=400)
            .map(|line| {
                if line == target_line {
                    format!("func TargetLine{line}() {{ return {line} }}")
                } else {
                    format!(
                        "func WrappedLine{line}(ctx context.Context, req *appV3.GetEnableAppRobotByMidsRequest) (*appV3.GetEnableAppRobotByMidsResponse, error) {{ return nil, nil }}"
                    )
                }
            })
            .collect::<Vec<_>>()
            .join("\n");
        let (host, window) = cx.add_window_view(|_, cx| {
            NarrowHost(cx.new(|cx| {
                let mut card = CodeCard::new(cx, "go", source.clone())
                    .show_header(false)
                    .read_only(true)
                    .track_selected_line(true)
                    .viewport()
                    .soft_wrap(true);
                card.reveal_line(target_line, cx);
                card
            }))
        });
        window.run_until_parked();
        let editor = host.read_with(window, |host, _| host.0.clone());
        editor.read_with(window, |editor, _| {
            assert!(
                editor.pending_reveal.is_none(),
                "pending_reveal should be consumed after viewport bounds are measured"
            );
            let viewport = editor.scroll_y.bounds();
            let target_offset = editor.source_line_start(target_line);
            let target_bounds = editor
                .last_lines
                .iter()
                .find(|(start, _, _)| *start == target_offset)
                .map(|(_, _, bounds)| *bounds)
                .expect("target line should be mounted in the visible viewport");
            assert!(
                target_bounds.top() >= viewport.top() - px(LINE_HEIGHT)
                    && target_bounds.bottom() <= viewport.bottom() + px(LINE_HEIGHT),
                "expected target line {target_line} ({target_bounds:?}) to be visible inside viewport ({viewport:?})"
            );
        });
    }

    #[test]
    fn symbol_occurrence_highlight_matches_whole_word_references() {
        let code =
            "queryReq := build(req)\npage, err := decode(queryReq)\nqueryReqId := queryReq.ID\n";
        let first = code.find("queryReq").unwrap();
        let sel = first..(first + "queryReq".len());

        // Explicit identifier selection highlights all whole-word occurrences, skipping substrings like queryReqId.
        let sym = active_symbol_for_occurrences(code, &sel).unwrap();
        assert_eq!(sym, "queryReq");
        let hits = find_identifier_occurrences(code, sym);
        assert_eq!(hits.len(), 3);
        for range in &hits {
            assert_eq!(&code[range.clone()], "queryReq");
        }

        // Partial substring selection inside an identifier should not trigger.
        let partial = (first + 1)..(first + 4);
        assert!(active_symbol_for_occurrences(code, &partial).is_none());

        // Caret placed inside an identifier (without selection) also highlights usages.
        let caret = (first + 2)..(first + 2);
        assert_eq!(active_symbol_for_occurrences(code, &caret), Some("queryReq"));

        // Untouched 0..0 caret does not highlight on initial open.
        assert!(active_symbol_for_occurrences(code, &(0..0)).is_none());

        // Unique identifier (only 1 occurrence) returns no highlights.
        assert!(find_identifier_occurrences(code, "queryReqId").is_empty());
    }

    #[test]
    fn bracket_matching_and_auto_close_helpers_work() {
        let src = "fn demo(a: Vec<i32>) { let x = [1, (2 + 3)]; }";
        let open_paren = src.find('(').unwrap();
        let close_paren = src.find(')').unwrap();
        assert_eq!(find_matching_bracket(src, open_paren), Some((open_paren, close_paren)));
        assert_eq!(find_matching_bracket(src, close_paren + 1), Some((open_paren, close_paren)));

        let open_brace = src.find('{').unwrap();
        let close_brace = src.rfind('}').unwrap();
        assert_eq!(find_matching_bracket(src, open_brace), Some((open_brace, close_brace)));

        assert_eq!(auto_closing_pair("fn f", 4, "("), Some(")"));
        assert_eq!(auto_closing_pair("foo bar", 3, "\""), None);
        assert_eq!(auto_closing_pair("let s = ", 8, "\""), Some("\""));
        assert!(is_empty_auto_pair("()", 1));
        assert!(is_empty_auto_pair("[]", 1));
        assert!(!is_empty_auto_pair("(a)", 1));
    }

    #[gpui::test]
    fn code_card_replace_and_multi_cursor_select_next_occurrence(cx: &mut gpui::TestAppContext) {
        let card = cx.new(|cx| {
            CodeCard::new(cx, "rust", "let item = 1;\nlet next = item + item;\n")
                .read_only(false)
        });
        card.update(cx, |card, cx| {
            card.set_search_query("item", cx);
            assert_eq!(card.search_match_count(), 3);
            assert!(card.replace_active_search_match("value", cx));
            assert_eq!(card.content(), "let value = 1;\nlet next = item + item;\n");
            assert_eq!(card.replace_all_search_matches("count", cx), 2);
            assert_eq!(card.content(), "let value = 1;\nlet next = count + count;\n");

            // Select next occurrence twice on `count` and edit both simultaneously.
            let first = card.content().find("count").unwrap();
            card.selected_range = first..first;
            assert!(card.select_next_occurrence(cx));
            assert_eq!(&card.content()[card.selected_range.clone()], "count");
            assert!(card.select_next_occurrence(cx));
            assert_eq!(card.extra_selections.len(), 1);
            card.apply_multi_cursor_edit(Some("total"), cx);
            assert_eq!(card.content(), "let value = 1;\nlet next = total + total;\n");
        });
    }

    #[gpui::test]
    fn code_card_diagnostics_semantic_occurrences_and_completion(cx: &mut gpui::TestAppContext) {
        let card = cx.new(|cx| {
            CodeCard::new(cx, "rust", "let count = 1;\nlet out = cou\n").read_only(false)
        });
        card.update(cx, |card, cx| {
            let content = card.content().to_string();
            card.set_diagnostics(
                &content,
                vec![CodeDiagnostic {
                    range: 25..28,
                    severity: CodeDiagnosticSeverity::Error,
                    message: "cannot find value `cou`".into(),
                }],
                cx,
            );
            assert!(card.diagnostics.is_some());

            // Semantic occurrences override lexical matching for the active range.
            card.selected_range = 4..9;
            card.set_semantic_occurrences(&content, 4..9, vec![4..9], cx);
            assert_eq!(card.cached_symbol_occurrences(cx).as_ref(), &[4..9]);

            // Insert completion replaces partial identifier prefix `cou`.
            card.selected_range = 28..28;
            assert!(card.insert_completion("count", cx));
            assert_eq!(card.content(), "let count = 1;\nlet out = count\n");
        });
    }

    #[test]
    fn shared_click_selection_helpers_cover_word_line_and_drag_extension() {
        let line = "    external_status_bar: bool,";
        let word_off = line.find("status").unwrap();
        let word = line_click_selection(line, word_off, ClickSelectionMode::Word);
        assert_eq!(&line[word.clone()], "external_status_bar");
        assert_eq!(
            line_click_selection(line, word_off, ClickSelectionMode::Line),
            0..line.len()
        );
        let bool_off = line.find("bool").unwrap();
        let bool_word = line_click_selection(line, bool_off, ClickSelectionMode::Word);
        let (extended_right, rev_right) = extend_click_selection(word.clone(), bool_word);
        assert_eq!(&line[extended_right], "external_status_bar: bool");
        assert!(!rev_right);
        let lead = line_click_selection(line, 1, ClickSelectionMode::Word);
        let (extended_left, rev_left) = extend_click_selection(word, lead);
        assert_eq!(&line[extended_left], "    external_status_bar");
        assert!(rev_left);

        let doc = "alpha beta\ngamma delta\n";
        let line0 = text_click_selection(doc, 2, ClickSelectionMode::Line);
        assert_eq!(&doc[line0.clone()], "alpha beta\n");
        let line1 = text_click_selection(doc, 14, ClickSelectionMode::Line);
        assert_eq!(&doc[line1.clone()], "gamma delta\n");
        let (two_lines, rev) = extend_click_selection(line0, line1);
        assert_eq!(&doc[two_lines], "alpha beta\ngamma delta\n");
        assert!(!rev);
    }

    #[gpui::test]
    fn code_card_double_and_triple_click_support_drag_extension(cx: &mut gpui::TestAppContext) {
        let source = "let external_status_bar = true;\nlet next_document_id = 0;\n";
        let (editor, window) = cx.add_window_view(|_, cx| CodeCard::new(cx, "rust", source));
        window.simulate_resize(size(px(800.), px(300.)));
        window.run_until_parked();

        let position_at = |offset: usize, window: &mut gpui::VisualTestContext| {
            editor.read_with(window, |editor, _| {
                let (start, line, bounds) = editor
                    .last_lines
                    .iter()
                    .find(|(start, line, _)| offset >= *start && offset <= *start + line.len())
                    .expect("line for offset");
                point(
                    bounds.left() + line.x_for_index(offset - *start) + px(1.),
                    bounds.center().y,
                )
            })
        };

        // Double-click `external_status_bar` and drag onto `true` -> extends by word.
        let p_word = position_at(source.find("status").unwrap(), window);
        let p_true = position_at(source.find("true").unwrap() + 1, window);
        window.simulate_event(MouseDownEvent {
            position: p_word,
            button: MouseButton::Left,
            click_count: 2,
            ..Default::default()
        });
        window.simulate_mouse_move(p_true, MouseButton::Left, gpui::Modifiers::default());
        window.simulate_mouse_up(p_true, MouseButton::Left, gpui::Modifiers::default());
        window.run_until_parked();
        editor.read_with(window, |editor, _| {
            assert_eq!(
                &editor.content[editor.selected_range.clone()],
                "external_status_bar = true"
            );
        });

        // Triple-click line 0 -> selects whole line 0; drag to line 1 -> selects both lines.
        let p_line0 = position_at(4, window);
        let p_line1 = position_at(source.find("next_document_id").unwrap(), window);
        window.simulate_event(MouseDownEvent {
            position: p_line0,
            button: MouseButton::Left,
            click_count: 3,
            ..Default::default()
        });
        editor.read_with(window, |editor, _| {
            assert_eq!(
                &editor.content[editor.selected_range.clone()],
                "let external_status_bar = true;\n"
            );
        });
        window.simulate_mouse_move(p_line1, MouseButton::Left, gpui::Modifiers::default());
        window.simulate_mouse_up(p_line1, MouseButton::Left, gpui::Modifiers::default());
        window.run_until_parked();
        editor.read_with(window, |editor, _| {
            assert_eq!(&editor.content[editor.selected_range.clone()], source);
        });
    }

    #[gpui::test]
    fn caret_motion_glides_retargets_tracks_scroll_and_respects_reduce_motion(
        cx: &mut gpui::TestAppContext,
    ) {
        let entity = cx.new(|cx| CodeCard::new(cx, "text", "hello"));
        let id = entity.entity_id();
        let mut motion = CaretMotion::new();
        let t0 = std::time::Instant::now();
        let rect = |x: f32, y: f32, h: f32| {
            gpui::Bounds::new(gpui::point(px(x), px(y)), gpui::size(px(2.), px(h)))
        };

        // 1. Initial focus snaps directly to target without flying in from (0, 0).
        let k0 = CaretKey {
            entity_id: id,
            offset: 0,
            revision: 0,
        };
        let (b0, a0, _) = motion.resolve(k0, rect(10., 20., 18.), t0, false);
        assert_eq!(b0, rect(10., 20., 18.));
        assert_eq!(a0, 1.0);

        // 2. Moving caret initiates smooth ease-out-cubic glide.
        let k1 = CaretKey {
            entity_id: id,
            offset: 5,
            revision: 1,
        };
        let t1 = t0 + std::time::Duration::from_millis(20);
        let (start_b, _, needs_frame) = motion.resolve(k1, rect(60., 20., 18.), t1, false);
        assert_eq!(start_b.origin.x, px(10.));
        assert!(needs_frame);

        let t_mid = t1 + std::time::Duration::from_millis(42);
        let (mid_b, _, still_gliding) = motion.resolve(k1, rect(60., 20., 18.), t_mid, false);
        assert!(mid_b.origin.x > px(10.) && mid_b.origin.x < px(60.));
        assert!(still_gliding);

        // 3. Same logical key with shifted target (scroll) locks immediately with zero lag.
        let (scrolled_b, _, _) = motion.resolve(k1, rect(60., 50., 18.), t_mid, false);
        assert_eq!(scrolled_b.origin.y, px(50.));

        // 4. After GLIDE_DURATION, caret settles exactly at target.
        let t_done = t1 + CaretMotion::GLIDE_DURATION + std::time::Duration::from_millis(5);
        let (done_b, _, gliding_after) = motion.resolve(k1, rect(60., 50., 18.), t_done, false);
        assert_eq!(done_b, rect(60., 50., 18.));
        assert!(!gliding_after);

        // 5. Large jump (> 240px) snaps immediately instead of flying across screen.
        let k_far = CaretKey {
            entity_id: id,
            offset: 50,
            revision: 2,
        };
        let (far_b, _, far_gliding) = motion.resolve(k_far, rect(60., 500., 18.), t_done, false);
        assert_eq!(far_b, rect(60., 500., 18.));
        assert!(!far_gliding);

        // 6. Reduce motion always snaps immediately.
        let k_rm = CaretKey {
            entity_id: id,
            offset: 51,
            revision: 3,
        };
        let (rm_b, rm_a, rm_frame) = motion.resolve(k_rm, rect(80., 500., 18.), t_done, true);
        assert_eq!(rm_b, rect(80., 500., 18.));
        assert_eq!(rm_a, 1.0);
        assert!(!rm_frame);
    }

    #[gpui::test]
    fn json_valid_cache_tracks_content_and_language(cx: &mut gpui::TestAppContext) {
        let card = cx.new(|cx| CodeCard::new(cx, "json", r#"{"ok": true}"#));
        card.read_with(cx, |c, _| {
            assert_eq!(c.json_valid(), Some(true));
            assert_eq!(c.json_valid(), Some(true));
        });
        card.update(cx, |c, cx| {
            c.set_content("{invalid", cx);
            assert_eq!(c.json_valid(), Some(false));
            assert_eq!(c.json_valid(), Some(false));
        });
        card.update(cx, |c, cx| {
            c.set_content("[1, 2, 3]", cx);
            assert_eq!(c.json_valid(), Some(true));
        });
        card.update(cx, |c, cx| {
            c.set_language("rust", cx);
            assert_eq!(c.json_valid(), None);
        });
    }
