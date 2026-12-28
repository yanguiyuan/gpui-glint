//! Independent request version and execution history drawer (`ActivityPanel`).

use super::*;
use gpui::EventEmitter;

#[derive(Clone)]
pub(super) struct ActivitySnapshot {
    pub(super) tab: usize,
    pub(super) request_index: usize,
    pub(super) versions: Vec<Record>,
    pub(super) history: Vec<Record>,
    pub(super) current_version: usize,
    pub(super) selected_history: Option<(usize, usize)>,
}

pub(super) enum ActivityPanelEvent {
    SwitchTab(usize),
    Close,
    RestoreVersion(usize),
    OpenVersionDiff {
        index: usize,
        display_id: Option<gpui::DisplayId>,
    },
    SaveVersionTag {
        request: usize,
        label: String,
        tag: String,
    },
    SelectHistory {
        request: usize,
        index: usize,
    },
    DeleteHistory {
        request: usize,
        index: usize,
    },
    FocusRoot,
}

pub(super) struct ActivityPanel {
    snapshot: Option<ActivitySnapshot>,
    history_filter: usize,
    history_search: Entity<TextEntry>,
    history_delete: Option<(usize, usize)>,
    version_tag_edit: Option<(usize, String)>,
    version_tag_input: Entity<TextEntry>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<ActivityPanelEvent> for ActivityPanel {}

impl ActivityPanel {
    pub(super) fn new(cx: &mut Context<Self>) -> Self {
        let history_search = cx.new(|cx| TextEntry::new(cx, "搜索历史路径…", "").font_size(12.));
        let version_tag_input =
            cx.new(|cx| TextEntry::new(cx, "例如：联调通过、上线基线", "").font_size(12.));
        let subscriptions = vec![
            cx.observe(&history_search, |_, _, cx| cx.notify()),
            cx.observe(&version_tag_input, |_, _, cx| cx.notify()),
        ];
        Self {
            snapshot: None,
            history_filter: 0,
            history_search,
            history_delete: None,
            version_tag_edit: None,
            version_tag_input,
            _subscriptions: subscriptions,
        }
    }

    /// Push the latest read-only host snapshot right before mounting without triggering
    /// a nested render notification.
    pub(super) fn sync_snapshot(&mut self, snapshot: Option<ActivitySnapshot>) {
        self.snapshot = snapshot;
    }

    pub(super) fn on_history_prepended(&mut self, request: usize) {
        if let Some((r, index)) = &mut self.history_delete
            && *r == request
        {
            *index += 1;
        }
    }

    pub(super) fn clear_popovers(&mut self) {
        self.history_delete = None;
        self.version_tag_edit = None;
    }

    pub(super) fn clear_history_delete(&mut self) {
        self.history_delete = None;
    }

    pub(super) fn dismiss_history_delete(&mut self, cx: &mut Context<Self>) -> bool {
        if self.history_delete.take().is_some() {
            cx.notify();
            true
        } else {
            false
        }
    }

    pub(super) fn has_version_tag_edit(&self) -> bool {
        self.version_tag_edit.is_some()
    }

    pub(super) fn commit_version_tag(&mut self, cx: &mut Context<Self>) {
        let Some((request, label)) = self.version_tag_edit.take() else {
            return;
        };
        let tag = self.version_tag_input.read(cx).value().trim().to_owned();
        cx.emit(ActivityPanelEvent::SaveVersionTag {
            request,
            label,
            tag,
        });
        cx.notify();
    }

    #[cfg(test)]
    pub(super) fn set_history_filter(&mut self, filter: usize, cx: &mut Context<Self>) {
        self.history_filter = filter;
        cx.notify();
    }

    #[cfg(test)]
    pub(super) fn history_delete(&self) -> Option<(usize, usize)> {
        self.history_delete
    }

    #[cfg(test)]
    pub(super) fn set_version_tag_edit(&mut self, edit: Option<(usize, String)>) {
        self.version_tag_edit = edit;
    }

    #[cfg(test)]
    pub(super) fn version_tag_input(&self) -> &Entity<TextEntry> {
        &self.version_tag_input
    }

    fn history_delete_popover(
        &self,
        request_index: usize,
        index: usize,
        record: &Record,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let theme = gpui_glint::theme::active_theme(cx);
        let target = (request_index, index);
        let open = self.history_delete == Some(target);
        let group = gpui::SharedString::from(format!("history-record-{index}"));
        let trigger = IconButton::new(Icon::Trash, "删除此条请求历史")
            .theme(theme)
            .render()
            .size(px(20.))
            .debug_selector(move || format!("delete-history-{index}"))
            .when(!open, |s| {
                s.opacity(0.).group_hover(group, |s| s.opacity(1.))
            });
        let weak = cx.entity().downgrade();
        gpui_glint::components::ConfirmPopover::new(
            format!("history-delete-{index}"),
            trigger,
            "删除此条请求历史？",
        )
        .content_debug_selector("history-delete-confirmation")
        .meta(format!("{} · {}", record.label, record.time))
        .description("该次请求的响应与执行记录将一并删除。")
        .cancel_debug_selector("cancel-history-delete")
        .confirm_debug_selector("confirm-history-delete")
        .theme(theme)
        .width(280.)
        .trigger_height(20.)
        .open(open)
        .on_open_change(move |open, _, cx| {
            let _ = weak.update(cx, |this, cx| {
                this.history_delete = open.then_some(target);
                cx.emit(ActivityPanelEvent::FocusRoot);
                cx.notify();
            });
        })
        .on_confirm(cx.listener(move |this, _, _, cx| {
            if this.history_delete == Some(target) {
                this.history_delete = None;
                cx.emit(ActivityPanelEvent::DeleteHistory {
                    request: target.0,
                    index: target.1,
                });
            }
            cx.emit(ActivityPanelEvent::FocusRoot);
            cx.notify();
        }))
        .into_any_element()
    }

    fn version_tag_popover(
        &self,
        request_index: usize,
        index: usize,
        record: &Record,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let theme = gpui_glint::theme::active_theme(cx);
        let p = theme.palette();
        let target = (request_index, record.label.clone());
        let open = self.version_tag_edit.as_ref() == Some(&target);
        let hover_group = gpui::SharedString::from(format!("version-record-{index}"));
        let trigger = div()
            .debug_selector(move || format!("version-tag-{index}"))
            .h(px(22.))
            .w_full()
            .min_w_0()
            .px_1()
            .flex()
            .items_center()
            .gap_1()
            .rounded_md()
            .text_size(px(10.))
            .text_color(rgb(if record.tag.is_empty() {
                p.text_muted
            } else {
                p.accent
            }))
            .when(!record.tag.is_empty(), |s| s.bg(rgb(p.accent_tint)))
            .when(record.tag.is_empty() && !open, |s| {
                s.opacity(0.)
                    .group_hover(hover_group.clone(), |s| s.opacity(1.))
            })
            .child(Icon::Pencil.render(11.).flex_shrink_0().when(!open, |s| {
                s.opacity(0.).group_hover(hover_group, |s| s.opacity(1.))
            }))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .child(if record.tag.is_empty() {
                        "标签".to_owned()
                    } else {
                        record.tag.clone()
                    }),
            );
        let content = div()
            .debug_selector(|| "version-tag-editor".into())
            .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, window, cx| {
                if this.version_tag_edit.is_some() && event.keystroke.key == "enter" {
                    this.commit_version_tag(cx);
                    cx.emit(ActivityPanelEvent::FocusRoot);
                    window.prevent_default();
                    cx.stop_propagation();
                }
            }))
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(format!("{} · 自定义标签", record.label)),
            )
            .child(
                div()
                    .h(px(30.))
                    .w_full()
                    .child(self.version_tag_input.clone()),
            )
            .child(
                div()
                    .text_size(px(10.))
                    .text_color(rgb(p.text_muted))
                    .child("留空保存可移除标签，版本号保持不变。"),
            )
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .child(
                        Button::new("取消")
                            .kind(ButtonKind::Plain)
                            .size(ButtonSize::Mini)
                            .theme(theme)
                            .render()
                            .debug_selector(|| "cancel-version-tag".into())
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.version_tag_edit = None;
                                cx.emit(ActivityPanelEvent::FocusRoot);
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new("保存")
                            .size(ButtonSize::Mini)
                            .theme(theme)
                            .render()
                            .debug_selector(|| "save-version-tag".into())
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.commit_version_tag(cx);
                                cx.emit(ActivityPanelEvent::FocusRoot);
                            })),
                    ),
            );
        let current_tag = record.tag.clone();
        let weak = cx.entity().downgrade();
        Popover::new(format!("version-tag-{}", record.label), trigger, content)
            .theme(theme)
            .width(280.)
            .trigger_height(22.)
            .open(open)
            .on_open_change(move |open, window, cx| {
                let tag = current_tag.clone();
                let _ = weak.update(cx, |this, cx| {
                    if open {
                        this.version_tag_input
                            .update(cx, |input, cx| input.set_value(tag, cx));
                        this.version_tag_edit = Some(target.clone());
                        window.focus(&this.version_tag_input.read(cx).focus_handle(cx), cx);
                    } else {
                        this.version_tag_edit = None;
                        cx.emit(ActivityPanelEvent::FocusRoot);
                    }
                    cx.notify();
                });
            })
            .render()
            .flex_1()
            .min_w_0()
            .max_w(px(100.))
            .ml_auto()
            .into_any_element()
    }
}

impl Render for ActivityPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(snapshot) = self.snapshot.clone() else {
            return div();
        };
        let theme = gpui_glint::theme::active_theme(cx);
        let p = theme.palette();
        let records = if snapshot.tab == 0 {
            &snapshot.versions
        } else {
            &snapshot.history
        };
        let query = self.history_search.read(cx).value().to_lowercase();
        let mut list = div()
            .id("activity-list")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .p_3();
        let mut count = 0;
        let mut previous_date = "";
        let visible_history: Vec<_> = records
            .iter()
            .enumerate()
            .filter(|(_, r)| {
                r.draft.url.to_lowercase().contains(&query)
                    && (self.history_filter != 1 || r.is_success())
                    && (self.history_filter != 2 || !r.is_success())
            })
            .collect();
        if snapshot.tab == 1 {
            list = list.child(
                div()
                    .pb_3()
                    .text_size(px(10.))
                    .text_color(rgb(p.text_muted))
                    .child("按日期分组 · 新到旧"),
            );
        }
        for (i, r) in records.iter().enumerate() {
            if snapshot.tab == 1
                && (!r.draft.url.to_lowercase().contains(&query)
                    || (self.history_filter == 1 && !r.is_success())
                    || (self.history_filter == 2 && r.is_success()))
            {
                continue;
            }
            count += 1;
            if snapshot.tab == 1 {
                let date = r.time.split(' ').next().unwrap_or(&r.time);
                if previous_date != date {
                    previous_date = date;
                    let day_count = visible_history
                        .iter()
                        .filter(|(_, r)| r.time.starts_with(date))
                        .count();
                    list = list.child(
                        div()
                            .flex()
                            .items_center()
                            .pt_3()
                            .pb_2()
                            .border_t_1()
                            .border_color(rgb(p.border))
                            .text_size(px(10.))
                            .text_color(rgb(p.text_muted))
                            .child(date.to_owned())
                            .child(div().flex_1())
                            .child(day_count.to_string()),
                    );
                }
                let status = r
                    .label
                    .split(' ')
                    .next()
                    .and_then(|s| s.parse::<u16>().ok())
                    .unwrap_or(0);
                let color = theme.color(if r.is_success() || (200..400).contains(&status) {
                    0x24864c
                } else if (400..500).contains(&status) {
                    0xb87508
                } else {
                    0xd9342b
                });
                let request_index = snapshot.request_index;
                let selected = snapshot.selected_history == Some((request_index, i));
                list = list.child(
                    div()
                        .id(("history-record", i))
                        .group(gpui::SharedString::from(format!("history-record-{i}")))
                        .debug_selector(move || format!("history-record-{i}"))
                        .rounded_md()
                        .p_3()
                        .mb_2()
                        .cursor_pointer()
                        .when(selected, |s| s.bg(rgb(p.accent_tint)))
                        .hover(|s| s.bg(rgb(p.accent_tint)))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap_1()
                                        .px_2()
                                        .py_1()
                                        .rounded_md()
                                        .bg(gpui::rgba((color << 8) | 0x18))
                                        .text_color(rgb(color))
                                        .text_size(px(10.))
                                        .font_family("Menlo")
                                        .child(div().size(px(5.)).rounded_full().bg(rgb(color)))
                                        .child(r.label.clone()),
                                )
                                .child(div().flex_1())
                                .child(
                                    div()
                                        .text_size(px(9.))
                                        .text_color(rgb(p.text_muted))
                                        .child(r.time.split(' ').nth(1).unwrap_or("").to_owned()),
                                )
                                .child(self.history_delete_popover(request_index, i, r, cx)),
                        )
                        .child(
                            div()
                                .mt_2()
                                .flex()
                                .gap_2()
                                .items_center()
                                .child(
                                    div()
                                        .font_family("Menlo")
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_size(px(10.))
                                        .text_color(rgb(theme.color(method_color(&r.draft.method))))
                                        .child(r.draft.method.clone()),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .font_family("Menlo")
                                        .text_size(px(10.))
                                        .child(r.draft.url.clone()),
                                ),
                        )
                        .child(
                            div()
                                .mt_2()
                                .text_size(px(9.))
                                .text_color(rgb(p.text_muted))
                                .child(format!(
                                    "{} ms · {}",
                                    r.elapsed_ms.unwrap_or(0),
                                    r.environment_name.as_deref().unwrap_or("未记录环境")
                                )),
                        )
                        .on_click(cx.listener(move |_, _, _, cx| {
                            cx.emit(ActivityPanelEvent::SelectHistory {
                                request: request_index,
                                index: i,
                            });
                        })),
                );
                continue;
            }
            let current = snapshot.current_version == i;
            let params = r
                .draft
                .params
                .iter()
                .filter(|pair| pair.enabled && !pair.key.trim().is_empty())
                .map(|pair| format!("{}={}", pair.key, pair.value))
                .collect::<Vec<_>>()
                .join(" · ");
            let time = if r.time.len() >= 16 && r.time.starts_with("20") {
                r.time[5..16].to_owned()
            } else {
                r.time.clone()
            };
            list = list.child(
                div()
                    .id(("version-record", i))
                    .group(gpui::SharedString::from(format!("version-record-{i}")))
                    .debug_selector(move || format!("version-record-{i}"))
                    .h(px(92.))
                    .flex_shrink_0()
                    .flex()
                    .gap_2()
                    .px_2()
                    .rounded_lg()
                    .cursor_pointer()
                    .when(current, |s| s.bg(rgb(p.accent_tint)))
                    .hover(|s| s.bg(rgb(p.accent_tint)))
                    .child(
                        div()
                            .relative()
                            .w(px(16.))
                            .h_full()
                            .flex_shrink_0()
                            .child(
                                div()
                                    .absolute()
                                    .left(px(7.))
                                    .top(px(if i == 0 { 26. } else { 0. }))
                                    .bottom(px(if i + 1 == records.len() { 66. } else { 0. }))
                                    .w(px(1.))
                                    .bg(rgb(p.border)),
                            )
                            .when(current, |rail| {
                                rail.child(
                                    div()
                                        .absolute()
                                        .top(px(16.))
                                        .left(px(-2.))
                                        .size(px(20.))
                                        .rounded_full()
                                        .bg(gpui::rgba(0x007aff20)),
                                )
                            })
                            .child(
                                div()
                                    .absolute()
                                    .top(px(20.))
                                    .left(px(2.))
                                    .size(px(12.))
                                    .rounded_full()
                                    .border_2()
                                    .border_color(rgb(if current {
                                        p.accent
                                    } else {
                                        p.text_muted
                                    }))
                                    .bg(rgb(if current { p.accent } else { p.panel })),
                            ),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .py_3()
                            .flex()
                            .flex_col()
                            .gap_2()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        div()
                                            .flex_shrink_0()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_size(px(12.))
                                            .child(r.label.clone()),
                                    )
                                    .child(
                                        div()
                                            .flex_shrink_0()
                                            .px_2()
                                            .py(px(2.))
                                            .rounded_full()
                                            .text_size(px(9.))
                                            .text_color(rgb(theme.color(if current {
                                                0x24864c
                                            } else {
                                                0x007aff
                                            })))
                                            .bg(gpui::rgba(if current {
                                                0x24864c18
                                            } else {
                                                0x007aff14
                                            }))
                                            .child(if current { "当前" } else { "基线" }),
                                    )
                                    .child(self.version_tag_popover(
                                        snapshot.request_index,
                                        i,
                                        r,
                                        cx,
                                    ))
                                    .child(
                                        div()
                                            .debug_selector(move || format!("version-time-{i}"))
                                            .flex_shrink_0()
                                            .whitespace_nowrap()
                                            .font_family("Menlo")
                                            .text_size(px(9.))
                                            .text_color(rgb(p.text_muted))
                                            .child(time),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .font_family("Menlo")
                                    .text_size(px(10.))
                                    .child(
                                        div()
                                            .flex_shrink_0()
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(rgb(theme.color(method_color(&r.draft.method))))
                                            .child(r.draft.method.clone()),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .truncate()
                                            .child(r.draft.url.clone()),
                                    )
                                    .child(
                                        Button::new("对比")
                                            .kind(ButtonKind::Plain)
                                            .size(ButtonSize::Mini)
                                            .theme(theme)
                                            .render()
                                            .debug_selector(move || format!("version-diff-{i}"))
                                            .on_click(cx.listener(move |_, _, window, cx| {
                                                cx.stop_propagation();
                                                cx.emit(ActivityPanelEvent::OpenVersionDiff {
                                                    index: i,
                                                    display_id: window
                                                        .display(cx)
                                                        .map(|display| display.id()),
                                                });
                                            })),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .font_family("Menlo")
                                    .text_size(px(9.))
                                    .text_color(rgb(p.text_muted))
                                    .when(r.source == model::VersionSource::Mcp, |s| {
                                        s.child(
                                            div()
                                                .debug_selector(move || {
                                                    format!("version-source-{i}")
                                                })
                                                .flex_shrink_0()
                                                .px_1()
                                                .rounded_md()
                                                .text_color(rgb(p.accent))
                                                .bg(rgb(p.accent_tint))
                                                .child("MCP"),
                                        )
                                    })
                                    .child(div().min_w_0().truncate().child(
                                        if params.is_empty() {
                                            format!(
                                                "#{} · 无查询参数",
                                                request_fingerprint::Fingerprint::new(&r.draft)
                                                    .hash
                                            )
                                        } else {
                                            format!(
                                                "#{} · {params}",
                                                request_fingerprint::Fingerprint::new(&r.draft)
                                                    .hash
                                            )
                                        },
                                    )),
                            ),
                    )
                    .on_click(cx.listener(move |_, _, _, cx| {
                        cx.emit(ActivityPanelEvent::RestoreVersion(i));
                    })),
            );
        }
        if count == 0 {
            list = list.child(
                div()
                    .p_4()
                    .text_size(px(11.))
                    .text_color(rgb(p.text_muted))
                    .child(if snapshot.tab == 0 {
                        "保存请求以创建版本"
                    } else {
                        "暂无匹配记录，发送请求后在此查看"
                    }),
            );
        }
        let mut panel = div()
            .w(px(270.))
            .h_full()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .bg(rgb(p.panel))
            .border_l_1()
            .border_color(rgb(p.border))
            .child(
                div()
                    .h(px(44.))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .gap_3()
                    .px_3()
                    .border_b_1()
                    .border_color(rgb(p.border))
                    .child(
                        tab_button(
                            &format!("版本历史 {}", snapshot.versions.len()),
                            snapshot.tab == 0,
                            theme,
                        )
                        .on_click(cx.listener(|_, _, _, cx| {
                            cx.emit(ActivityPanelEvent::SwitchTab(0));
                        })),
                    )
                    .child(
                        tab_button(
                            &format!("请求历史 {}", snapshot.history.len()),
                            snapshot.tab == 1,
                            theme,
                        )
                        .on_click(cx.listener(|_, _, _, cx| {
                            cx.emit(ActivityPanelEvent::SwitchTab(1));
                        })),
                    )
                    .child(div().flex_1())
                    .child(
                        IconButton::new(Icon::Close, "收起记录")
                            .theme(theme)
                            .render()
                            .on_click(cx.listener(|_, _, _, cx| {
                                cx.emit(ActivityPanelEvent::Close);
                            })),
                    ),
            );
        if snapshot.tab == 1 {
            let mut filters = div().flex().gap_3().pt_2();
            for (i, label) in ["全部", "成功", "失败"].iter().enumerate() {
                filters = filters.child(
                    tab_button(label, self.history_filter == i, theme).on_click(cx.listener(
                        move |this, _, _, cx| {
                            this.history_filter = i;
                            cx.notify();
                        },
                    )),
                );
            }
            panel = panel.child(
                div()
                    .p_3()
                    .child(
                        SearchInput::new("搜索历史路径…")
                            .width(240.)
                            .control(self.history_search.clone())
                            .theme(theme)
                            .render(),
                    )
                    .child(filters),
            );
        } else {
            panel = panel.child(
                div()
                    .p_3()
                    .border_b_1()
                    .border_color(rgb(p.border))
                    .text_size(px(11.))
                    .text_color(rgb(p.text_muted))
                    .child("提交记录 · 新到旧"),
            );
        }
        panel.child(list).child(
            div()
                .p_3()
                .border_t_1()
                .border_color(rgb(p.border))
                .text_size(px(10.))
                .text_color(rgb(p.text_muted))
                .child(format!("共 {count} 条记录")),
        )
    }
}

impl Workbench {
    pub(super) fn activity_snapshot(&self) -> Option<ActivitySnapshot> {
        let request = self.workspace.request(self.active)?;
        Some(ActivitySnapshot {
            tab: self.activity,
            request_index: self.active,
            versions: request.versions.clone(),
            history: request.history.clone(),
            current_version: self.current_versions.get(self.active).copied().unwrap_or(0),
            selected_history: self.selected_history,
        })
    }

    pub(super) fn prepend_history(&mut self, request: usize, record: Record, cx: &mut Context<Self>) {
        self.workspace.entries[request]
            .request
            .history
            .insert(0, record);
        self.activity_panel
            .update(cx, |panel, _| panel.on_history_prepended(request));
    }

    pub(super) fn save_version_tag_value(
        &mut self,
        request: usize,
        label: &str,
        tag: String,
        cx: &mut Context<Self>,
    ) {
        if let Some(record) = self
            .workspace
            .request_mut(request)
            .and_then(|r| r.versions.iter_mut().find(|r| r.label == label))
            && record.tag != tag
        {
            record.tag = tag;
            self.workspace.storage_dirty = true;
            self.persist(cx);
        }
        cx.notify();
    }

    pub(super) fn select_history_record(
        &mut self,
        request: usize,
        index: usize,
        cx: &mut Context<Self>,
    ) {
        if request != self.active {
            return;
        }
        let Some(record) = self
            .workspace
            .request(request)
            .and_then(|r| r.history.get(index))
            .cloned()
        else {
            return;
        };
        if self.sending.take().is_some() {
            self.push_trace("恢复历史配置，已取消请求", cx);
        }
        self.trace_started = None;
        self.selected_history = Some((request, index));
        self.load(&record.draft, cx);
        let exchange = record.exchange.as_ref();
        self.response_data = exchange.and_then(|e| e.response.clone());
        self.response_json = self.response_data.as_ref().and_then(|r| r.json.clone());
        self.status = self.response_data.as_ref().map(|r| r.status);
        self.error = exchange.and_then(|e| e.error.clone());
        let entry = &mut self.workspace.entries[self.active];
        entry.sent_curl = exchange.and_then(|e| e.curl.clone());
        entry.sent_request = exchange.and_then(|e| e.preview.clone());
        entry.traces = exchange.map(|e| e.traces.clone()).unwrap_or_default();
        entry.response = self.response_data.clone();
        self.sync_request_preview(cx);
        self.update_response(cx);
        if record.draft.method == "WS" {
            self.restore_ws_history(
                exchange
                    .map(|e| e.websocket_events.as_slice())
                    .unwrap_or_default(),
                cx,
            );
        }
        self.notice = if exchange.is_some() {
            format!("已恢复 {} 的请求与响应", record.label)
        } else {
            "已恢复历史请求配置，此旧记录未保存响应内容".into()
        };
        cx.notify();
    }

    pub(super) fn delete_history_record(
        &mut self,
        request: usize,
        index: usize,
        cx: &mut Context<Self>,
    ) {
        self.activity_panel
            .update(cx, |panel, _| panel.clear_history_delete());
        let Some(history) = self.workspace.request_mut(request).map(|r| &mut r.history) else {
            return;
        };
        if index >= history.len() {
            return;
        }
        history.remove(index);
        let deleted_selected = self.selected_history == Some((request, index));
        self.selected_history = self.selected_history.and_then(|(r, i)| {
            if r != request {
                Some((r, i))
            } else if i == index {
                None
            } else {
                Some((r, i - usize::from(i > index)))
            }
        });
        if deleted_selected && request == self.active && self.sending.is_none() {
            self.response_data = None;
            self.response_json = None;
            self.status = None;
            self.error = None;
            let entry = &mut self.workspace.entries[request];
            entry.response = None;
            entry.sent_request = None;
            entry.sent_curl = None;
            entry.traces.clear();
            self.sync_request_preview(cx);
            self.update_response(cx);
        }
        self.workspace.storage_dirty = true;
        self.notice = "已删除请求历史".into();
        self.persist(cx);
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn click(window: &mut gpui::VisualTestContext, selector: &'static str) {
        let bounds = window.debug_bounds(selector).unwrap();
        window.simulate_event(gpui::MouseMoveEvent {
            position: bounds.center(),
            ..Default::default()
        });
        window.simulate_click(bounds.center(), gpui::Modifiers::default());
    }

    #[gpui::test]
    fn history_delete_confirms_preserves_selection_and_persists(cx: &mut gpui::TestAppContext) {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("workspace.sqlite3");
        let (host, window) = cx.add_window_view(|_, cx| {
            let mut host = Workbench::with_store(storage::Store::open(&path).unwrap(), cx);
            host.group_edit = Some(GroupEdit::CreateCollection);
            host.group_name.update(cx, |e, cx| e.set_value("API", cx));
            host.save_group(cx);
            host.add_request(cx);
            for (i, status) in [200, 404, 200].into_iter().enumerate() {
                let mut record = host.workspace.entries[0].request.versions[0].clone();
                record.id = model::new_id();
                record.label = status_label(status);
                record.draft.url = format!("https://example.test/{i}");
                record.exchange = Some(model::Exchange {
                    websocket_connected: false,
                    websocket_events: vec![],
                    curl: None,
                    response: Some(HttpResponse {
                        status,
                        text: format!("response-{i}"),
                        bytes: 10,
                        headers: vec![],
                        json: None,
                    }),
                    error: None,
                    preview: Some(format!("GET /{i}")),
                    traces: vec![],
                });
                host.workspace.entries[0].request.history.push(record);
            }
            host.activity = 1;
            host.show_activity = true;
            host.workspace.storage_dirty = true;
            host.persist(cx);
            host
        });
        let original = host.read_with(window, |h, cx| h.snapshot(cx));
        for dismissal in ["cancel", "escape", "outside"] {
            click(window, "delete-history-1");
            assert!(window.debug_bounds("history-delete-confirmation").is_some());
            host.update(window, |h, cx| {
                assert_eq!(h.workspace.entries[0].request.history.len(), 3);
                assert_eq!(h.snapshot(cx), original);
                assert!(h.selected_history.is_none());
            });
            match dismissal {
                "cancel" => click(window, "cancel-history-delete"),
                "escape" => window.simulate_keystrokes("escape"),
                _ => window.simulate_click(point(px(400.), px(350.)), gpui::Modifiers::default()),
            }
            host.update(window, |h, cx| {
                assert!(h.activity_panel.read(cx).history_delete().is_none());
                assert_eq!(h.workspace.entries[0].request.history.len(), 3);
            });
        }
        click(window, "history-record-2");
        host.update(window, |h, cx| {
            assert_eq!(h.selected_history, Some((0, 2)));
            h.activity_panel
                .update(cx, |p, cx| p.set_history_filter(2, cx));
            cx.notify();
        });
        assert!(window.debug_bounds("history-record-0").is_none());
        click(window, "delete-history-1");
        click(window, "confirm-history-delete");
        host.update(window, |h, cx| {
            assert_eq!(h.workspace.entries[0].request.history.len(), 2);
            assert_eq!(h.selected_history, Some((0, 1)));
            assert_eq!(h.response_data.as_ref().unwrap().text, "response-2");
            assert_eq!(h.snapshot(cx).url, "https://example.test/2");
            assert_eq!(h.workspace.entries[0].request.versions.len(), 1);
            h.activity_panel
                .update(cx, |p, cx| p.set_history_filter(0, cx));
            cx.notify();
        });
        // A completed response arriving during confirmation must not change the deletion target.
        click(window, "delete-history-1");
        host.update(window, |h, cx| {
            let mut fresh = h.workspace.entries[0].request.history[0].clone();
            fresh.draft.url = "https://example.test/new".into();
            h.prepend_history(0, fresh, cx);
            assert_eq!(h.activity_panel.read(cx).history_delete(), Some((0, 2)));
            cx.notify();
        });
        click(window, "confirm-history-delete");
        host.update(window, |h, _| {
            assert_eq!(h.workspace.entries[0].request.history.len(), 2);
            assert_eq!(
                h.workspace.entries[0].request.history[0].draft.url,
                "https://example.test/new"
            );
            assert_eq!(
                h.workspace.entries[0].request.history[1].draft.url,
                "https://example.test/0"
            );
        });
        click(window, "history-record-1");
        click(window, "delete-history-1");
        click(window, "confirm-history-delete");
        host.update(window, |h, cx| {
            assert_eq!(h.workspace.entries[0].request.history.len(), 1);
            assert!(h.selected_history.is_none());
            assert!(h.response_data.is_none());
            assert!(h.workspace.entries[0].response.is_none());
            assert!(h.workspace.entries[0].sent_request.is_none());
            assert_eq!(h.snapshot(cx).url, "https://example.test/0");
        });
        click(window, "delete-history-0");
        click(window, "confirm-history-delete");
        let restored = storage::Store::open(&path).unwrap().load().unwrap();
        assert!(restored.requests[0].history.is_empty());
        assert_eq!(restored.requests[0].versions.len(), 1);
        assert_eq!(restored.requests[0].draft.url, "https://example.test/0");
        assert!(window.debug_bounds("history-record-0").is_none());
    }

    #[gpui::test]
    fn version_tags_edit_cancel_clear_and_persist_without_restoring_versions(
        cx: &mut gpui::TestAppContext,
    ) {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("workspace.sqlite3");
        let (host, window) = cx.add_window_view(|_, cx| {
            let mut host = Workbench::with_store(storage::Store::open(&path).unwrap(), cx);
            host.group_edit = Some(GroupEdit::CreateCollection);
            host.group_name
                .update(cx, |entry, cx| entry.set_value("API", cx));
            host.save_group(cx);
            host.add_request(cx);
            host.endpoint.update(cx, |entry, cx| {
                entry.set_text("https://example.test/latest", cx)
            });
            host.save(cx);
            host.activity = 0;
            host.show_activity = true;
            host
        });
        let latest = host.read_with(window, |h, cx| h.snapshot(cx));
        click(window, "version-tag-1");
        assert!(window.debug_bounds("version-tag-editor").is_some());
        host.update(window, |h, cx| {
            assert_eq!(h.current_versions[0], 0);
            assert_eq!(h.snapshot(cx), latest);
            h.activity_panel.read(cx).version_tag_input().clone().update(
                cx,
                |e, cx| e.set_value("  联调通过 ✅  ", cx),
            );
        });
        window.simulate_keystrokes("enter");
        host.update(window, |h, cx| {
            assert!(!h.activity_panel.read(cx).has_version_tag_edit());
            assert_eq!(h.workspace.entries[0].request.versions.len(), 2);
            assert_eq!(h.workspace.entries[0].request.versions[1].label, "v1");
            assert_eq!(
                h.workspace.entries[0].request.versions[1].tag,
                "联调通过 ✅"
            );
            assert_eq!(h.snapshot(cx), latest);
            assert_eq!(h.current_versions[0], 0);
        });
        let saved = storage::Store::open(&path).unwrap().load().unwrap();
        assert_eq!(saved.requests[0].versions[1].tag, "联调通过 ✅");
        let mut legacy = serde_json::to_value(&saved.requests[0].versions[1]).unwrap();
        legacy.as_object_mut().unwrap().remove("tag");
        assert!(
            serde_json::from_value::<Record>(legacy)
                .unwrap()
                .tag
                .is_empty()
        );
        for dismissal in ["cancel", "escape", "outside"] {
            click(window, "version-tag-1");
            host.update(window, |h, cx| {
                h.activity_panel.read(cx).version_tag_input().clone().update(
                    cx,
                    |e, cx| e.set_value("discard", cx),
                );
            });
            match dismissal {
                "cancel" => click(window, "cancel-version-tag"),
                "escape" => window.simulate_keystrokes("escape"),
                _ => window.simulate_click(point(px(400.), px(350.)), gpui::Modifiers::default()),
            }
            host.update(window, |h, cx| {
                assert!(!h.activity_panel.read(cx).has_version_tag_edit());
                assert_eq!(
                    h.workspace.entries[0].request.versions[1].tag,
                    "联调通过 ✅"
                );
                assert_eq!(h.snapshot(cx), latest);
            });
        }
        click(window, "version-tag-1");
        let long_tag = "已验证的发布基线".repeat(30);
        host.update(window, |h, cx| {
            h.activity_panel.read(cx).version_tag_input().clone().update(
                cx,
                |e, cx| e.set_value(long_tag.clone(), cx),
            );
        });
        click(window, "save-version-tag");
        assert!(window.debug_bounds("version-tag-1").unwrap().size.width <= px(100.));
        let row = window.debug_bounds("version-record-1").unwrap();
        let time = window.debug_bounds("version-time-1").unwrap();
        let tag = window.debug_bounds("version-tag-1").unwrap();
        assert!(time.right() <= row.right());
        assert!(tag.right() <= time.left());
        host.update(window, |h, cx| {
            assert_eq!(h.workspace.entries[0].request.versions[1].tag, long_tag);
            assert_eq!(h.snapshot(cx), latest);
        });
        click(window, "version-tag-1");
        host.update(window, |h, cx| {
            h.activity_panel.read(cx).version_tag_input().clone().update(
                cx,
                |e, cx| e.set_value("   ", cx),
            );
        });
        click(window, "save-version-tag");
        let saved = storage::Store::open(&path).unwrap().load().unwrap();
        assert!(saved.requests[0].versions[1].tag.is_empty());
        assert_eq!(saved.requests[0].versions.len(), 2);
        assert_eq!(saved.requests[0].draft, latest);
    }
}
