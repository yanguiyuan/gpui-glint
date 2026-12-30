    #[test]
    fn extract_callout_handles_split_pulldown_cmark_text_runs() {
        use super::*;
        let nodes = md::nodes(
            "> [!DECISION] 核心结论\n> 在这里补充说明或引用依据。\n>\n> - [doc](https://example.com)",
        );
        let Some(Node::Element(Tag::BlockQuote(_), children)) = nodes.first() else {
            panic!("expected blockquote node");
        };
        let (header, body, evidence) = extract_callout(children).expect("expected callout");
        assert_eq!(header.kind, super::super::CalloutKind::Decision);
        assert_eq!(header.title, "核心结论");
        assert_eq!(header.collapsible, None);
        assert_eq!(plain(&body), "在这里补充说明或引用依据。");
        assert_eq!(
            evidence,
            vec![("doc".to_owned(), "https://example.com".to_owned())]
        );
    }

    #[test]
    fn detects_inline_math_in_direct_and_nested_nodes() {
        use super::*;
        let plain_nodes = md::nodes("普通文本与 `code` 片段。");
        assert!(!nodes_contain_math(&plain_nodes));

        let direct = md::nodes(r"行内示例: $\frac{a+b}{2}$ 与 $\sqrt{x^2+y^2}$。");
        assert!(nodes_contain_math(&direct));

        let nested = md::nodes(r"重点公式 **$x^2 + y^2$**。");
        assert!(nodes_contain_math(&nested));

        // Shell/template placeholders across lines must not be misparsed as inline math.
        let template_nodes = md::nodes(
            "首屏 name=${keyword}、owner_id=${owner_id}\n续页 page_token=${next_page_token}\n时间 active_start_time=${G1_last_active_time}",
        );
        assert!(!nodes_contain_math(&template_nodes));
        let rendered_plain = plain(&template_nodes);
        assert!(rendered_plain.contains("${keyword}"));
        assert!(rendered_plain.contains("${owner_id}"));
        assert!(rendered_plain.contains("${next_page_token}"));
    }

    #[test]
    fn yaml_frontmatter_parses_as_metadata_block_instead_of_heading() {
        use super::*;
        let source = "---\ntflow: api-testcase\nstatus: approved\n---\n\n# 标题\n\n正文";
        let blocks = md::split(source);
        assert_eq!(blocks.len(), 3);
        assert_eq!(md::kind(&blocks[0]), DocumentBlockKind::Other);
        assert_eq!(md::kind(&blocks[1]), DocumentBlockKind::Heading(1));
        assert_eq!(md::kind(&blocks[2]), DocumentBlockKind::Paragraph);
        let parsed_nodes = md::nodes(&blocks[0]);
        assert!(matches!(
            parsed_nodes.as_slice(),
            [md::Node::Element(Tag::MetadataBlock(_), _)]
        ));
    }

    #[gpui::test]
    fn heading_folding_toggles_sections_and_supports_collapse_and_expand_all(
        cx: &mut gpui::TestAppContext,
    ) {
        use super::*;
        let source = "\
# 第一章

导语

## 第一节

### 细节 A

正文 A

### 细节 B

正文 B

## 第二节

正文 2";
        let (document, window) = cx.add_window_view(|_, cx| DocumentEditor::new(cx, source));
        document.update(window, |editor, cx| {
            // Blocks: 0:#第一章, 1:导语, 2:##第一节, 3:###细节A, 4:正文A, 5:###细节B, 6:正文B, 7:##第二节, 8:正文2
            assert_eq!(editor.blocks.len(), 9);
            assert!(editor.has_foldable_headings());
            assert_eq!(editor.heading_child_count(3), 1); // ### 细节 A -> 正文 A
            assert_eq!(editor.heading_child_count(2), 4); // ## 第一节 -> 3,4,5,6

            // Collapse ### 细节 A (index 3)
            let h3_a = editor.blocks[3].id;
            editor.toggle_heading_collapse(h3_a, cx);
            let flags = editor.hidden_block_flags();
            assert!(!flags[3]);
            assert!(flags[4]);
            assert!(!flags[5]);

            // Collapse all headings -> only top-level # 第一章 remains visible.
            editor.collapse_all_headings(cx);
            let all_collapsed = editor.hidden_block_flags();
            assert!(!all_collapsed[0]);
            assert!(all_collapsed[1..].iter().all(|&h| h));

            // Jumping to ### 细节 B (index 5) expands its ancestors (# 第一章 and ## 第一节).
            editor.expand_ancestors_of(5);
            let after_jump = editor.hidden_block_flags();
            assert!(!after_jump[0]);
            assert!(!after_jump[2]);
            assert!(!after_jump[5]);

            // Expand all restores every block.
            editor.expand_all_headings(cx);
            assert!(editor.hidden_block_flags().iter().all(|&h| !h));
        });
    }
    #[gpui::test]
    fn file_preview_mounts_only_nearby_blocks_and_keeps_its_scroll_anchor(
        cx: &mut gpui::TestAppContext,
    ) {
        use super::*;
        let text = (0..2_000)
            .map(|index| {
                format!(
                    "## Section {index}\n\n{}",
                    "Wrapping text. ".repeat(index % 10 + 2)
                )
            })
            .collect::<Vec<_>>()
            .join("\n\n");
        let parsed = PreparedFilePreview::parse(&text);
        let (document, window) =
            cx.add_window_view(|_, cx| DocumentEditor::file_preview(cx, parsed));
        window.simulate_resize(gpui::size(px(700.), px(500.)));
        window.run_until_parked();
        let list = document.read_with(window, |document, _| {
            assert_eq!(document.blocks.len(), 4_000);
            assert!(document.views.contains_key(&1));
            assert!(
                document.views.len() < 80,
                "{} mounted blocks",
                document.views.len()
            );
            document.file_preview_list.as_ref().unwrap().clone()
        });
        document.update(window, |_, cx| {
            list.scroll_to(gpui::ListOffset {
                item_ix: 2_000,
                offset_in_item: px(6.),
            });
            cx.notify();
        });
        window.run_until_parked();
        document.read_with(window, |document, _| {
            assert!(document.views.contains_key(&2_001));
            assert!(document.views.len() < 100);
        });
        let before = list.logical_scroll_top();
        window.simulate_resize(gpui::size(px(440.), px(500.)));
        window.run_until_parked();
        let after = list.logical_scroll_top();
        assert_eq!(after.item_ix, before.item_ix);
        assert_eq!(after.offset_in_item, before.offset_in_item);
    }

    #[gpui::test]
    fn nested_skill_lists_render_without_exhausting_the_ui_stack(cx: &mut gpui::TestAppContext) {
        use super::*;
        let nested = (0..6)
            .map(|depth| {
                format!(
                    "{}- Level {depth} with **text** and `code`",
                    "    ".repeat(depth)
                )
            })
            .collect::<Vec<_>>()
            .join("\n");
        let markdown = format!(
            "# Development guide\n\n{nested}\n\n| Kind | Value |\n| --- | --- |\n| List | Nested |\n\n```rust\nfn example() {{}}\n```"
        );
        let (document, window) =
            cx.add_window_view(|_, cx| DocumentEditor::new(cx, &markdown).scrollable_preview());
        window.run_until_parked();
        document.read_with(window, |editor, _| {
            assert!(editor.markdown().contains("Level 5"));
            assert!(editor.rendered_blocks.contains(&editor.blocks[1].id));
        });
        window.simulate_resize(gpui::size(px(700.), px(500.)));
        window.run_until_parked();
    }

    #[gpui::test]
    fn bounded_read_only_preview_culls_long_thinking_and_keeps_all_content(
        cx: &mut gpui::TestAppContext,
    ) {
        use super::*;
        let text = (0..150)
            .map(|index| format!("Paragraph {index} with **reasoning** and details."))
            .collect::<Vec<_>>()
            .join("\n\n");
        let (document, window) =
            cx.add_window_view(|_, cx| DocumentEditor::new(cx, &text).scrollable_preview());
        window.run_until_parked();
        document.update(window, |editor, cx| {
            assert!(editor.preview);
            assert!(editor.rendered_blocks.len() < editor.blocks.len() / 2);
            assert!(editor.scroll.max_offset().y > px(0.));
            editor.scroll.scroll_to_bottom();
            cx.notify();
        });
        window.run_until_parked();
        document.update(window, |editor, _| {
            assert!(editor.rendered_blocks.len() < editor.blocks.len() / 2);
            assert!(
                editor
                    .rendered_blocks
                    .contains(&editor.blocks.last().unwrap().id)
            );
            assert_eq!(editor.blocks.len(), 150);
        });
    }
    #[gpui::test]
    fn streaming_preview_follows_the_newest_paragraph_until_the_reader_scrolls_up(
        cx: &mut gpui::TestAppContext,
    ) {
        use super::*;
        struct Bounded(Entity<DocumentEditor>);
        impl Render for Bounded {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                div().w(px(600.)).h(px(240.)).child(self.0.clone())
            }
        }
        let paragraphs = |count: usize| {
            (0..count)
                .map(|index| format!("Paragraph {index} with **reasoning** and details."))
                .collect::<Vec<_>>()
                .join("\n\n")
        };
        let (preview, window) = cx.add_window_view(|_, cx| {
            Bounded(cx.new(|cx| {
                DocumentEditor::new(cx, &paragraphs(4))
                    .scrollable_preview()
                    .follow_preview_tail()
            }))
        });
        window.simulate_resize(gpui::size(px(700.), px(400.)));
        window.run_until_parked();
        let document = preview.read_with(window, |preview, _| preview.0.clone());
        for count in [12, 24, 36] {
            document.update(window, |editor, cx| {
                editor.sync_preview_markdown(paragraphs(count), cx);
            });
            window.run_until_parked();
            document.read_with(window, |editor, _| {
                assert!(
                    editor.scroll.max_offset().y > px(0.),
                    "content must overflow"
                );
                assert!(
                    editor.scroll.max_offset().y + editor.scroll.offset().y <= px(2.),
                    "streaming must keep the newest paragraph visible"
                );
            });
        }
        // Scrolling up detaches the tail follow instead of yanking the reader back.
        document.update(window, |editor, cx| {
            editor.scroll.set_offset(gpui::point(px(0.), px(-40.)));
            editor.sync_preview_markdown(paragraphs(48), cx);
        });
        window.run_until_parked();
        document.read_with(window, |editor, _| {
            assert!(
                editor.scroll.max_offset().y + editor.scroll.offset().y > px(2.),
                "a reader who scrolled up must stay put"
            );
        });
        // Returning to the end resumes following the newest line.
        document.update(window, |editor, cx| {
            editor.scroll.scroll_to_bottom();
            editor.sync_preview_markdown(paragraphs(60), cx);
        });
        window.run_until_parked();
        document.read_with(window, |editor, _| {
            assert!(editor.scroll.max_offset().y + editor.scroll.offset().y <= px(2.));
        });
    }

    #[gpui::test]
    fn read_only_preview_does_not_track_editing_hover(cx: &mut gpui::TestAppContext) {
        use super::*;
        let (document, window) = cx.add_window_view(|_, cx| {
            DocumentEditor::new(cx, "# Skill\n\nRead **instructions**.").scrollable_preview()
        });
        window.run_until_parked();
        let heading = document.read_with(window, |editor, _| {
            editor.scroll.bounds_for_item(0).unwrap()
        });
        window.simulate_event(gpui::MouseMoveEvent {
            position: heading.center(),
            ..Default::default()
        });
        window.run_until_parked();
        document.read_with(window, |editor, _| assert!(editor.hovered.is_none()));
    }

    #[gpui::test]
    fn embedded_markdown_uses_content_height_and_hides_document_chrome(
        cx: &mut gpui::TestAppContext,
    ) {
        use super::*;
        let (document, window) = cx.add_window_view(|_, cx| {
            DocumentEditor::new(cx, "# Heading\n\n**bold** and `code`\n\n- first\n- second")
                .embedded_preview()
        });
        window.run_until_parked();
        assert!(window.debug_bounds("glass-document-preview").is_some());
        assert!(window.debug_bounds("document-expand-toc").is_none());
        assert!(window.debug_bounds("append-document-block").is_none());
        let paper = window.debug_bounds("document-paper").unwrap();
        assert!(paper.size.height > px(50.) && paper.size.height < px(400.));
        document.update(window, |editor, _| {
            assert!(editor.is_preview());
            assert_eq!(editor.rendered_blocks.len(), editor.blocks.len());
            assert_eq!(editor.scroll.max_offset().y, px(0.));
        });
    }

    #[gpui::test]
    fn streamed_preview_reuses_completed_blocks_and_the_growing_rich_text(
        cx: &mut gpui::TestAppContext,
    ) {
        use super::*;
        let (document, window) = cx.add_window_view(|_, cx| {
            DocumentEditor::new(
                cx,
                "固定段落\n\n正在检查 [`src/main.rs`](glint-preview:test)",
            )
            .embedded_preview()
        });
        window.run_until_parked();
        let (blocks, first, growing) = document.read_with(window, |editor, _| {
            (
                editor
                    .blocks
                    .iter()
                    .map(|block| block.id)
                    .collect::<Vec<_>>(),
                editor.views[&editor.blocks[0].id].inline[0].entity_id(),
                editor.views[&editor.blocks[1].id].inline[0].entity_id(),
            )
        });
        for text in [
            "固定段落\n\n正在检查 [`src/main.rs`](glint-preview:test)，继续输出中文",
            "固定段落\n\n正在检查 [`src/main.rs`](glint-preview:test)，继续输出中文 **结果**\n\n```rust\nfn main() {",
            "固定段落\n\n正在检查 [`src/main.rs`](glint-preview:test)，继续输出中文 **结果**\n\n```rust\nfn main() {}\n```",
        ] {
            document.update(window, |editor, cx| editor.sync_preview_markdown(text, cx));
            window.run_until_parked();
            document.read_with(window, |editor, cx| {
                assert_eq!(editor.blocks[0].id, blocks[0]);
                assert_eq!(editor.blocks[1].id, blocks[1]);
                assert_eq!(editor.views[&blocks[0]].inline[0].entity_id(), first);
                assert_eq!(editor.views[&blocks[1]].inline[0].entity_id(), growing);
                assert!(
                    editor.views[&blocks[1]].inline[0]
                        .read(cx)
                        .content()
                        .contains("继续输出中文")
                );
            });
        }
    }

    #[gpui::test]
    fn block_popup_scroll_does_not_scroll_the_document(cx: &mut gpui::TestAppContext) {
        use super::*;
        let markdown = (0..80)
            .map(|i| format!("正文 {i}"))
            .collect::<Vec<_>>()
            .join("\n\n");
        let (document, window) = cx.add_window_view(|_, cx| DocumentEditor::new(cx, &markdown));
        document.update(window, |editor, cx| {
            editor.menu = Some(editor.blocks[0].id);
            editor.block_menu_submenu = Some(BlockMenuSubmenu::Cards);
            cx.notify();
        });
        window.run_until_parked();
        let popup = window
            .debug_bounds("document-block-submenu-cards-panel")
            .unwrap();
        let before = window.debug_bounds("document-block-card-metric").unwrap();
        let parent_offset = document.update(window, |editor, _| {
            assert!(editor.scroll.max_offset().y > px(0.));
            editor.scroll.offset()
        });
        for delta in [-80., -10000., -10000., 10000., 10000.] {
            window.simulate_event(gpui::ScrollWheelEvent {
                position: popup.center(),
                delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(delta))),
                ..Default::default()
            });
            window.run_until_parked();
            document.update(window, |editor, _| {
                assert_eq!(editor.scroll.offset(), parent_offset)
            });
            if delta == -80. {
                let after = window.debug_bounds("document-block-card-metric").unwrap();
                assert!(
                    after.top() < before.top(),
                    "menu must scroll: {before:?} -> {after:?}"
                );
            }
        }
    }

    #[gpui::test]
    fn unordered_continuations_align_with_numbered_items(cx: &mut gpui::TestAppContext) {
        use super::*;
        let markdown = "1. 先检查事件来源\n2. 再确认目标接口\n   - 验证鉴权\n   - 检查响应";
        let (document, window) = cx.add_window_view(|_, cx| DocumentEditor::new(cx, markdown));
        for preview in [false, true] {
            document.update(window, |editor, cx| editor.set_preview(preview, cx));
            window.run_until_parked();
            let number = window.debug_bounds("list-number-marker").unwrap();
            let bullet = window.debug_bounds("list-bullet-marker").unwrap();
            let number_text = window.debug_bounds("list-number-content").unwrap();
            let bullet_text = window.debug_bounds("list-bullet-content").unwrap();
            assert!(
                (number.left() - bullet.left()).abs() < px(1.),
                "number={number:?} bullet={bullet:?}"
            );
            assert!(
                (number_text.left() - bullet_text.left()).abs() < px(1.),
                "number={number_text:?} bullet={bullet_text:?}"
            );
            document.update(window, |editor, _| assert_eq!(editor.markdown(), markdown));
        }
    }

    #[cfg(feature = "mermaid")]
    #[gpui::test]
    fn mermaid_rendering_reserves_space_before_following_headings(cx: &mut gpui::TestAppContext) {
        use super::*;
        let source = "flowchart LR\n A[编写文档] --> B{包含图表}\n B --> C[完成]";
        let markdown = format!("```mermaid\n{source}\n```\n\n# 示例标题\n\n## 示例小节");
        let (document, window) = cx.add_window_view(|_, cx| DocumentEditor::new(cx, &markdown));
        window
            .executor()
            .advance_clock(std::time::Duration::from_millis(200));
        window.run_until_parked();
        for (width, preview) in [(1100., false), (500., false), (500., true), (1100., true)] {
            document.update(window, |editor, cx| editor.set_preview(preview, cx));
            window.simulate_resize(gpui::size(px(width), px(700.)));
            window.run_until_parked();
            window
                .executor()
                .advance_clock(std::time::Duration::from_millis(200));
            window.run_until_parked();
            let frame = window.debug_bounds("mermaid-frame").unwrap();
            let image = window
                .debug_bounds("mermaid-image")
                .unwrap_or_else(|| panic!("image missing: width={width} preview={preview}"));
            document.update(window, |editor, cx| {
                let diagram = editor.views[&editor.blocks[0].id].mermaid.as_ref().unwrap();
                assert!(
                    diagram.read(cx).svg().is_some(),
                    "diagram must finish rendering"
                );
                let diagram_bounds = editor.scroll.bounds_for_item(0).unwrap();
                let heading_bounds = editor.scroll.bounds_for_item(1).unwrap();
                let rendered =
                    super::super::mermaid::render_mermaid(source, editor.resolved_theme(cx))
                        .unwrap();
                assert!(
                    diagram_bounds.size.height >= px(rendered.height.min(480.) + 66.),
                    "diagram={diagram_bounds:?} svg height={}",
                    rendered.height
                );
                assert!(
                    heading_bounds.top() >= diagram_bounds.bottom() + px(10.),
                    "diagram={diagram_bounds:?} heading={heading_bounds:?}"
                );
                let heading_top = heading_bounds.top() + editor.scroll.offset().y;
                assert!(
                    heading_top >= frame.bottom(),
                    "frame={frame:?} heading={heading_bounds:?}"
                );
                assert!(
                    heading_top >= image.bottom(),
                    "image={image:?} heading={heading_bounds:?}"
                );
            });
        }
    }

    #[gpui::test]
    fn document_text_and_code_stay_inside_a_narrow_paper(cx: &mut gpui::TestAppContext) {
        use super::*;
        struct NarrowDocument(Entity<DocumentEditor>);
        impl Render for NarrowDocument {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                div().w(px(600.)).h(px(500.)).child(self.0.clone())
            }
        }
        let mut document = None;
        let (_, window) = cx.add_window_view(|_, cx| {
            let input = cx.new(|cx| DocumentEditor::new(cx,
                format!("| 第一列 | 第二列 | 第三列 | 第四列 | 第五列 |\n| --- | --- | --- | --- | --- |\n| 超长表格内容 | 内容 | 内容 | 内容 | 内容 |\n\n{}\n\n```rust\n{}\n```", "正文和 **关键词** ".repeat(100), "long_code_".repeat(100))));
            document = Some(input.clone());
            NarrowDocument(input)
        });
        document.unwrap().update(window, |editor, cx| {
            let paper = editor.scroll.bounds();
            assert!(paper.size.width <= px(600.));
            for (index, block) in editor.blocks.iter().enumerate() {
                let row = editor.scroll.bounds_for_item(index).unwrap();
                assert!(
                    row.right() <= paper.right() + px(1.),
                    "row={row:?} paper={paper:?}"
                );
                let view = &editor.views[&block.id];
                for leaf in &view.inline {
                    let (viewport, wrap, text) = leaf.read(cx).measured_widths();
                    assert!(
                        viewport <= row.size.width,
                        "viewport={viewport:?} row={row:?}"
                    );
                    assert_eq!(wrap, viewport);
                    assert!(
                        text <= viewport + px(1.),
                        "text={text:?} viewport={viewport:?}"
                    );
                }
                if block.kind() == DocumentBlockKind::Code {
                    assert!(view.source.read(cx).measured_widths().0 <= row.size.width);
                }
            }
        });
    }

    #[gpui::test]
    fn scroll_culling_keeps_heights_toc_targets_and_resize_measurements(
        cx: &mut gpui::TestAppContext,
    ) {
        use super::*;
        let markdown = (0..100)
            .map(|i| format!("## 标题 {i}\n\n正文 **关键词** {i}"))
            .collect::<Vec<_>>()
            .join("\n\n");
        let (document, window) =
            cx.add_window_view(|_, cx| DocumentEditor::new(cx, &markdown).title("文档标题", cx));
        let (cached, height) = document.update(window, |editor, _| {
            assert_eq!(editor.layout_measure_passes, 0);
            assert!(
                editor.rendered_blocks.len() < editor.blocks.len() / 2,
                "rendered={} total={} viewport={:?} last={:?}",
                editor.rendered_blocks.len(),
                editor.blocks.len(),
                editor.scroll.bounds(),
                editor.scroll.bounds_for_item(editor.blocks.len())
            );
            (
                editor.render_blocks[&editor.blocks[0].id].clone(),
                editor.scroll.max_offset().y,
            )
        });
        document.update(window, |editor, cx| {
            let index = editor.blocks.len() / 2;
            let id = editor.blocks[index].id;
            editor.reveal_block = Some(id);
            editor.scroll.scroll_to_top_of_item(index + 1);
            cx.notify();
        });
        window.run_until_parked();
        document.update(window, |editor, _| {
            assert!(Rc::ptr_eq(
                &cached,
                &editor.render_blocks[&editor.blocks[0].id]
            ));
            assert!((editor.scroll.max_offset().y - height).abs() < px(1.));
            let index = editor.blocks.len() / 2;
            assert!(editor.rendered_blocks.contains(&editor.blocks[index].id));
            let bounds = editor.scroll.bounds_for_item(index + 1).unwrap();
            assert!(
                (bounds.top() + editor.scroll.offset().y - editor.scroll.bounds().top()).abs()
                    < px(1.)
            );
        });
        window.simulate_resize(gpui::size(px(700.), px(500.)));
        window.run_until_parked();
        document.update(window, |editor, _| {
            assert_eq!(editor.layout_measure_passes, 0);
            assert_eq!(editor.layout_width, editor.scroll.bounds().size.width);
        });
        document.update(window, |editor, cx| {
            let first = editor.blocks[0].id;
            let last = editor.blocks.last().unwrap().id;
            editor.move_block(last, Some(first), cx);
        });
        window.run_until_parked();
        document.update(window, |editor, _| {
            assert_eq!(
                editor.render_order,
                editor.blocks.iter().map(|b| b.id).collect::<Vec<_>>()
            );
        });
    }

    #[gpui::test]
    fn search_decoration_survives_mode_theme_and_document_updates(cx: &mut gpui::TestAppContext) {
        use super::*;
        let markdown = "# 关键词\n\n**关键词**和[关键词](https://example.com)\n\n```rust\n// 关键词\n```\n\n| 关键词 | 列 |\n| --- | --- |\n| 关键词 | 内容 |";
        let (document, cx) =
            cx.add_window_view(|_, cx| DocumentEditor::new(cx, markdown).title("关键词标题", cx));
        document.update(cx, |editor, cx| {
            let original = editor.markdown();
            editor.set_search_query("关键词", cx);
            assert_eq!(editor.markdown(), original);
            assert!(editor.history.is_empty());
            assert_eq!(editor.search_query(), "关键词");
            assert!(
                editor
                    .views
                    .values()
                    .any(|view| !view.cell_editors.is_empty())
            );
            for view in editor.views.values() {
                for child in std::iter::once(&view.source)
                    .chain(&view.inline)
                    .chain(&view.cell_editors)
                {
                    assert_eq!(child.read(cx).search_query(), "关键词");
                }
            }
            editor.set_preview(true, cx);
            editor.set_theme(ThemePreset::FogWhite, cx);
            editor.set_markdown("重新加载关键词", cx);
            assert_eq!(editor.search_query(), "关键词");
            for view in editor.views.values() {
                for child in std::iter::once(&view.source).chain(&view.inline) {
                    assert_eq!(child.read(cx).search_query(), "关键词");
                }
            }
        });
        cx.run_until_parked();
        document.update(cx, |editor, cx| {
            editor.set_search_query("", cx);
            assert_eq!(editor.search_query(), "");
            assert_eq!(editor.markdown(), "重新加载关键词");
            for view in editor.views.values() {
                for child in std::iter::once(&view.source).chain(&view.inline) {
                    assert_eq!(child.read(cx).search_query(), "");
                }
            }
            editor.set_preview(false, cx);
        });
        cx.run_until_parked();
    }

    use super::{
        block_leaves, continue_list_item, empty_item_paragraph, find_task_mark, list_item_line,
    };

    #[cfg(feature = "mermaid")]
    #[test]
    fn mermaid_fences_preserve_source_and_find_nested_diagrams() {
        let source = "flowchart LR\n A[开始] --> B[结束]";
        let fence = super::md::fence("mermaid", source);
        assert_eq!(
            super::md::code(&fence),
            ("mermaid".into(), source.to_owned())
        );
        let nested = "> ```Mermaid\n> flowchart LR\n> A --> B\n> ```";
        let mut sources = std::collections::HashSet::new();
        super::collect_mermaid_sources(&super::md::nodes(nested), &mut sources);
        assert!(sources.contains("flowchart LR\nA --> B\n"));
        assert!(super::Command::Mermaid.sample().contains("```mermaid"));
    }

    #[test]
    fn task_marks_locate_the_character_inside_brackets() {
        let source = "- [x] a\n- [ ] b\n\n1. [ ] c\n* [X] d\n> - [ ] e\n";
        let marks: Vec<char> = (0..5)
            .map(|i| {
                let at = find_task_mark(source, i).expect("task mark");
                source[at..].chars().next().unwrap()
            })
            .collect();
        assert_eq!(marks, vec!['x', ' ', ' ', 'X', ' ']);
        assert_eq!(find_task_mark(source, 5), None);
    }

    #[test]
    fn enter_extends_lists_with_a_new_item() {
        let (markdown, leaf) = continue_list_item("- [x] 先检查", "").unwrap();
        assert_eq!(markdown, "- [x] 先检查\n- [ ] ");
        assert_eq!(leaf, 1);
        let (markdown, _) = continue_list_item("2. 再确认", "目标接口").unwrap();
        assert_eq!(markdown, "2. 再确认\n3. 目标接口");
        let (markdown, _) = continue_list_item("- a", "").unwrap();
        assert_eq!(markdown, "- a\n- ");
        let (markdown, _) = continue_list_item("10. a", "").unwrap();
        assert_eq!(markdown, "10. a\n11. ");
        let (markdown, _) = continue_list_item("- [ ] ", "").unwrap();
        assert_eq!(markdown, "- [ ] \n- [ ] ");
        assert!(continue_list_item("正文段落", "").is_none());
    }

    #[test]
    fn bare_items_get_editable_spans_and_lines() {
        let markdown = "- [x] a\n- [ ] \n- b\n";
        let leaves = block_leaves(markdown);
        assert_eq!(leaves.len(), 3);
        assert!(leaves[1].range.is_empty());
        let (start, end) = list_item_line(markdown, leaves[1].range.start).unwrap();
        assert_eq!(&markdown[start..end], "- [ ] ");
        assert!(list_item_line(markdown, 0).is_none());
    }
    #[test]
    fn empty_items_become_paragraphs_without_losing_neighbors() {
        for marker in ["- ", "* ", "+ ", "1. ", "- [ ] ", "- [x] ", "-"] {
            assert_eq!(
                empty_item_paragraph(marker, 0),
                Some((String::new(), String::new()))
            );
            let source = format!("{marker}\n- 后面");
            assert_eq!(
                empty_item_paragraph(&source, 0),
                Some((String::new(), "- 后面".into()))
            );
            let source = format!("- 前面\n{marker}");
            assert_eq!(
                empty_item_paragraph(&source, 1),
                Some(("- 前面".into(), String::new()))
            );
        }
        assert_eq!(
            empty_item_paragraph("- 前面\n- \n- 后面", 1),
            Some(("- 前面".into(), "- 后面".into()))
        );
        assert_eq!(empty_item_paragraph("- 有文字", 0), None);
    }

    #[test]
    fn bare_bullets_remain_editable_before_and_after_typing() {
        let mut source = "- 第一项\n- \n- ".to_owned();
        assert_eq!(block_leaves(&source).len(), 3);
        let range = block_leaves(&source)[1].range.clone();
        source.replace_range(range, "中文输入");
        let leaves = block_leaves(&source);
        assert_eq!(leaves.len(), 3);
        assert_eq!(leaves[1].source, "中文输入");
        assert!(leaves[2].source.is_empty());
        source.replace_range(leaves[1].range.clone(), "");
        assert_eq!(block_leaves(&source).len(), 3);
    }

    #[test]
    fn parser_offsets_exclude_code_and_literal_task_markers() {
        let source =
            "- 外层\n  ```text\n  - [ ] 假任务\n  - \n  ```\n- [ ] 真任务\n- [x]不是任务\n- ";
        let at = find_task_mark(source, 0).unwrap();
        assert_eq!(&source[at - 1..at + 3], "[ ] ");
        assert_eq!(find_task_mark(source, 1), None);
        let leaves = block_leaves(source);
        assert_eq!(leaves.len(), 4);
        assert_eq!(leaves[2].source, "[x]不是任务");
        assert!(leaves[3].source.is_empty());
    }

    #[test]
    fn splitting_an_item_preserves_following_items() {
        let (source, leaf) = continue_list_item("- 前面\n- 中", "文\n- 后面").unwrap();
        assert_eq!(source, "- 前面\n- 中\n- 文\n- 后面");
        assert_eq!(leaf, 2);
        assert_eq!(block_leaves(&source)[leaf].source, "文");
        assert!(continue_list_item("18446744073709551615. a", "").is_none());
    }
    fn blocks(sources: &[&str]) -> Vec<super::DocumentBlock> {
        sources
            .iter()
            .enumerate()
            .map(|(index, source)| super::DocumentBlock {
                id: index as u64 + 1,
                markdown: source.to_string(),
            })
            .collect()
    }
    fn point(block: u64, leaf: usize, offset: usize) -> super::TextPoint {
        super::TextPoint {
            block,
            part: super::TextPart::Inline(leaf),
            offset,
        }
    }
    #[test]
    fn cross_block_delete_keeps_unicode_and_inline_formats() {
        let source = blocks(&["# **中文**标题", "中间段落", "后面*保留*"]);
        let (result, caret) =
            super::delete_text_selection(&source, point(1, 0, 6), point(3, 0, 6)).unwrap();
        assert_eq!(result.len(), 1);
        let leaf = super::block_leaves(&result[0].markdown).remove(0);
        let text = super::rich_text::RichText::parse(&leaf.source);
        assert_eq!(text.text, "中文保留");
        assert_eq!(text.slice_markdown(0..6), "**中文**");
        assert_eq!(text.slice_markdown(6..12), "*保留*");
        assert_eq!(caret, Some(point(1, 0, 6)));
        assert_eq!(source.len(), 3); // Undo stores the untouched original snapshot.
        assert!(super::delete_text_selection(&source, point(1, 0, 1), point(3, 0, 6)).is_none());
    }
    #[test]
    fn full_document_delete_leaves_one_editable_paragraph() {
        let source = blocks(&["第一段", "---", "最后段"]);
        let (result, caret) =
            super::delete_text_selection(&source, point(1, 0, 0), point(3, 0, 9)).unwrap();
        assert_eq!(result, blocks(&[""]));
        assert_eq!(caret, Some(point(1, 0, 0)));
    }
    #[test]
    fn cross_item_delete_keeps_unselected_list_items() {
        let source = blocks(&["- [x] abcd\n- [ ] 中间\n- [ ] efgh\n- 后面"]);
        let (result, caret) =
            super::delete_text_selection(&source, point(1, 0, 2), point(1, 2, 2)).unwrap();
        assert_eq!(result[0].markdown, "- [x] abgh\n- 后面");
        assert_eq!(caret, Some(point(1, 0, 2)));
    }
    #[test]
    fn empty_endpoints_and_removed_leaf_restore_a_valid_caret() {
        let source = blocks(&["", "middle", "rest"]);
        let (result, caret) =
            super::delete_text_selection(&source, point(1, 0, 0), point(3, 0, 2)).unwrap();
        assert_eq!(result, blocks(&["st"]));
        assert_eq!(caret, Some(point(1, 0, 0)));
        let source = blocks(&["- ab\n- \n- cd"]);
        let (result, caret) =
            super::delete_text_selection(&source, point(1, 1, 0), point(1, 2, 2)).unwrap();
        assert_eq!(result[0].markdown, "- ab");
        assert_eq!(caret, Some(point(1, 0, 2)));
    }
    #[test]
    fn deleting_across_code_keeps_the_fence_and_language() {
        let source = blocks(&["before", "```rust\nlet a = 1;\nlet b = 2;\n```", "after"]);
        let end = super::TextPoint {
            block: 2,
            part: super::TextPart::Code,
            offset: 11,
        };
        let (result, _) = super::delete_text_selection(&source, point(1, 0, 3), end).unwrap();
        assert_eq!(result.len(), 3);
        assert_eq!(result[0].markdown, "bef");
        assert_eq!(
            super::md::code(&result[1].markdown),
            ("rust".into(), "let b = 2;".into())
        );
        assert_eq!(result[2].markdown, "after");
    }
    #[test]
    fn table_endpoints_keep_unselected_cells_and_alignment() {
        let source = blocks(&["| ab | cd |\n| :--- | ---: |\n| ef | gh |", "tail"]);
        let start = super::TextPoint {
            block: 1,
            part: super::TextPart::Cell(1),
            offset: 1,
        };
        let (result, _) = super::delete_text_selection(&source, start, point(2, 0, 2)).unwrap();
        let table = super::md::table(&result[0].markdown);
        assert_eq!(table.cells, vec![vec!["ab", "c"], vec!["", ""]]);
        assert_eq!(
            table.alignment,
            vec![
                pulldown_cmark::Alignment::Left,
                pulldown_cmark::Alignment::Right
            ]
        );
        assert_eq!(result[1].markdown, "il");
        let end = super::TextPoint {
            block: 1,
            part: super::TextPart::Cell(2),
            offset: 1,
        };
        let (result, _) = super::delete_text_selection(&source, start, end).unwrap();
        assert_eq!(
            super::md::table(&result[0].markdown).cells,
            vec![vec!["ab", "c"], vec!["f", "gh"]]
        );
    }
    #[test]
    fn cross_quote_leaf_delete_keeps_quoted_continuations() {
        let source = blocks(&["> first\n> second\n>\n> third\n> fourth"]);
        let (result, _) =
            super::delete_text_selection(&source, point(1, 0, 8), point(1, 1, 2)).unwrap();
        assert_eq!(result[0].markdown, "> first  \n> seird  \n> fourth");
        assert_eq!(result[0].kind(), super::DocumentBlockKind::Quote);
    }
    #[test]
    fn source_mode_fragments_use_raw_markdown_offsets() {
        let source = blocks(&["before", "```rust\ncode\n```"]);
        let end = super::TextPoint {
            block: 2,
            part: super::TextPart::Source,
            offset: 4,
        };
        let (result, _) = super::delete_text_selection(&source, point(1, 0, 2), end).unwrap();
        assert_eq!(result[1].markdown, "ust\ncode\n```");
    }
    #[test]
    fn joined_format_boundaries_keep_the_visible_text() {
        for (a, b) in [
            ("**left**", "**right**"),
            ("*left*", "*right*"),
            ("`left`", "`right`"),
            ("~~left~~", "~~right~~"),
        ] {
            let source = blocks(&[a, b]);
            let (result, _) =
                super::delete_text_selection(&source, point(1, 0, 2), point(2, 0, 2)).unwrap();
            let leaf = super::block_leaves(&result[0].markdown).remove(0);
            assert_eq!(
                super::rich_text::RichText::parse(&leaf.source).text,
                "leght",
                "{a} + {b}"
            );
        }
    }
    #[test]
    fn global_reference_links_use_visible_offsets_when_deleting() {
        let source = blocks(&[
            "keep [链接][target]",
            "[继续][target] tail",
            "[target]: https://example.com",
        ]);
        let (result, _) =
            super::delete_text_selection(&source, point(1, 0, 8), point(2, 0, 3)).unwrap();
        let references = super::md::references(
            &result
                .iter()
                .map(|b| b.markdown.as_str())
                .collect::<Vec<_>>()
                .join("\n\n"),
        );
        let leaf = super::block_leaves(&result[0].markdown).remove(0);
        let text = super::rich_text::RichText::parse(&format!("{}\n\n{references}", leaf.source));
        assert_eq!(text.text, "keep 链续 tail");
    }

    #[gpui::test]
    fn code_block_language_change_updates_markdown_fence(cx: &mut gpui::TestAppContext) {
        let (doc, window) =
            cx.add_window_view(|_, cx| super::DocumentEditor::new(cx, "```go\n{\"ok\":true}\n```"));
        window.simulate_resize(gpui::size(gpui::px(800.), gpui::px(500.)));
        window.run_until_parked();
        let id = doc.read_with(window, |doc, _| doc.blocks[0].id);
        let code = doc.read_with(window, |doc, _| doc.views[&id].source.clone());
        code.update(window, |code, cx| {
            code.set_language("json", cx);
            cx.emit(super::CodeCardEvent::LanguageChanged("json".into()));
        });
        window.run_until_parked();
        doc.read_with(window, |doc, _| {
            assert_eq!(doc.markdown(), "```json\n{\"ok\":true}\n```");
        });
    }

    #[gpui::test]
    fn sync_preview_markdown_keeps_table_quote_and_suffix_views_mounted(
        cx: &mut gpui::TestAppContext,
    ) {
        let initial =
            "# 标题\n\n> 引用一段话\n\n| 列一 | 列二 |\n| --- | --- |\n| A | B |\n\n结尾段落";
        let (doc, window) = cx
            .add_window_view(|_, cx| super::DocumentEditor::new(cx, initial).scrollable_preview());
        window.simulate_resize(gpui::size(gpui::px(800.), gpui::px(600.)));
        window.run_until_parked();
        let (quote_id, table_id, tail_id, quote_inline_id, table_entity_id, tail_inline_id) = doc
            .read_with(window, |doc, _| {
                let q = doc.blocks[1].id;
                let t = doc.blocks[2].id;
                let e = doc.blocks[3].id;
                (
                    q,
                    t,
                    e,
                    doc.views[&q].inline[0].entity_id(),
                    doc.views[&t].table.as_ref().unwrap().entity_id(),
                    doc.views[&e].inline[0].entity_id(),
                )
            });

        let edited_cell =
            "# 标题\n\n> 引用两段话\n\n| 列一 | 列二 |\n| --- | --- |\n| A2 | B |\n\n结尾段落";
        doc.update(window, |doc, cx| doc.sync_preview_markdown(edited_cell, cx));
        window.run_until_parked();
        doc.read_with(window, |doc, _| {
            assert_eq!(doc.blocks[1].id, quote_id);
            assert_eq!(doc.blocks[2].id, table_id);
            assert_eq!(doc.blocks[3].id, tail_id);
            assert_eq!(doc.views[&quote_id].inline[0].entity_id(), quote_inline_id);
            assert_eq!(
                doc.views[&table_id].table.as_ref().unwrap().entity_id(),
                table_entity_id
            );
            assert_eq!(doc.views[&tail_id].inline[0].entity_id(), tail_inline_id);
        });

        let inserted = "# 标题\n\n插入新段落\n\n> 引用两段话\n\n| 列一 | 列二 |\n| --- | --- |\n| A2 | B |\n\n结尾段落";
        doc.update(window, |doc, cx| doc.sync_preview_markdown(inserted, cx));
        window.run_until_parked();
        doc.read_with(window, |doc, _| {
            assert_eq!(doc.blocks.len(), 5);
            assert_eq!(doc.blocks[2].id, quote_id);
            assert_eq!(doc.blocks[3].id, table_id);
            assert_eq!(doc.blocks[4].id, tail_id);
            assert_eq!(
                doc.views[&table_id].table.as_ref().unwrap().entity_id(),
                table_entity_id
            );
            assert_eq!(doc.views[&tail_id].inline[0].entity_id(), tail_inline_id);
        });
    }

    #[gpui::test]
    fn sync_preview_markdown_appends_list_items_and_table_rows_incrementally(
        cx: &mut gpui::TestAppContext,
    ) {
        let initial = "- 第一项\n\n| 列一 | 列二 |\n| --- | --- |\n| R1C1 | R1C2 |";
        let (doc, window) = cx
            .add_window_view(|_, cx| super::DocumentEditor::new(cx, initial).scrollable_preview());
        window.simulate_resize(gpui::size(gpui::px(800.), gpui::px(600.)));
        window.run_until_parked();
        let (list_id, table_id, first_item_id, table_entity_id, header_cell_id, row1_cell_id) = doc
            .read_with(window, |doc, _| {
                let l = doc.blocks[0].id;
                let t = doc.blocks[1].id;
                (
                    l,
                    t,
                    doc.views[&l].inline[0].entity_id(),
                    doc.views[&t].table.as_ref().unwrap().entity_id(),
                    doc.views[&t].cell_editors[0].entity_id(),
                    doc.views[&t].cell_editors[2].entity_id(),
                )
            });

        let streamed = "- 第一项\n- 第二项\n\n| 列一 | 列二 |\n| --- | --- |\n| R1C1 | R1C2 |\n| R2C1 | R2C2 |";
        doc.update(window, |doc, cx| doc.sync_preview_markdown(streamed, cx));
        window.run_until_parked();
        doc.read_with(window, |doc, cx| {
            assert_eq!(doc.blocks[0].id, list_id);
            assert_eq!(doc.blocks[1].id, table_id);
            assert_eq!(doc.views[&list_id].inline.len(), 2);
            assert_eq!(doc.views[&list_id].inline[0].entity_id(), first_item_id);
            assert_eq!(
                doc.views[&table_id].table.as_ref().unwrap().entity_id(),
                table_entity_id
            );
            assert_eq!(doc.views[&table_id].cell_editors.len(), 6);
            assert_eq!(
                doc.views[&table_id].cell_editors[0].entity_id(),
                header_cell_id
            );
            assert_eq!(
                doc.views[&table_id].cell_editors[2].entity_id(),
                row1_cell_id
            );
            assert_eq!(
                doc.views[&table_id].cell_editors[4].read(cx).content(),
                "R2C1"
            );
            assert_eq!(
                doc.views[&table_id].cell_editors[5].read(cx).content(),
                "R2C2"
            );
        });
    }

    #[test]
    fn table_column_layouts_adapt_to_content_and_visible_link_labels() {
        let mixed = vec![
            vec![
                "勾选".into(),
                "Excel 行".into(),
                "用例".into(),
                "QN 场景".into(),
                "状态".into(),
            ],
            vec![
                "[x]".into(),
                "19".into(),
                "Open V7 上传-机器人允许上传并完成文件管控策略校验".into(),
                "212572".into(),
                "通过".into(),
            ],
        ];
        let layouts = super::table_column_layouts(&mixed);
        assert_eq!(layouts.len(), 5);
        for idx in [0, 1, 3, 4] {
            assert_eq!(layouts[idx].1, 0.0, "column {idx} should stay fixed");
            assert!(
                layouts[idx].0 < 110.0,
                "column {idx} width={}",
                layouts[idx].0
            );
        }
        assert!(layouts[2].1 > 0.0, "long column should be flexible");

        let linked = vec![
            vec!["序号".into(), "链接".into(), "描述".into()],
            vec![
                "1".into(),
                "[详情](https://example.com/very/long/path/that/should/not/widen/this/column)"
                    .into(),
                "这是一段较长的描述内容，需要更多横向展示空间".into(),
            ],
        ];
        let linked_layouts = super::table_column_layouts(&linked);
        assert_eq!(linked_layouts[1].1, 0.0);
        assert!(linked_layouts[1].0 < 110.0);
        assert!(linked_layouts[2].1 > 0.0);

        let equal_short = vec![
            vec!["名称".into(), "说明".into()],
            vec!["甲乙".into(), "丙丁".into()],
        ];
        let equal_layouts = super::table_column_layouts(&equal_short);
        assert_eq!(equal_layouts[0], equal_layouts[1]);
        assert!(equal_layouts[0].1 > 0.0);

        let tiny_and_medium = vec![
            vec!["ID".into(), "标题".into()],
            vec!["1".into(), "应用文件上传下载".into()],
        ];
        let tiny_layouts = super::table_column_layouts(&tiny_and_medium);
        assert_eq!(tiny_layouts[0].1, 0.0);
        assert!(tiny_layouts[1].1 > 0.0);
    }

    #[gpui::test]
    fn markdown_table_preview_sizes_columns_adaptively_and_updates_in_place(
        cx: &mut gpui::TestAppContext,
    ) {
        let initial = "| 勾选 | Excel 行 | 用例 | QN 场景 | 状态 |\n| --- | --- | --- | --- | --- |\n| [x] | 19 | Open V7 上传-机器人允许上传且触发安全管控校验 | 212572 | 通过 |";
        let (doc, window) = cx
            .add_window_view(|_, cx| super::DocumentEditor::new(cx, initial).scrollable_preview());
        window.simulate_resize(gpui::size(gpui::px(820.), gpui::px(600.)));
        window.run_until_parked();

        let table_bounds = window.debug_bounds("data-table").unwrap();
        let c0 = window.debug_bounds("table-header-cell-0").unwrap();
        let c1 = window.debug_bounds("table-header-cell-1").unwrap();
        let c2 = window.debug_bounds("table-header-cell-2").unwrap();
        let c3 = window.debug_bounds("table-header-cell-3").unwrap();
        let c4 = window.debug_bounds("table-header-cell-4").unwrap();
        assert!(c0.size.width < gpui::px(110.), "c0={:?}", c0.size.width);
        assert!(c1.size.width < gpui::px(110.), "c1={:?}", c1.size.width);
        assert!(c3.size.width < gpui::px(110.), "c3={:?}", c3.size.width);
        assert!(c2.size.width > gpui::px(200.), "c2={:?}", c2.size.width);
        assert!(c4.right() <= table_bounds.right());

        let table_entity_id = doc.read_with(window, |doc, _| {
            let block_id = doc.blocks[0].id;
            doc.views[&block_id].table.as_ref().unwrap().entity_id()
        });

        let updated = "| 勾选 | Excel 行 | 用例 | QN 场景 | 状态 |\n| --- | --- | --- | --- | --- |\n| [x] | 19 | Open V7 上传-机器人允许上传且触发安全管控校验 | 212572 | 阻塞原因：等待私网环境权限策略同步完成后再重新验证结果 |";
        doc.update(window, |doc, cx| doc.sync_preview_markdown(updated, cx));
        window.run_until_parked();

        let after_id = doc.read_with(window, |doc, _| {
            let block_id = doc.blocks[0].id;
            doc.views[&block_id].table.as_ref().unwrap().entity_id()
        });
        assert_eq!(after_id, table_entity_id);
        let c4_after = window.debug_bounds("table-header-cell-4").unwrap();
        assert!(
            c4_after.size.width > c4.size.width + gpui::px(40.),
            "before={:?}, after={:?}",
            c4.size.width,
            c4_after.size.width
        );
    }

    #[gpui::test]
    fn floating_toc_expands_on_hover_pins_and_hides_without_headings(
        cx: &mut gpui::TestAppContext,
    ) {
        let markdown = "# Changelog\n\n## Unreleased\n\nBody\n\n## 0.1.3\n\nMore\n";
        let (doc, window) = cx.add_window_view(|_, cx| {
            super::DocumentEditor::new(cx, markdown).toc_style(super::DocumentTocStyle::Floating)
        });
        window.simulate_resize(gpui::size(gpui::px(900.), gpui::px(600.)));
        window.run_until_parked();

        let rail = window
            .debug_bounds("document-floating-toc-rail")
            .expect("floating TOC rail should render when unhovered");
        assert!(
            window
                .debug_bounds("document-floating-toc-popover")
                .is_none()
        );
        assert!(window.debug_bounds("document-expand-toc").is_none());

        window.simulate_mouse_move(rail.center(), None, Default::default());
        window.run_until_parked();
        let pin = window
            .debug_bounds("document-floating-toc-pin")
            .expect("hovering floating TOC rail should open popover with pin button");
        assert!(
            window
                .debug_bounds("document-floating-toc-popover")
                .is_some()
        );
        assert!(
            window
                .debug_bounds("document-floating-toc-docked")
                .is_none()
        );
        assert!(window.debug_bounds("document-floating-toc-rail").is_none());

        // Pin open — transitions to docked left sidebar next to paper.
        window.simulate_click(pin.center(), Default::default());
        window.run_until_parked();
        let docked = window
            .debug_bounds("document-floating-toc-docked")
            .expect("pinning floating TOC should switch to docked sidebar");
        assert!(
            window
                .debug_bounds("document-floating-toc-popover")
                .is_none()
        );
        assert!(window.debug_bounds("document-floating-toc-rail").is_none());
        let paper = window.debug_bounds("document-paper").unwrap();
        assert!(
            paper.left() >= docked.right() - gpui::px(1.),
            "paper ({:?}) must sit to the right of docked TOC ({:?})",
            paper.left(),
            docked.right()
        );

        // Moving pointer away keeps docked sidebar visible.
        window.simulate_mouse_move(
            gpui::point(gpui::px(700.), gpui::px(500.)),
            None,
            Default::default(),
        );
        window.run_until_parked();
        assert!(
            window
                .debug_bounds("document-floating-toc-docked")
                .is_some(),
            "docked floating TOC must stay open when unhovered"
        );

        // Unpin — collapses back to floating rail.
        let pin = window.debug_bounds("document-floating-toc-pin").unwrap();
        window.simulate_click(pin.center(), Default::default());
        window.run_until_parked();
        assert!(
            window
                .debug_bounds("document-floating-toc-docked")
                .is_none()
        );
        assert!(window.debug_bounds("document-floating-toc-rail").is_some());
        assert!(
            window
                .debug_bounds("document-floating-toc-popover")
                .is_none()
        );

        // Document without headings hides all floating TOC elements.
        doc.update(window, |doc, cx| doc.set_markdown("Just a paragraph", cx));
        window.run_until_parked();
        assert!(window.debug_bounds("document-floating-toc").is_none());
        assert!(
            window
                .debug_bounds("document-floating-toc-docked")
                .is_none()
        );
    }

    #[gpui::test]
    fn preview_context_menu_switches_content_width_from_submenu(cx: &mut gpui::TestAppContext) {
        use gpui::AppContext as _;
        let parsed = super::PreparedFilePreview::parse("# Title\n\nBody paragraph text.");
        let (doc, window) =
            cx.add_window_view(|_, cx| super::DocumentEditor::file_preview(cx, parsed));
        let changed_widths = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let changed_tocs = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let recorded_widths = changed_widths.clone();
        let recorded_tocs = changed_tocs.clone();
        let _observer = window.new(|cx: &mut gpui::Context<()>| {
            cx.subscribe(&doc, move |_, _, event: &super::DocumentEvent, _| match event {
                super::DocumentEvent::ContentWidthChanged(width) => {
                    recorded_widths.borrow_mut().push(*width);
                }
                super::DocumentEvent::TocStyleChanged(style) => {
                    recorded_tocs.borrow_mut().push(*style);
                }
                _ => {}
            })
            .detach();
        });
        window.simulate_resize(gpui::size(gpui::px(1400.), gpui::px(800.)));
        window.run_until_parked();

        // Default Classic TOC starts collapsed with the expand button in file preview mode.
        let expand_toc = window
            .debug_bounds("document-expand-toc")
            .expect("classic TOC expand button should render by default in markdown file preview");
        window.simulate_click(expand_toc.center(), gpui::Modifiers::default());
        window.run_until_parked();
        assert!(
            window.debug_bounds("document-collapse-toc").is_some(),
            "classic TOC panel should expand on click"
        );

        let preview_bounds = window
            .debug_bounds("glass-document-scroll-preview")
            .expect("preview should render");
        window.simulate_mouse_down(
            preview_bounds.center(),
            gpui::MouseButton::Right,
            gpui::Modifiers::default(),
        );
        window.run_until_parked();

        let trigger = window
            .debug_bounds("document-context-width-trigger")
            .expect("width trigger should render");
        window.simulate_click(trigger.center(), gpui::Modifiers::default());
        window.run_until_parked();

        let wide_item = window
            .debug_bounds("document-width-wide")
            .expect("wide submenu item should render");
        window.simulate_click(wide_item.center(), gpui::Modifiers::default());
        window.run_until_parked();

        doc.read_with(window, |doc, _| {
            assert_eq!(doc.content_width_mode(), super::DocumentContentWidth::Wide);
        });
        assert_eq!(
            *changed_widths.borrow(),
            vec![super::DocumentContentWidth::Wide]
        );

        // Switch TOC style to Floating via right-click context menu.
        let preview_bounds = window
            .debug_bounds("glass-document-scroll-preview")
            .expect("preview should render");
        window.simulate_mouse_down(
            preview_bounds.center(),
            gpui::MouseButton::Right,
            gpui::Modifiers::default(),
        );
        window.run_until_parked();

        let toc_trigger = window
            .debug_bounds("document-context-toc-trigger")
            .expect("toc style trigger should render");
        window.simulate_click(toc_trigger.center(), gpui::Modifiers::default());
        window.run_until_parked();

        let floating_item = window
            .debug_bounds("document-toc-style-floating")
            .expect("floating toc submenu item should render");
        window.simulate_click(floating_item.center(), gpui::Modifiers::default());
        window.run_until_parked();

        doc.read_with(window, |doc, _| {
            assert_eq!(doc.toc_style_mode(), super::DocumentTocStyle::Floating);
        });
        assert!(
            window.debug_bounds("document-floating-toc-rail").is_some(),
            "floating TOC outline rail should render after switching to Floating"
        );
        assert_eq!(
            *changed_tocs.borrow(),
            vec![super::DocumentTocStyle::Floating]
        );
    }

    #[gpui::test]
    fn floating_toc_rail_keeps_bars_visible_for_many_headings(cx: &mut gpui::TestAppContext) {
        assert_eq!(super::floating_toc_rail_window(10, Some(3), 36), 0..10);
        assert_eq!(super::floating_toc_rail_window(100, Some(0), 36), 0..36);
        assert_eq!(super::floating_toc_rail_window(100, Some(50), 36), 32..68);
        assert_eq!(super::floating_toc_rail_window(100, Some(95), 36), 64..100);

        let mut source = String::from("---\nkind: spec\nstatus: draft\n---\n\n");
        for i in 1..=80 {
            source.push_str(&format!("## Section {i}\n\nParagraph {i}.\n\n"));
        }
        let parsed = super::PreparedFilePreview::parse(&source);
        assert!(
            parsed
                .rendered
                .iter()
                .all(|block| !block.label.contains('\n') && !block.label.contains('\r')),
            "TOC labels must be normalized to a single line"
        );

        let (doc, window) = cx.add_window_view(|_, cx| {
            super::DocumentEditor::file_preview(cx, parsed)
                .toc_style(super::DocumentTocStyle::Floating)
        });
        window.simulate_resize(gpui::size(gpui::px(1200.), gpui::px(800.)));
        window.run_until_parked();

        let rail = window
            .debug_bounds("document-floating-toc-rail")
            .expect("floating TOC rail should render");
        let bar = window
            .debug_bounds("document-floating-toc-rail-bar")
            .expect("floating TOC rail bar should render");
        assert!(
            bar.size.height >= gpui::px(2.),
            "rail bar must not shrink to 0px when there are many headings: rail={rail:?} bar={bar:?}"
        );
        assert!(
            rail.size.height <= gpui::px(360.5),
            "rail should fit cleanly inside max height: rail={rail:?}"
        );
        drop(doc);
    }

    #[test]
    fn enter_markdown_shortcuts_parse_typora_block_syntax() {
        use super::*;

        // Headings: ### + Enter (RichText escaped) -> empty H3 heading ready for typing
        assert_eq!(
            match_enter_markdown_shortcut(r"\#\#\#", ""),
            Some(MarkdownShortcut::Convert {
                markdown: "### ".to_owned(),
                focus_leaf: Some(0),
                cursor: Some(0),
            })
        );
        // Heading with title + Enter -> H2 heading + next paragraph
        assert_eq!(
            match_enter_markdown_shortcut(r"\#\# **架构**", "后续"),
            Some(MarkdownShortcut::ConvertAndInsertAfter {
                markdown: "## **架构**".to_owned(),
                next_markdown: "后续".to_owned(),
            })
        );
        // Explicitly typed `\#` (serialized as `\\\#`) must not trigger heading
        assert_eq!(match_enter_markdown_shortcut(r"\\\#", ""), None);
        // `#tag` without space must not trigger heading
        assert_eq!(match_enter_markdown_shortcut(r"\#tag", ""), None);

        // Code fences: ```json + Enter -> JSON fenced code block
        assert_eq!(
            match_enter_markdown_shortcut(r"\`\`\`json", ""),
            Some(MarkdownShortcut::Convert {
                markdown: "```json\n\n```".to_owned(),
                focus_leaf: None,
                cursor: Some(0),
            })
        );
        assert_eq!(
            match_enter_markdown_shortcut(r"\`\`\`", ""),
            Some(MarkdownShortcut::Convert {
                markdown: "```\n\n```".to_owned(),
                focus_leaf: None,
                cursor: Some(0),
            })
        );
        assert_eq!(
            match_enter_markdown_shortcut(r"\~\~\~rust", ""),
            Some(MarkdownShortcut::Convert {
                markdown: "```rust\n\n```".to_owned(),
                focus_leaf: None,
                cursor: Some(0),
            })
        );

        // Dividers
        assert_eq!(
            match_enter_markdown_shortcut("---", ""),
            Some(MarkdownShortcut::ConvertAndInsertAfter {
                markdown: "---".to_owned(),
                next_markdown: String::new(),
            })
        );
        assert_eq!(
            match_enter_markdown_shortcut(r"\*\*\*", ""),
            Some(MarkdownShortcut::ConvertAndInsertAfter {
                markdown: "***".to_owned(),
                next_markdown: String::new(),
            })
        );

        // Quote, lists, tasks, tables
        assert_eq!(
            match_enter_markdown_shortcut(r"\>", ""),
            Some(MarkdownShortcut::Convert {
                markdown: "> ".to_owned(),
                focus_leaf: Some(0),
                cursor: Some(0),
            })
        );
        assert_eq!(
            match_enter_markdown_shortcut("-", ""),
            Some(MarkdownShortcut::Convert {
                markdown: "- ".to_owned(),
                focus_leaf: Some(0),
                cursor: Some(0),
            })
        );
        assert_eq!(
            match_enter_markdown_shortcut("1.", ""),
            Some(MarkdownShortcut::Convert {
                markdown: "1. ".to_owned(),
                focus_leaf: Some(0),
                cursor: Some(0),
            })
        );
        assert_eq!(
            match_enter_markdown_shortcut(r"- \[ \]", ""),
            Some(MarkdownShortcut::Convert {
                markdown: "- [ ] ".to_owned(),
                focus_leaf: Some(0),
                cursor: Some(0),
            })
        );
        assert_eq!(
            match_enter_markdown_shortcut("| 名称 | 说明 |", ""),
            Some(MarkdownShortcut::Convert {
                markdown: "| 名称 | 说明 |\n| --- | --- |\n|  |  |".to_owned(),
                focus_leaf: Some(2),
                cursor: Some(0),
            })
        );
    }

    #[test]
    fn space_markdown_shortcuts_and_empty_leaves_work() {
        use super::*;

        assert_eq!(
            match_space_markdown_shortcut(r"\#\#\# **标题**"),
            Some("### **标题**".to_owned())
        );
        assert_eq!(
            match_space_markdown_shortcut(r"\> "),
            Some("> ".to_owned())
        );
        assert_eq!(match_space_markdown_shortcut("- "), Some("- ".to_owned()));
        assert_eq!(match_space_markdown_shortcut("1. "), Some("1. ".to_owned()));
        assert_eq!(
            match_space_markdown_shortcut(r"- \[ \] 待办"),
            Some("- [ ] 待办".to_owned())
        );
        assert_eq!(match_space_markdown_shortcut(r"\\\# "), None);
        assert_eq!(
            match_list_item_task_shortcut("- ", r"\[ \] 任务"),
            Some("[ ] 任务".to_owned())
        );

        // Empty heading and empty quote must expose an editable zero-width leaf.
        let heading_leaves = block_leaves("### ");
        assert_eq!(heading_leaves.len(), 1);
        assert_eq!(heading_leaves[0].range, 4..4);

        let quote_leaves = block_leaves("> ");
        assert_eq!(quote_leaves.len(), 1);
        assert_eq!(quote_leaves[0].range, 2..2);

        assert_eq!(unwrap_heading_markdown("### 标题"), Some("标题".to_owned()));
        assert_eq!(unwrap_heading_markdown("### "), Some(String::new()));
    }

    #[gpui::test]
    fn document_editor_converts_markdown_shortcuts_on_enter_space_and_backspace(
        cx: &mut gpui::TestAppContext,
    ) {
        use super::*;

        let (document, window) = cx.add_window_view(|_, cx| DocumentEditor::new(cx, ""));
        document.update(window, |editor, cx| {
            let id = editor.blocks[0].id;
            editor.activate(id, cx);

            // 1. Typing `###` then Enter converts paragraph into an editable H3 heading.
            editor.inline_event(id, 0, &CodeCardEvent::Changed(r"\#\#\#".into()), cx);
            editor.inline_event(
                id,
                0,
                &CodeCardEvent::Split {
                    before: r"\#\#\#".to_owned(),
                    after: String::new(),
                },
                cx,
            );
            assert_eq!(editor.blocks.len(), 1);
            assert_eq!(editor.blocks[0].markdown, "### ");
            assert_eq!(editor.blocks[0].kind(), DocumentBlockKind::Heading(3));
            assert_eq!(editor.views[&id].inline.len(), 1);

            // Typing into the empty H3 heading appends cleanly after `### `.
            editor.inline_event(id, 0, &CodeCardEvent::Changed("概述".into()), cx);
            assert_eq!(editor.blocks[0].markdown, "### 概述");

            // Backspace at offset 0 of a heading unwraps it back to a plain paragraph.
            editor.inline_event(id, 0, &CodeCardEvent::MergePrevious, cx);
            assert_eq!(editor.blocks[0].markdown, "概述");
            assert_eq!(editor.blocks[0].kind(), DocumentBlockKind::Paragraph);

            // 2. Typing ```json then Enter converts paragraph into a JSON code block.
            editor.inline_event(id, 0, &CodeCardEvent::Changed(r"\`\`\`json".into()), cx);
            editor.inline_event(
                id,
                0,
                &CodeCardEvent::Split {
                    before: r"\`\`\`json".to_owned(),
                    after: String::new(),
                },
                cx,
            );
            assert_eq!(editor.blocks[0].kind(), DocumentBlockKind::Code);
            assert_eq!(editor.blocks[0].markdown, "```json\n\n```");
            assert!(editor.views[&id].mode.0);

            // 3. Space shortcut in a new block: `- ` -> List, then `[ ] ` -> Task list.
            editor.insert_after(id, "", cx);
            let list_id = editor.blocks[1].id;
            editor.inline_event(list_id, 0, &CodeCardEvent::Changed("- ".into()), cx);
            assert_eq!(editor.blocks[1].kind(), DocumentBlockKind::List);
            assert_eq!(editor.blocks[1].markdown, "- ");

            editor.inline_event(list_id, 0, &CodeCardEvent::Changed(r"\[ \] ".into()), cx);
            assert_eq!(editor.blocks[1].markdown, "- [ ] ");

            // 4. Typing `---` then Enter creates a Divider + new paragraph below.
            editor.insert_after(list_id, "", cx);
            let rule_id = editor.blocks[2].id;
            editor.inline_event(rule_id, 0, &CodeCardEvent::Changed("-".into()), cx);
            editor.inline_event(rule_id, 0, &CodeCardEvent::Changed("--".into()), cx);
            editor.inline_event(rule_id, 0, &CodeCardEvent::Changed("---".into()), cx);
            editor.inline_event(
                rule_id,
                0,
                &CodeCardEvent::Split {
                    before: "---".to_owned(),
                    after: String::new(),
                },
                cx,
            );
            assert_eq!(editor.blocks[2].kind(), DocumentBlockKind::Divider);
            assert_eq!(editor.blocks[2].markdown, "---");
            assert_eq!(editor.blocks.len(), 4);
            assert_eq!(editor.blocks[3].kind(), DocumentBlockKind::Paragraph);
        });
    }

    #[gpui::test]
    fn block_action_menu_converges_conversions_and_insert_into_submenus(
        cx: &mut gpui::TestAppContext,
    ) {
        let (doc, window) =
            cx.add_window_view(|_, cx| super::DocumentEditor::new(cx, "Hello paragraph"));
        window.simulate_resize(gpui::size(gpui::px(1200.), gpui::px(800.)));
        window.run_until_parked();

        let block_id = doc.read_with(window, |doc, _| doc.blocks[0].id);

        // 1. Open block action menu -> Paragraph submenu -> H3.
        doc.update(window, |editor, cx| {
            editor.menu = Some(block_id);
            editor.block_menu_submenu = None;
            cx.notify();
        });
        window.run_until_parked();

        let paragraph_trigger = window
            .debug_bounds("document-block-submenu-paragraph")
            .expect("paragraph submenu trigger should render");
        window.simulate_click(paragraph_trigger.center(), gpui::Modifiers::default());
        window.run_until_parked();

        let h3_item = window
            .debug_bounds("document-block-heading-3")
            .expect("H3 item should render in paragraph submenu");
        window.simulate_click(h3_item.center(), gpui::Modifiers::default());
        window.run_until_parked();

        doc.read_with(window, |doc, _| {
            assert_eq!(doc.blocks[0].kind(), super::DocumentBlockKind::Heading(3));
            assert_eq!(doc.blocks[0].markdown, "### Hello paragraph");
            assert!(doc.menu.is_none());
        });

        // 2. Open block action menu -> Convert submenu -> Quote.
        doc.update(window, |editor, cx| {
            editor.menu = Some(block_id);
            editor.block_menu_submenu = None;
            cx.notify();
        });
        window.run_until_parked();

        let convert_trigger = window
            .debug_bounds("document-block-submenu-convert")
            .expect("convert submenu trigger should render");
        window.simulate_click(convert_trigger.center(), gpui::Modifiers::default());
        window.run_until_parked();

        let quote_item = window
            .debug_bounds("document-block-convert-quote")
            .expect("quote item should render in convert submenu");
        window.simulate_click(quote_item.center(), gpui::Modifiers::default());
        window.run_until_parked();

        doc.read_with(window, |doc, _| {
            assert_eq!(doc.blocks[0].kind(), super::DocumentBlockKind::Quote);
        });

        // 3. Open block action menu -> Insert submenu -> Code block.
        doc.update(window, |editor, cx| {
            editor.menu = Some(block_id);
            editor.block_menu_submenu = None;
            cx.notify();
        });
        window.run_until_parked();

        let insert_trigger = window
            .debug_bounds("document-block-submenu-insert")
            .expect("insert submenu trigger should render");
        window.simulate_click(insert_trigger.center(), gpui::Modifiers::default());
        window.run_until_parked();

        let insert_code = window
            .debug_bounds("document-block-insert-code")
            .expect("code item should render in insert submenu");
        window.simulate_click(insert_code.center(), gpui::Modifiers::default());
        window.run_until_parked();

        doc.read_with(window, |doc, _| {
            assert_eq!(doc.blocks.len(), 2);
            assert_eq!(doc.blocks[1].kind(), super::DocumentBlockKind::Code);
        });
    }

    #[gpui::test]
    fn web_link_icons_builder_rebuilds_initial_and_streamed_preview_views(
        cx: &mut gpui::TestAppContext,
    ) {
        use super::*;
        use gpui::{px, size};

        let (doc, window) = cx.add_window_view(|_, cx| {
            DocumentEditor::new(cx, "- 参考（[新浪](https://news.sina.com.cn)）。")
                .web_link_icons(true)
                .embedded_preview()
        });
        window.simulate_resize(size(px(640.), px(320.)));
        window.run_until_parked();

        doc.read_with(window, |doc, cx| {
            let block_id = doc.blocks[0].id;
            let inline = &doc.views[&block_id].inline;
            let slot = inline
                .iter()
                .find_map(|card| {
                    card.read(cx)
                        .web_link_icon_slot_for_test("https://news.sina.com.cn")
                })
                .expect("initial markdown link should be rendered in an inline CodeCard");
            assert!(slot.0, "CodeCard.web_link_icons should be enabled");
            assert!(slot.1, "RichText.has_web_link_icons should be enabled");
            assert!(slot.2 > 0, "expected reserved icon slot before web link");
        });

        let (streamed, window2) = cx.add_window_view(|_, cx| {
            DocumentEditor::new(cx, "")
                .web_link_icons(true)
                .embedded_preview()
        });
        window2.simulate_resize(size(px(640.), px(320.)));
        window2.run_until_parked();
        streamed.update(window2, |doc, cx| {
            doc.sync_preview_markdown("来源（[百度](https://www.baidu.com)）。", cx);
        });
        window2.run_until_parked();

        streamed.read_with(window2, |doc, cx| {
            let block_id = doc.blocks[0].id;
            let inline = &doc.views[&block_id].inline;
            let slot = inline
                .iter()
                .find_map(|card| {
                    card.read(cx)
                        .web_link_icon_slot_for_test("https://www.baidu.com")
                })
                .expect("streamed markdown link should be rendered in an inline CodeCard");
            assert!(slot.0, "CodeCard.web_link_icons should be enabled");
            assert!(slot.1, "RichText.has_web_link_icons should be enabled");
            assert!(slot.2 > 0, "expected reserved icon slot before web link");
        });
    }
