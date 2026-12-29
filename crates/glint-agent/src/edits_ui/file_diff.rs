use super::*;

pub(crate) use glint_ide::conflict_view::ConflictView;
pub(crate) enum FileDiffEvent {
    SyncPrefetch,
    OpenFileMenu {
        path: PathBuf,
        label: String,
        position: gpui::Point<gpui::Pixels>,
        window: gpui::AnyWindowHandle,
    },
    StageFile {
        source: crate::workspace_diff::Source,
        staged: bool,
    },
    UndoFile(PathBuf),
}

/// Each file owns its disclosure state. Closed files never construct a diff;
/// opening another file leaves all existing disclosures and scroll positions intact.
pub(crate) struct FileDiff {
    pub(crate) status: Option<crate::workspace_diff::FileStatus>,
    pub(crate) detail: bool,
    pub(crate) tree_depth: Option<usize>,
    pub(crate) list_link: ListLink,
    pub(crate) source: Option<crate::workspace_diff::Source>,
    pub(crate) prefetch: Option<Rc<RefCell<DiffPrefetch>>>,
    pub(crate) loaded: Option<Change>,
    pub(crate) load_task: Option<Task<()>>,
    pub(crate) load_error: Option<String>,
    pub(crate) fallback: Option<Entity<gpui_glint::components::FileFallback>>,
    pub(crate) prepared: Option<gpui_glint::components::PreparedDiff>,
    pub(crate) stage_checked: bool,
    pub(crate) stage_busy: bool,
    pub(crate) undo_visible: bool,
    pub(crate) undo_enabled: bool,
    pub(crate) file: Change,
    pub(crate) expanded: bool,
    pub(crate) expand_generation: u64,
    pub(crate) side_by_side: bool,
    pub(crate) diff_style: gpui_glint::components::DiffStyle,
    pub(crate) card: Option<Entity<DiffCard>>,
    pub(crate) reveal_revision: u64,
}

impl gpui::EventEmitter<FileDiffEvent> for FileDiff {}

impl FileDiff {
    fn theme(&self, cx: &App) -> ThemePreset {
        gpui_glint::theme::active_theme(cx)
    }

    pub(crate) fn new(file: Change) -> Self {
        Self {
            detail: false,
            status: None,
            tree_depth: None,
            list_link: Default::default(),
            source: None,
            prefetch: None,
            loaded: None,
            load_task: None,
            load_error: None,
            fallback: None,
            prepared: None,
            stage_checked: false,
            stage_busy: false,
            undo_visible: false,
            undo_enabled: false,
            file,
            expanded: false,
            expand_generation: 0,
            side_by_side: false,
            diff_style: gpui_glint::components::DiffStyle::default(),
            card: None,
            reveal_revision: 0,
        }
    }

    pub(crate) fn set_file(&mut self, file: &Change, cx: &mut Context<Self>) {
        if self.file.id != file.id {
            self.file = file.clone();
            self.card = None;
            self.loaded = None;
            self.prepared = None;
            self.fallback = None;
            self.load_error = None;
            self.load_task = None;
            cx.notify();
        } else if self.file.added != file.added || self.file.removed != file.removed {
            self.file.added = file.added;
            self.file.removed = file.removed;
            cx.notify();
        }
    }

    pub(crate) fn set_diff_style(
        &mut self,
        style: gpui_glint::components::DiffStyle,
        cx: &mut Context<Self>,
    ) {
        if self.diff_style != style {
            self.diff_style = style;
            if let Some(card) = &self.card {
                card.update(cx, |card, cx| card.set_diff_style(style, cx));
            }
            cx.notify();
        }
    }

    pub(crate) fn reveal(&mut self, revision: u64, cx: &mut Context<Self>) {
        if self.reveal_revision != revision {
            self.reveal_revision = revision;
            self.expanded = true;
            cx.notify();
        }
    }

    pub(crate) fn load_diff(&mut self, manual: bool, cx: &mut Context<Self>) {
        if self.load_task.is_some() {
            return;
        }
        let Some(source) = self.source.clone() else {
            return;
        };
        let id = self.file.id;
        let side_by_side = self.side_by_side;
        self.load_error = None;
        self.fallback = None;
        let mut pending = None;
        if !manual
            && let Some(prefetch) = &self.prefetch
            && let Some(layer) = source.layer
        {
            let key = (id, layer, side_by_side);
            let mut prefetch = prefetch.borrow_mut();
            prefetch.attempted.insert(key);
            if let Some(DiffPreview {
                change, prepared, ..
            }) = prefetch.ready.remove(&key)
            {
                self.loaded = Some(change);
                self.prepared = Some(prepared);
                let weak = cx.weak_entity();
                cx.defer(move |cx| {
                    let _ = weak.update(cx, |_, cx| cx.emit(FileDiffEvent::SyncPrefetch));
                });
                return;
            }
            if let Some((active, waiter)) = &mut prefetch.active
                && *active == key
            {
                let (send, receive) = oneshot::channel();
                *waiter = Some(send);
                pending = Some(receive);
            }
        }
        self.load_task = Some(cx.spawn(async move |weak, cx| {
            let result = async {
                if let Some(pending) = pending
                    && let Ok(result) = pending.await
                {
                    return result;
                }
                cx.background_executor()
                    .spawn_with_priority(Priority::High, async move {
                        prepare_workspace_diff(&source, manual, side_by_side)
                    })
                    .await
            }
            .await;
            let _ = weak.update(cx, |this, cx| {
                if this.file.id != id {
                    return;
                }
                if let Some(task) = this.load_task.take() {
                    task.detach();
                }
                match result {
                    Ok(DiffPreview {
                        change, prepared, ..
                    }) => {
                        if this.side_by_side != side_by_side {
                            this.load_diff(manual, cx);
                            cx.notify();
                            return;
                        }
                        this.loaded = Some(change);
                        this.prepared = Some(prepared);
                    }
                    Err(error) => {
                        use crate::workspace_diff::LoadError;
                        this.load_error = Some(error.to_string());
                        let owner = cx.weak_entity();
                        let fallback = match error {
                            LoadError::LargeFile(source) => {
                                source.fallback(false).on_text(move |cx| {
                                    let _ = owner.update(cx, |this, cx| {
                                        this.load_diff(true, cx);
                                        cx.notify();
                                    });
                                })
                            }
                            LoadError::Binary(source) => source.fallback(true),
                            LoadError::Other(_) => {
                                cx.notify();
                                return;
                            }
                        };
                        this.fallback = Some(cx.new(|_| fallback));
                    }
                }
                cx.notify();
            });
        }));
    }
}

impl Render for FileDiff {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.theme(cx).palette();
        let expanded = self.expanded || self.detail;
        if expanded
            && self.source.is_some()
            && self.loaded.is_none()
            && self.load_task.is_none()
            && self.load_error.is_none()
        {
            self.load_diff(false, cx);
        }
        let selector = format!("edit-file:{}", self.file.label);
        let path = self.file.path.clone();
        let undo_selector = format!("undo-file:{}", path.display());
        let card = if expanded && self.load_task.is_none() && self.load_error.is_none() {
            Some(
                self.card
                    .get_or_insert_with(|| {
                        cx.new(|cx| {
                            let language = edits::language(&self.file.path);
                            let card = if let Some(prepared) = self.prepared.take() {
                                DiffCard::from_prepared(cx, language, prepared)
                            } else {
                                DiffCard::from_lines(
                                    cx,
                                    language,
                                    self.loaded.as_ref().unwrap_or(&self.file).lines(),
                                )
                            };
                            let (left_title, right_title) =
                                match self.source.as_ref().and_then(|s| s.layer) {
                                    Some(true) => ("HEAD", "已暂存"),
                                    Some(false) => ("暂存区 / HEAD", "工作区"),
                                    None => ("修改前", "修改后"),
                                };
                            card.side_by_side(self.side_by_side)
                                .diff_style(self.diff_style)
                                .path(self.file.label.clone())
                                .left_title(left_title)
                                .right_title(right_title)
                                .fill_height(self.detail)
                                .header_visible(false)
                        })
                    })
                    .clone(),
            )
        } else {
            None
        };
        if let Some(card) = &card {
            card.update(cx, |card, cx| card.set_fill_height(self.detail, cx));
        }
        let whitespace = card
            .as_ref()
            .map(|card| {
                let card = card.read(cx);
                (
                    card.whitespace_changed_pairs(),
                    card.hide_whitespace_enabled(),
                )
            })
            .filter(|(count, _)| *count > 0);
        let whitespace_selector = format!("whitespace-toggle:{}", self.file.label);
        let status = self
            .status
            .map(|status| file_status_style(status, self.theme(cx)));
        let mut row = div()
            .w_full()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .when(self.detail, |row| row.flex_1().min_h_0())
            .border_b_1()
            .border_color(rgb(p.border))
            .child(
                div()
                    .id("file-disclosure")
                    .on_mouse_down(
                        gpui::MouseButton::Right,
                        cx.listener(|this, event: &gpui::MouseDownEvent, window, cx| {
                            cx.emit(FileDiffEvent::OpenFileMenu {
                                path: this.file.path.clone(),
                                label: this.file.label.clone(),
                                position: event.position,
                                window: window.window_handle(),
                            });
                        }),
                    )
                    .debug_selector(move || selector.clone())
                    .h(px(48.))
                    .flex_shrink_0()
                    .px_3()
                    .pl(px(12. + self.tree_depth.unwrap_or(0) as f32 * 16.))
                    .flex()
                    .items_center()
                    .gap_2()
                    .cursor_pointer()
                    .hover(|style| style.bg(rgb(p.surface_subtle)))
                    .when(!self.detail, |header| {
                        header.child(
                            Icon::disclosure(13., self.expanded).text_color(rgb(p.text_muted)),
                        )
                    })
                    .child(
                        Icon::for_language(edits::language(&self.file.path))
                            .render(15.)
                            .text_color(rgb(status.map_or(p.text_muted, |(_, color)| color))),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(12.))
                            .when_some(status, |label, (_, color)| label.text_color(rgb(color)))
                            .child(if self.tree_depth.is_some() {
                                self.file
                                    .label
                                    .rsplit('/')
                                    .next()
                                    .unwrap_or(&self.file.label)
                                    .to_owned()
                            } else {
                                self.file.label.clone()
                            }),
                    )
                    .when_some(status, |header, (label, color)| {
                        header.child(div().text_size(px(11.)).text_color(rgb(color)).child(label))
                    })
                    .child(if let Some(loaded) = &self.loaded {
                        counts(loaded.added, loaded.removed, self.theme(cx))
                    } else if self
                        .source
                        .as_ref()
                        .is_some_and(|source| source.stats.is_none())
                    {
                        div()
                            .text_size(px(11.))
                            .text_color(rgb(p.text_muted))
                            .child("按需预览")
                    } else {
                        counts(self.file.added, self.file.removed, self.theme(cx))
                    })
                    .when_some(whitespace, |header, (count, hidden)| {
                        header.child(
                            div()
                                .id("file-whitespace-toggle")
                                .debug_selector(move || whitespace_selector.clone())
                                .h(px(20.))
                                .px(px(8.))
                                .flex()
                                .items_center()
                                .rounded(px(10.))
                                .border_1()
                                .border_color(rgb(if hidden { p.accent } else { p.border }))
                                .text_size(px(11.))
                                .text_color(rgb(if hidden { p.accent } else { p.text_muted }))
                                .cursor_pointer()
                                .hover(|style| style.text_color(rgb(p.accent)))
                                .child(if hidden {
                                    format!("显示空白 {count}")
                                } else {
                                    format!("隐藏空白 {count}")
                                })
                                .on_click(cx.listener(|this, _, _, cx| {
                                    cx.stop_propagation();
                                    if let Some(card) = &this.card {
                                        let enabled = card.read(cx).hide_whitespace_enabled();
                                        card.update(cx, |card, cx| {
                                            card.set_hide_whitespace(!enabled, cx)
                                        });
                                    }
                                    cx.notify();
                                })),
                        )
                    })
                    .when_some(
                        self.source.clone().filter(|source| source.layer.is_some()),
                        |header, source| {
                            let staged = source.layer.unwrap();
                            let selector =
                                format!("stage-file:{}:{staged}", self.file.path.display());
                            let busy = self.stage_busy;
                            let weak = cx.entity().downgrade();
                            let mut checkbox = gpui_glint::components::Checkbox::new("")
                                .checked(self.stage_checked)
                                .theme(self.theme(cx));
                            if !busy {
                                checkbox = checkbox.on_change(move |next_staged, _, cx| {
                                    cx.stop_propagation();
                                    let _ = weak.update(cx, |_, cx| {
                                        cx.emit(FileDiffEvent::StageFile {
                                            source: source.clone(),
                                            staged: next_staged,
                                        });
                                    });
                                });
                            }
                            let control = div()
                                .id(SharedString::from(selector.clone()))
                                .debug_selector(move || selector.clone())
                                .flex_shrink_0()
                                .p_1()
                                .when(busy, |row| row.opacity(0.4))
                                .child(checkbox.render())
                                .on_click(|_, _, cx| cx.stop_propagation());
                            header.child(control)
                        },
                    )
                    .when(self.undo_visible, |header| {
                        header.child(
                            Button::new("撤销")
                                .kind(ButtonKind::Plain)
                                .when(!self.undo_enabled, |button| button.disabled())
                                .theme(self.theme(cx))
                                .render()
                                .debug_selector(move || undo_selector)
                                .on_click(cx.listener(move |_, _, _, cx| {
                                    cx.stop_propagation();
                                    cx.emit(FileDiffEvent::UndoFile(path.clone()));
                                })),
                        )
                    })
                    .on_click(cx.listener(|this, _, _, cx| {
                        if this.detail {
                            return;
                        }
                        this.expanded = !this.expanded;
                        if this.expanded {
                            this.expand_generation = this.expand_generation.wrapping_add(1);
                        } else {
                            this.card = None;
                            this.loaded = None;
                            this.prepared = None;
                            this.fallback = None;
                            this.load_task = None;
                            this.load_error = None;
                        }
                        cx.notify();
                    })),
            );
        if expanded {
            use gpui::AnimationExt as _;
            let detail = self.detail;
            let anim_id = if detail {
                SharedString::from(format!("file-diff-detail-{}", self.file.id))
            } else {
                SharedString::from(format!(
                    "file-diff-expand-{}-{}",
                    self.file.id, self.expand_generation
                ))
            };
            let animate_body = |body: gpui::Div| {
                let anim = gpui::Animation::new(std::time::Duration::from_millis(if detail {
                    110
                } else {
                    160
                }))
                .with_easing(gpui::ease_out_quint());
                body.overflow_hidden().with_animation(anim_id, anim, move |el, t| {
                    if detail {
                        el.opacity(0.6 + 0.4 * t)
                    } else {
                        el.opacity(t).mt(px(-6. * (1. - t)))
                    }
                })
            };
            if self.load_task.is_some() {
                let pane = |id: &'static str| {
                    div()
                        .flex_1()
                        .min_w_0()
                        .p_4()
                        .flex()
                        .flex_col()
                        .gap_4()
                        .child(
                            Skeleton::new((id, 0usize))
                                .width(72.)
                                .height(10.)
                                .theme(self.theme(cx)),
                        )
                        .child(
                            Skeleton::new((id, 1usize))
                                .lines(12)
                                .height(12.)
                                .gap(14.)
                                .theme(self.theme(cx)),
                        )
                };
                return row.child(animate_body(
                    div()
                        .px_2()
                        .pb_2()
                        .when(self.detail, |body| {
                            body.flex_1().min_h_0().flex().flex_col()
                        })
                        .child(
                            div()
                                .id("file-diff-loading")
                                .debug_selector(|| "file-diff-loading-skeleton".into())
                                .w_full()
                                .min_w_0()
                                .overflow_hidden()
                                .flex()
                                .when(self.detail, |body| body.flex_1().min_h_0())
                                .rounded(px(8.))
                                .border_1()
                                .border_color(rgb(p.border))
                                .bg(rgb(p.surface))
                                .child(pane("diff-loading-before"))
                                .when(self.side_by_side, |body| {
                                    body.child(div().w(px(1.)).self_stretch().bg(rgb(p.border)))
                                        .child(pane("diff-loading-after"))
                                }),
                        ),
                ));
            }
            if let Some(view) = &self.fallback {
                return row.child(animate_body(
                    div()
                        .w_full()
                        .h(px(280.))
                        .when(self.detail, |body| body.flex_1().min_h_0())
                        .child(view.clone()),
                ));
            }
            if let Some(error) = &self.load_error {
                return row.child(animate_body(
                    div()
                        .w_full()
                        .min_h(px(180.))
                        .px_6()
                        .py_8()
                        .flex()
                        .flex_col()
                        .items_center()
                        .justify_center()
                        .gap_3()
                        .when(self.detail, |body| body.flex_1().min_h_0())
                        .text_size(px(12.))
                        .text_color(rgb(p.text_muted))
                        .child(div().text_center().child(error.clone()))
                        .child(
                            Button::new("重试")
                                .kind(ButtonKind::Primary)
                                .theme(self.theme(cx))
                                .render()
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.load_diff(false, cx);
                                    cx.notify();
                                })),
                        ),
                ));
            }
            let card = card.expect("diff card is ready when expanded without load errors");
            row = row.child(animate_body(
                div()
                    .px_2()
                    .pb_2()
                    .when(self.detail, |body| {
                        body.flex_1().min_h_0().flex().flex_col()
                    })
                    .child(card),
            ));
        }
        row
    }
}

pub(crate) fn counts(added: usize, removed: usize, theme: ThemePreset) -> gpui::Div {
    let tokens = theme.tokens();
    div()
        .flex()
        .gap_1()
        .text_size(px(11.))
        .child(div().text_color(rgb(tokens.success)).child(format!("+{added}")))
        .child(div().text_color(rgb(tokens.danger)).child(format!("-{removed}")))
}

pub(crate) enum SummaryEvent {
    ReviewTurnFiles {
        files: Rc<Vec<Change>>,
        path: Option<PathBuf>,
    },
}

pub(crate) struct Summary {
    pub(crate) key: String,
    pub(crate) files: Rc<Vec<Change>>,
    pub(crate) expanded: bool,
    pub(crate) expand_generation: u64,
}

impl gpui::EventEmitter<SummaryEvent> for Summary {}

impl Summary {
    fn theme(&self, cx: &App) -> ThemePreset {
        gpui_glint::theme::active_theme(cx)
    }
}

impl Render for Summary {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = gpui_glint::theme::active_theme(cx).palette();
        let total_add = self.files.iter().map(|file| file.added).sum();
        let total_remove = self.files.iter().map(|file| file.removed).sum();
        let mut panel = div()
            .w_full()
            .min_w_0()
            .rounded(px(10.))
            .border_1()
            .border_color(rgb(p.border))
            .bg(rgb(p.surface))
            .overflow_hidden()
            .flex()
            .flex_col()
            .child(
                div()
                    .id("edit-summary-header")
                    .debug_selector(|| "edit-summary-header".into())
                    .px_3()
                    .py_2p5()
                    .when(self.expanded, |header| {
                        header.border_b_1().border_color(rgb(p.border))
                    })
                    .flex()
                    .items_center()
                    .gap_2()
                    .cursor_pointer()
                    .hover(|style| style.bg(rgb(p.surface_subtle)))
                    .child(Icon::Pencil.render(15.).text_color(rgb(p.text_muted)))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .min_w_0()
                                    .text_size(px(12.5))
                                    .text_ellipsis()
                                    .debug_selector(|| "edit-summary-title".into())
                                    .child(format!("已编辑 {} 个文件", self.files.len())),
                            )
                            .child(
                                counts(total_add, total_remove, self.theme(cx))
                                    .flex_shrink_0()
                                    .debug_selector(|| "edit-summary-totals".into()),
                            )
                            .child(
                                Icon::disclosure(12., self.expanded)
                                    .text_color(rgb(p.text_muted))
                                    .flex_shrink_0(),
                            ),
                    )
                    .child(
                        Button::new("审阅本轮")
                            .kind(ButtonKind::Glass)
                            .size(ButtonSize::Small)
                            .pill()
                            .theme(self.theme(cx))
                            .render()
                            .debug_selector({
                                let key = self.key.clone();
                                move || format!("review-turn-files-{key}")
                            })
                            .on_click(cx.listener(|this, _, _, cx| {
                                cx.stop_propagation();
                                cx.emit(SummaryEvent::ReviewTurnFiles {
                                    files: this.files.clone(),
                                    path: None,
                                });
                            })),
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.expanded = !this.expanded;
                        if this.expanded {
                            this.expand_generation = this.expand_generation.wrapping_add(1);
                        }
                        cx.notify();
                    })),
            );
        if self.expanded {
            use gpui::AnimationExt as _;
            let mut list = div().overflow_hidden().flex().flex_col();
            for file in self.files.iter() {
                let path = file.path.clone();
                list = list.child(
                    div()
                        .id(SharedString::from(format!("edit-summary:{}", file.id)))
                        .debug_selector({
                            let id = file.id;
                            move || format!("edit-summary:{id}")
                        })
                        .px_3()
                        .py_2()
                        .flex()
                        .items_center()
                        .gap_2()
                        .cursor_pointer()
                        .hover(|style| style.bg(rgb(p.surface_subtle)))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_size(px(12.))
                                .text_color(rgb(p.text))
                                .child(file.label.clone()),
                        )
                        .child(counts(file.added, file.removed, self.theme(cx)))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.emit(SummaryEvent::ReviewTurnFiles {
                                files: this.files.clone(),
                                path: Some(path.clone()),
                            });
                        })),
                );
            }
            panel = panel.child(list.with_animation(
                ("edit-summary-expand", self.expand_generation),
                gpui::Animation::new(std::time::Duration::from_millis(150))
                    .with_easing(gpui::ease_out_quint()),
                |el, t| el.opacity(t).mt(px(-4. * (1. - t))),
            ));
        }
        panel
    }
}

