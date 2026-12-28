use super::*;
use gpui::AppContext;
#[gpui::test]
fn long_clipboard_text_is_opt_in_and_replaces_only_the_selection(
    cx: &mut gpui::TestAppContext,
) {
    let (editor, window) =
        cx.add_window_view(|_, cx| PromptEditor::new(cx, "Message").attach_long_pastes(true));
    let full = "中文`json`\n".repeat(30);
    window.update(|window, cx| {
        editor.update(cx, |editor, cx| {
            editor.set_value("before selected after", cx);
            editor.selected_range = 7..15;
            cx.write_to_clipboard(ClipboardItem::new_string(full.clone()));
            editor.paste(&Paste, window, cx);
            assert_eq!(editor.value(), "before @粘贴文本-1.txt  after");
            assert_eq!(
                editor.reference_previews[0].excerpt.as_deref(),
                Some(full.as_str())
            );
            assert!(editor.reference_previews[0].preview_truncated);
            editor.paste(&Paste, window, cx);
            assert!(editor.value().contains("@粘贴文本-2.txt"));
            assert_eq!(editor.reference_previews.len(), 2);
        });
    });
    let plain = cx.new(|cx| PromptEditor::new(cx, "plain"));
    plain.update(cx, |editor, cx| {
        editor.paste_text(&full, cx);
        assert_eq!(editor.value(), full);
        assert!(editor.reference_previews.is_empty());
    });
}
#[gpui::test]
fn paste_attachment_threshold_counts_characters_and_lines(cx: &mut gpui::TestAppContext) {
    for (text, attached) in [
        ("中".repeat(2000), false),
        ("中".repeat(2001), true),
        ("行\n".repeat(20), false),
        ("行\n".repeat(21), true),
    ] {
        let editor = cx.new(|cx| PromptEditor::new(cx, "Message").attach_long_pastes(true));
        editor.update(cx, |editor, cx| {
            editor.paste_text(&text, cx);
            assert_eq!(!editor.reference_previews.is_empty(), attached);
            if !attached {
                assert_eq!(editor.value(), text);
            }
        });
    }
}

#[gpui::test]
fn reference_hover_is_bounded_fades_long_content_and_preserves_text(
    cx: &mut gpui::TestAppContext,
) {
    let (editor, window) = cx.add_window_view(|_, cx| PromptEditor::new(cx, "Message"));
    let events = std::rc::Rc::new(std::cell::Cell::new(0));
    let hits = events.clone();
    window.update(|_, cx| {
        cx.subscribe(&editor, move |_, event: &PromptEditorEvent, _| {
            if matches!(event, PromptEditorEvent::ReferenceHovered(_)) {
                hits.set(hits.get() + 1);
            }
        })
        .detach()
    });
    window.simulate_resize(gpui::size(px(520.), px(400.)));
    editor.update(window, |editor, cx| {
        let mut reference = super::super::ComposerReference::selection(
            "/project/源.rs",
            2,
            80,
            &"第一行文档内容\n".repeat(79),
        );
        reference.token = "@源.rs:2-80".into();
        editor.set_value("解释 @源.rs:2-80 ", cx);
        editor.set_reference_styles(
            vec![(reference.token.clone().into(), reference.icon(), 0x007aff)],
            cx,
        );
        editor.set_reference_previews(vec![reference], cx);
    });
    window.run_until_parked();
    let position =
        editor.read_with(window, |editor, _| editor.reference_hitboxes[0].0.center());
    window.simulate_event(gpui::MouseMoveEvent {
        position,
        ..Default::default()
    });
    window.run_until_parked();
    assert_eq!(events.get(), 0, "hover reads must wait for the dwell delay");
    window
        .executor()
        .advance_clock(std::time::Duration::from_millis(350));
    window.run_until_parked();
    assert_eq!(events.get(), 1);
    let bounds = window
        .debug_bounds("prompt-reference-preview")
        .expect("hover preview");
    assert!(bounds.size.height <= px(300.));
    assert!(window.debug_bounds("reference-preview-fade").is_some());
    editor.update(window, |editor, cx| {
        assert_eq!(editor.value(), "解释 @源.rs:2-80 ");
        editor.set_value("继续提问", cx);
    });
    window.run_until_parked();
    assert!(window.debug_bounds("prompt-reference-preview").is_none());
}

#[gpui::test]
fn restoring_text_cancels_an_inflight_image_paste(cx: &mut gpui::TestAppContext) {
    use std::{cell::Cell, rc::Rc};
    let (editor, window) = cx.add_window_view(|_, cx| PromptEditor::new(cx, "Message"));
    let events = Rc::new(Cell::new(0));
    let received = events.clone();
    let _subscription = window.update(|_, cx| {
        cx.subscribe(&editor, move |_, event: &PromptEditorEvent, _| {
            if matches!(event, PromptEditorEvent::ImagePasted(_)) {
                received.set(received.get() + 1);
            }
        })
    });
    window.update(|window, cx| {
        cx.write_to_clipboard(ClipboardItem::new_image(&gpui::Image::from_bytes(
            ImageFormat::Png,
            vec![1, 2, 3],
        )));
        editor.update(cx, |editor, cx| {
            editor.paste(&Paste, window, cx);
            editor.set_value("another conversation", cx);
        });
    });
    cx.run_until_parked();
    assert_eq!(events.get(), 0);
    editor.read_with(cx, |editor, _| {
        assert_eq!(editor.value(), "another conversation")
    });
}

#[gpui::test]
fn clipboard_shortcuts_support_cmd_and_ctrl(cx: &mut gpui::TestAppContext) {
    cx.update(bind_prompt_editor_keys);
    for modifier in ["cmd", "ctrl"] {
        let (editor, window) = cx.add_window_view(|_, cx| PromptEditor::new(cx, "Message"));
        window.update(|window, cx| {
            editor.update(cx, |editor, cx| editor.set_value("original", cx));
            cx.write_to_clipboard(ClipboardItem::new_string("中文\r\nnext".into()));
            window.focus(&editor.read(cx).focus_handle(cx), cx);
        });
        window.simulate_keystrokes(&format!("{modifier}-a {modifier}-v"));
        editor.read_with(window, |editor, _| assert_eq!(editor.value(), "中文\nnext"));
        window.simulate_keystrokes(&format!("{modifier}-a {modifier}-c"));
        assert_eq!(
            window.read_from_clipboard().unwrap().text().unwrap(),
            "中文\nnext"
        );
        window.simulate_keystrokes(&format!("{modifier}-x"));
        editor.read_with(window, |editor, _| assert_eq!(editor.value(), ""));
        assert_eq!(
            window.read_from_clipboard().unwrap().text().unwrap(),
            "中文\nnext"
        );
    }
}

#[gpui::test]
fn image_paste_shortcuts_emit_attachments_without_changing_text(cx: &mut gpui::TestAppContext) {
    use std::{cell::RefCell, rc::Rc};
    cx.update(bind_prompt_editor_keys);
    for modifier in ["cmd", "ctrl"] {
        let (editor, window) = cx.add_window_view(|_, cx| PromptEditor::new(cx, "Message"));
        let images = Rc::new(RefCell::new(Vec::new()));
        let received = images.clone();
        let _subscription = window.update(|window, cx| {
            editor.update(cx, |editor, cx| editor.set_value("keep this", cx));
            window.focus(&editor.read(cx).focus_handle(cx), cx);
            cx.write_to_clipboard(ClipboardItem::new_image(&gpui::Image::from_bytes(
                ImageFormat::Png,
                vec![1, 2, 3],
            )));
            cx.subscribe(&editor, move |_, event: &PromptEditorEvent, _| {
                if let PromptEditorEvent::ImagePasted(images) = event {
                    received.borrow_mut().extend(images.clone());
                }
            })
        });
        window.simulate_keystrokes(&format!("{modifier}-v"));
        window.run_until_parked();
        assert_eq!(
            &*images.borrow(),
            &[PastedImage::new(ImageFormat::Png, vec![1, 2, 3])]
        );
        editor.read_with(window, |editor, _| assert_eq!(editor.value(), "keep this"));
    }
}

#[test]
fn line_splitting_keeps_byte_offsets() {
    let content = "第一行\nsecond\n";
    let mut lines = Vec::new();
    let mut start = 0;
    for piece in content.split('\n') {
        lines.push((start, piece.len()));
        start += piece.len() + 1;
    }
    assert_eq!(lines, vec![(0, 9), (10, 6), (17, 0)]);
    assert_eq!(start, content.len() + 1);
}

#[test]
fn mentions_scan_tokens_and_colors() {
    let highlights = vec![("@Workflow".into(), 0x24864c)];
    let ranges = mention_ranges(
        "试试 @Workflow 和 @未注册 以及 email@a.com",
        &highlights,
        0x007aff,
    );
    let spans: Vec<(usize, usize, u32)> = ranges
        .into_iter()
        .map(|(range, color)| (range.start, range.end, color))
        .collect();
    // The @ inside email@a.com is not preceded by whitespace, so it is
    // not treated as a mention.
    assert_eq!(spans, vec![(7, 16, 0x24864c), (21, 31, 0x007aff)],);
}

#[test]
fn registered_skill_tokens_are_highlighted_without_coloring_shell_variables() {
    let text = "$wps365-skills $HOME $unknown inline$wps365-skills @README";
    let ranges = mention_ranges(text, &[("$wps365-skills".into(), 0x007aff)], 0x112233);
    let spans: Vec<_> = ranges
        .iter()
        .map(|(range, color)| (&text[range.clone()], *color))
        .collect();
    assert_eq!(
        spans,
        vec![("$wps365-skills", 0x007aff), ("@README", 0x112233)]
    );
}

#[test]
fn clipboard_images_come_from_entries_or_image_files() {
    let png = PastedImage::new(ImageFormat::Png, vec![1, 2, 3]);
    let mut item = ClipboardItem::new_string("纯文本".into());
    assert!(clipboard_images(item).unwrap().is_empty());

    item = ClipboardItem::new_image(&gpui::Image::from_bytes(ImageFormat::Tiff, vec![9, 9]));
    let images = clipboard_images(item).unwrap();
    assert_eq!(images.len(), 1);
    assert_eq!(images[0].format(), ImageFormat::Tiff);
    assert_eq!(images[0].media_type(), "image/tiff");
    assert_eq!(images[0].bytes(), &[9, 9]);

    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("shot.png");
    std::fs::write(&path, [4, 5, 6]).unwrap();
    item = ClipboardItem {
        entries: vec![ClipboardEntry::ExternalPaths(gpui::ExternalPaths(
            vec![path].into(),
        ))],
    };
    let images = clipboard_images(item).unwrap();
    assert_eq!(images.len(), 1);
    assert_eq!(images[0].format(), ImageFormat::Png);
    assert_eq!(images[0].bytes(), &[4, 5, 6]);
    assert_eq!(png, PastedImage::new(ImageFormat::Png, vec![1, 2, 3]));
}

#[gpui::test]
fn attachment_thumbnail_is_bounded_and_keeps_the_original(cx: &mut gpui::TestAppContext) {
    use gpui::Asset as _;
    let mut png = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(
        512,
        256,
        image::Rgba([200, 100, 50, 255]),
    ))
    .write_to(&mut png, image::ImageFormat::Png)
    .unwrap();
    let original = png.into_inner();
    let pasted = PastedImage::new(ImageFormat::Png, original.clone());
    let thumbnail = cx
        .update(|cx| {
            futures::executor::block_on(AttachmentThumbnail::load(pasted.0.clone(), cx))
        })
        .unwrap();
    let size = thumbnail.size(0);
    assert_eq!((u32::from(size.width), u32::from(size.height)), (96, 96));
    assert_eq!(&thumbnail.as_bytes(0).unwrap()[..4], &[50, 100, 200, 255]);
    assert_eq!(pasted.bytes(), original);
}

#[test]
fn clipboard_image_files_and_embedded_bitmap_are_alternative_representations() {
    let directory = tempfile::tempdir().unwrap();
    let first = directory.path().join("first.png");
    let second = directory.path().join("second.jpg");
    std::fs::write(&first, [1, 2, 3]).unwrap();
    std::fs::write(&second, [4, 5, 6]).unwrap();
    let bitmap =
        ClipboardEntry::Image(gpui::Image::from_bytes(ImageFormat::Bmp, vec![7, 8, 9]));
    let paths = ClipboardEntry::ExternalPaths(gpui::ExternalPaths(vec![first.clone()].into()));
    for entries in [
        vec![bitmap.clone(), paths.clone()],
        vec![paths.clone(), bitmap.clone()],
    ] {
        let item = ClipboardItem { entries };
        assert_eq!(
            clipboard_images(item).unwrap(),
            [PastedImage::new(ImageFormat::Png, vec![1, 2, 3]),]
        );
    }
    let item = ClipboardItem {
        entries: vec![
            bitmap.clone(),
            ClipboardEntry::ExternalPaths(gpui::ExternalPaths(
                vec![first.clone(), second, first].into(),
            )),
        ],
    };
    assert_eq!(
        clipboard_images(item).unwrap(),
        [
            PastedImage::new(ImageFormat::Png, vec![1, 2, 3]),
            PastedImage::new(ImageFormat::Jpeg, vec![4, 5, 6]),
        ]
    );
    let item = ClipboardItem {
        entries: vec![
            ClipboardEntry::ExternalPaths(gpui::ExternalPaths(
                vec![directory.path().join("notes.txt")].into(),
            )),
            bitmap,
        ],
    };
    assert_eq!(
        clipboard_images(item).unwrap(),
        [PastedImage::new(ImageFormat::Bmp, vec![7, 8, 9]),]
    );
}

#[test]
fn image_formats_are_detected_from_file_extensions() {
    let directory = tempfile::tempdir().unwrap();
    let check = |name: &str, expected: Option<ImageFormat>| {
        let path = directory.path().join(name);
        assert_eq!(image_format_for(&path), expected, "{name}");
    };
    check("shot.png", Some(ImageFormat::Png));
    check("photo.JPG", Some(ImageFormat::Jpeg));
    check("capture.tiff", Some(ImageFormat::Tiff));
    check("notes.txt", None);
    check("archive", None);
}
