//! Split-editor right pane management for `ProjectFiles`.

use super::*;

pub(super) struct SplitPane {
    pub path: String,
    pub view: Entity<FilePreview>,
    pub _load_task: Task<()>,
}

impl ProjectFiles {
    pub(super) fn split_file_right(&mut self, path: String, cx: &mut Context<Self>) {
        if !crate::settings::active_feature_toggles(cx).split_editor {
            return;
        }
        let extra_actions = self.extra_context_actions.clone();
        let view = cx.new(|cx| {
            FilePreview::new(cx)
                .editable(true)
                .history_action(false)
                .quote_label("交给 Agent 修改")
                .extra_context_actions(extra_actions)
        });
        cx.observe(&view, |_, _, cx| cx.notify()).detach();
        cx.subscribe(&view, |this, preview, event: &FilePreviewEvent, cx| {
            match event {
                FilePreviewEvent::CustomActionRequested {
                    action_id,
                    path,
                    selection,
                } => {
                    if let Some(project) = &this.root {
                        cx.emit(ProjectEditorAction {
                            action_id: action_id.to_string(),
                            project: project.clone(),
                            path: path.clone(),
                            selection: selection.clone(),
                        });
                    }
                }
                FilePreviewEvent::SaveRequested { path, content } => {
                    let save_path = PathBuf::from(path);
                    let content = content.clone();
                    let preview_weak = preview.downgrade();
                    let work = cx.background_executor().spawn(async move {
                        std::fs::write(&save_path, content.as_bytes())
                            .map_err(|e| e.to_string())?;
                        Ok::<_, String>(content)
                    });
                    cx.spawn(async move |weak, cx| {
                        if let Ok(saved) = work.await {
                            let _ = preview_weak.update(cx, |v, cx| v.mark_saved(&saved, cx));
                            let _ = weak.update(cx, |this, cx| {
                                this.reload_open_clean_files(cx);
                                this.refresh_tree_git_status(cx);
                            });
                        }
                    })
                    .detach();
                    this.refresh_changes(cx);
                }
                _ => {}
            }
        })
        .detach();
        view.update(cx, |view, cx| {
            view.set_theme(self.theme, cx);
            view.set_toc_style(self.toc_style, cx);
            view.set_content_width(self.md_content_width, cx);
            view.set_loading(path.clone(), cx);
            view.set_standalone(true, cx);
            view.set_content_only(true, cx);
            view.set_expanded(true, cx);
            view.set_active(self.visible, cx);
        });
        let target = Target {
            root: self.root.clone(),
            path: path.clone(),
            line: None,
            end_line: None,
        };
        let work = cx.background_executor().spawn(read(target));
        let weak_view = view.downgrade();
        let load_task = cx.spawn(async move |_, cx| {
            let result = work.await;
            let _ = weak_view.update(cx, |view, cx| match result {
                Ok((path, parent, Loaded::Fallback(source, binary))) => {
                    view.set_fallback(path, parent, source.fallback(binary), cx)
                }
                Ok((path, parent, Loaded::File(content))) => {
                    let language = Path::new(&path)
                        .extension()
                        .and_then(|s| s.to_str())
                        .unwrap_or("text")
                        .to_owned();
                    view.set_file(path, parent, language, content, cx);
                }
                #[cfg(target_os = "macos")]
                Ok((path, parent, Loaded::Photo(bytes))) => view.set_photo(path, parent, bytes, cx),
                #[cfg(target_os = "macos")]
                Ok((path, parent, Loaded::Pdf(bytes))) => view.set_pdf(path, parent, bytes, cx),
                Ok((path, parent, Loaded::Image(bytes))) => view.set_image(
                    path,
                    parent,
                    std::sync::Arc::new(gpui::Image::from_bytes(gpui::ImageFormat::Png, bytes)),
                    cx,
                ),
                Err(error) => view.set_error(error, cx),
                _ => {}
            });
        });
        self.split_pane = Some(SplitPane {
            path,
            view,
            _load_task: load_task,
        });
        cx.notify();
    }

    pub(super) fn close_split_pane(&mut self, cx: &mut Context<Self>) {
        if self.split_pane.take().is_some() {
            cx.notify();
        }
    }

    pub(super) fn render_split_pane(&self, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        let split = self.split_pane.as_ref()?;
        let p = self.theme.palette();
        let name = Path::new(&split.path)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(&split.path)
            .to_owned();
        let rel = gpui_glint::paths::display_relative_path(&split.path, self.root.as_deref());
        let is_dirty = split.view.read(cx).is_dirty(cx);
        let save_view = split.view.clone();
        let focus_path = split.path.clone();
        Some(
            div()
                .flex_1()
                .min_w_0()
                .min_h_0()
                .h_full()
                .flex()
                .flex_col()
                .border_l_1()
                .border_color(rgb(p.border))
                .child(
                    div()
                        .h(px(36.))
                        .flex_shrink_0()
                        .px_3()
                        .border_b_1()
                        .border_color(rgb(p.border))
                        .bg(rgb(p.panel))
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(Icon::for_file_name(&name).render(14.).flex_shrink_0())
                        .child(
                            div()
                                .text_size(px(12.))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(rgb(p.text))
                                .child(name),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_size(px(11.))
                                .text_color(rgb(p.text_muted))
                                .child(rel),
                        )
                        .when(is_dirty, |row| {
                            row.child(
                                Button::new("保存")
                                    .size(ButtonSize::Small)
                                    .kind(ButtonKind::Tinted)
                                    .theme(self.theme)
                                    .render()
                                    .on_click(cx.listener(move |_, _, _, cx| {
                                        save_view.update(cx, |v, cx| v.request_save(cx));
                                    })),
                            )
                        })
                        .child(
                            div()
                                .id("project-split-open-main")
                                .px_1p5()
                                .py(px(2.))
                                .rounded(px(4.))
                                .cursor_pointer()
                                .text_size(px(11.))
                                .text_color(rgb(p.text_muted))
                                .hover(|s| s.bg(rgb(p.surface_subtle)).text_color(rgb(p.text)))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.open(focus_path.clone(), cx);
                                }))
                                .child("主栏打开"),
                        )
                        .child(
                            IconButton::new(Icon::Close, "关闭分屏")
                                .plain()
                                .theme(self.theme)
                                .render()
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.close_split_pane(cx);
                                })),
                        ),
                )
                .child(div().flex_1().min_h_0().w_full().child(split.view.clone()))
                .into_any_element(),
        )
    }
}
