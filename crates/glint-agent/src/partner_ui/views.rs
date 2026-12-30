use super::*;

impl PartnerView {
    pub(super) fn partner_chat_button(
        &self,
        id: Uuid,
        first: bool,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        Button::new(if first {
            "开始第一次会话"
        } else {
            "开始会话"
        })
        .icon(if first {
            Icon::ChevronRight
        } else {
            Icon::Text
        })
        .size(ButtonSize::Regular)
        .theme(self.theme(cx))
        .render()
        .id("chat-with-partner")
        .debug_selector(|| "chat-with-partner".into())
        .on_click(cx.listener(move |this, _, window, cx| {
            cx.emit(PartnerEvent::Chat(id));
            let focus = this.composer_focus.clone();
            window.defer(cx, move |window, cx| window.focus(&focus, cx));
        }))
        .into_any_element()
    }
    pub(crate) fn partner_avatar_model(
        &self,
        partner: &partners::Partner,
    ) -> gpui_glint::components::Avatar {
        use gpui_glint::components::{Avatar, AvatarShape};
        let mut avatar = Avatar::new(partner.name.clone()).shape(AvatarShape::Rectangle);
        if let Some(path) = self.cached_avatar_path(&partner.avatar) {
            avatar = avatar.image(path);
        } else if !partners::is_avatar_reference(&partner.avatar)
            && !partner.avatar.trim().is_empty()
        {
            avatar = avatar.text(partner.avatar.clone());
        }
        avatar
    }

    pub(super) fn partner_avatar(&self, p: &partners::Partner, size: f32, cx: &App) -> gpui::Div {
        let palette = self.theme(cx).palette();
        if let Some(path) = self.cached_avatar_path(&p.avatar) {
            return div()
                .w(px(size))
                .h(px(size))
                .flex_shrink_0()
                .rounded(px(size * 0.3))
                .overflow_hidden()
                .border_1()
                .border_color(rgb(palette.border))
                .child(img(path).w_full().h_full().object_fit(ObjectFit::Cover));
        }
        let mut p = p.clone();
        if partners::is_avatar_reference(&p.avatar) {
            p.avatar = "◌".into();
        }
        div()
            .w(px(size))
            .h(px(size))
            .flex_shrink_0()
            .relative()
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(size * 0.3))
            .bg(rgb(palette.accent_tint))
            .border_1()
            .border_color(rgb(self.theme(cx).color(0xdfe8f8)))
            .text_color(rgb(palette.accent))
            .text_size(px(size * 0.38))
            .when(p.avatar == "◌" || p.avatar.trim().is_empty(), |d| {
                d.child(
                    div()
                        .absolute()
                        .w(px(size * 0.56))
                        .h(px(size * 0.56))
                        .rounded_full()
                        .border_1()
                        .border_color(rgb(self.theme(cx).color(0xa4bde8))),
                )
                .child(
                    div()
                        .absolute()
                        .w(px(size * 0.28))
                        .h(px(size * 0.44))
                        .rounded_full()
                        .border_1()
                        .border_color(rgb(self.theme(cx).color(0xa4bde8))),
                )
                .child(
                    div()
                        .w(px(4.))
                        .h(px(4.))
                        .rounded_full()
                        .bg(rgb(palette.accent)),
                )
            })
            .when(p.avatar != "◌" && !p.avatar.trim().is_empty(), |d| {
                d.child(p.avatar.clone())
            })
    }
    pub(super) fn partner_badge(
        &self,
        text: impl Into<SharedString>,
        accent: bool,
        cx: &App,
    ) -> gpui::Div {
        let tone = if accent {
            gpui_glint::components::BadgeTone::Accent
        } else {
            gpui_glint::components::BadgeTone::Neutral
        };
        // The outer row can stretch; the colored label must keep its text width.
        div().flex().items_center().flex_shrink_0().child(
            gpui_glint::components::ToneBadge::new(text)
                .tone(tone)
                .theme(self.theme(cx))
                .render(),
        )
    }
    pub(super) fn partner_section(&self, label: &'static str) -> gpui::Div {
        div()
            .text_size(px(13.))
            .font_weight(FontWeight::SEMIBOLD)
            .child(label)
    }
    pub(super) fn partner_link(
        &self,
        label: &'static str,
        tab: Tab,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        div()
            .id(SharedString::from(format!(
                "partner-link-{}-{label}",
                tab.key()
            )))
            .self_start()
            .cursor_pointer()
            .text_size(px(11.))
            .text_color(rgb(self.theme(cx).palette().text_muted))
            .hover(|s| s.text_color(rgb(self.theme(cx).palette().accent)))
            .child(label)
            .on_click(cx.listener(move |this, _, _, cx| this.partner_tab(tab, cx)))
            .into_any_element()
    }
    pub(super) fn render_sidebar(
        &self,
        partners: &[partners::Partner],
        compact: bool,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let p = self.theme(cx).palette();
        let mut side = div()
            .w(px(if compact { 76. } else { 230. }))
            .h_full()
            .flex_shrink_0()
            .bg(rgb(p.panel))
            .border_r_1()
            .border_color(rgb(p.border))
            .flex()
            .flex_col()
            .py_5()
            .px_3()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .px_2()
                    .mb_4()
                    .when(compact, |d| d.flex_col())
                    .when(!compact, |d| {
                        d.child(self.partner_section("伙伴"))
                            .child(self.partner_badge(partners.len().to_string(), false, cx))
                            .child(div().flex_1())
                    })
                    .child(
                        IconButton::new(Icon::Upload, "导入伙伴")
                            .theme(self.theme(cx))
                            .render()
                            .id("import-partner")
                            .debug_selector(|| "import-partner".into())
                            .when(self.transfer_task.is_some(), |button| button.opacity(0.5))
                            .on_click(cx.listener(|this, _, _, cx| this.import_partner_file(cx))),
                    )
                    .child(
                        IconButton::new(Icon::Plus, "创建空白伙伴")
                            .theme(self.theme(cx))
                            .render()
                            .id("create-partner")
                            .debug_selector(|| "create-partner".into())
                            .on_click(cx.listener(|this, _, _, cx| this.create_partner(cx))),
                    ),
            );
        if !compact {
            side = side
                .child(
                    div().h(px(32.)).flex_shrink_0().px_2().mb_5().child(
                        InputField::new("查找伙伴")
                            .width(190.)
                            .control(self.partner_search.clone())
                            .theme(self.theme(cx))
                            .render(),
                    ),
                )
                .child(
                    div()
                        .px_2()
                        .mb_2()
                        .text_size(px(10.))
                        .text_color(rgb(p.text_muted))
                        .child("一起工作的伙伴"),
                );
        }
        let query = self.partner_search.read(cx).value().trim().to_lowercase();
        let mut list = div()
            .id("partner-list")
            .debug_selector(|| "partner-list".into())
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap_1();
        for partner in partners
            .iter()
            .filter(|p| compact || p.name.to_lowercase().contains(&query))
        {
            let partner = partner.clone();
            let row_id = format!("partner-{}", partner.id);
            list = list.child(
                div()
                    .id(SharedString::from(row_id.clone()))
                    .debug_selector(move || row_id.clone())
                    .flex()
                    .items_center()
                    .gap_3()
                    .px_2()
                    .py_3()
                    .rounded(px(9.))
                    .cursor_pointer()
                    .when(self.selected == Some(partner.id), |d| {
                        d.bg(rgb(p.accent_tint))
                    })
                    .hover(|d| d.bg(rgb(p.accent_tint)))
                    .child(self.partner_avatar(&partner, 36., cx))
                    .when(!compact, |d| {
                        d.child(
                            div()
                                .min_w_0()
                                .flex_1()
                                .flex()
                                .flex_col()
                                .gap_1()
                                .child(
                                    div()
                                        .overflow_hidden()
                                        .text_ellipsis()
                                        .text_size(px(12.))
                                        .font_weight(FontWeight::MEDIUM)
                                        .child(partner.name.clone()),
                                )
                                .child(
                                    div()
                                        .overflow_hidden()
                                        .text_ellipsis()
                                        .text_size(px(10.))
                                        .text_color(rgb(p.text_muted))
                                        .child(if partner.description.trim().is_empty() {
                                            "在相处中慢慢成长".into()
                                        } else {
                                            preview_line(&partner.description, 28)
                                        }),
                                ),
                        )
                    })
                    .on_click(cx.listener(move |this, _, _, cx| this.select_partner(&partner, cx))),
            );
        }
        if partners.is_empty() && !compact {
            list = list.child(
                div()
                    .px_2()
                    .py_4()
                    .text_size(px(11.))
                    .text_color(rgb(p.text_muted))
                    .child("还没有伙伴，点击 + 开始。"),
            );
        }
        side.child(list).child(
            div()
                .mt_4()
                .pt_4()
                .border_t_1()
                .border_color(rgb(p.border))
                .child(
                    Button::new(if compact {
                        "＋"
                    } else {
                        "认识一位新伙伴"
                    })
                    .kind(ButtonKind::Plain)
                    .size(ButtonSize::Small)
                    .theme(self.theme(cx))
                    .render()
                    .on_click(cx.listener(|this, _, _, cx| this.create_partner(cx))),
                ),
        )
    }
    pub(super) fn partner_header(
        &self,
        partner: &partners::Partner,
        entries: &[partners::Entry],
        tasks: &[schedules::Schedule],
        padding: f32,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let p = self.theme(cx).palette();
        let id = partner.id;
        let blank = entries.is_empty();
        let days = ((chrono::Utc::now().timestamp() - partner.created_at).max(0) / 86400) + 1;
        let mut tabs = div()
            .flex()
            .items_center()
            .gap_6()
            .mt_6()
            .border_b_1()
            .border_color(rgb(p.border));
        for tab in [Tab::Overview, Tab::Memories, Tab::Wake, Tab::Settings] {
            let active = self.tab == tab;
            let count = match tab {
                Tab::Memories => Some(entries.len()),
                Tab::Wake => Some(tasks.iter().filter(|t| t.enabled || t.running).count()),
                _ => None,
            };
            let key = format!("partner-tab-{}", tab.key());
            tabs = tabs.child(
                div()
                    .id(SharedString::from(key.clone()))
                    .debug_selector(move || key.clone())
                    .pb_3()
                    .pt_1()
                    .flex()
                    .items_center()
                    .gap_2()
                    .border_b_2()
                    .border_color(if active {
                        rgb(p.accent)
                    } else {
                        rgb(p.border).opacity(0.)
                    })
                    .cursor_pointer()
                    .text_size(px(12.))
                    .text_color(rgb(if active { p.accent } else { p.text_muted }))
                    .child(tab.label())
                    .when_some(count, |d, n| {
                        d.child(div().text_size(px(10.)).child(n.to_string()))
                    })
                    .on_click(cx.listener(move |this, _, _, cx| this.partner_tab(tab, cx))),
            );
        }
        div()
            .flex_shrink_0()
            .px(px(padding))
            .pt_7()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .text_size(px(10.))
                    .text_color(rgb(p.text_muted))
                    .child("COMPANION")
                    .child("/")
                    .child(if days == 1 {
                        "今天，第一次相遇".into()
                    } else {
                        format!(
                            "从 {} 开始，一起工作了 {days} 天",
                            local_date(partner.created_at, "%m 月 %d 日")
                        )
                    }),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_4()
                    .mt_5()
                    .child(self.partner_avatar(partner, 60., cx))
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .flex()
                            .flex_col()
                            .gap_2()
                            .child(
                                div()
                                    .flex()
                                    .flex_wrap()
                                    .items_center()
                                    .gap_3()
                                    .child(
                                        div()
                                            .text_size(px(26.))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .child(partner.name.clone()),
                                    )
                                    .child(self.partner_badge(
                                        if blank {
                                            "空白起步"
                                        } else {
                                            "在相处中成长"
                                        },
                                        false,
                                        cx,
                                    )),
                            )
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .text_color(rgb(p.text_muted))
                                    .child(if !partner.description.trim().is_empty() {
                                        preview_line(&partner.description, 80)
                                    } else if blank {
                                        "名字、性格和擅长的事，都可以以后慢慢发现。".into()
                                    } else {
                                        "从真实的合作里积累经历，也在学习怎样与你配合。".into()
                                    }),
                            ),
                    )
                    .child(
                        IconButton::new(Icon::Download, "导出伙伴与头像")
                            .theme(self.theme(cx))
                            .render()
                            .id("export-partner")
                            .debug_selector(|| "export-partner".into())
                            .when(self.transfer_task.is_some(), |button| button.opacity(0.5))
                            .on_click(
                                cx.listener(move |this, _, _, cx| this.export_partner_file(id, cx)),
                            ),
                    )
                    .child(
                        IconButton::new(Icon::Settings, "编辑伙伴设定")
                            .theme(self.theme(cx))
                            .render()
                            .on_click(
                                cx.listener(|this, _, _, cx| this.partner_tab(Tab::Settings, cx)),
                            ),
                    )
                    .child(
                        IconButton::new(Icon::Trash, "删除伙伴")
                            .theme(self.theme(cx))
                            .render()
                            .id("delete-partner")
                            .debug_selector(|| "delete-partner".into())
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.request_partner_delete(id, window, cx)
                            })),
                    )
                    .when(!blank, |d| d.child(self.partner_chat_button(id, false, cx))),
            )
            .child(tabs)
    }
    pub(super) fn render_page(&self, window: &Window, cx: &mut Context<Self>) -> gpui::Div {
        let p = self.theme(cx).palette();
        let repo = self.partner_repo();
        let mut error = None;
        let partners = self.catalog.borrow().items.clone();
        let selected = self
            .selected
            .and_then(|id| partners.iter().find(|p| p.id == id));
        let width = f32::from(window.viewport_size().width);
        let padding = if width < 1080. { 24. } else { 36. };
        let mut workspace = div().flex_1().min_w_0().h_full().flex().flex_col();
        if let Some(partner) = selected {
            let result = repo.entries(partner.id, self.project.as_deref());
            if let Err(e) = &result {
                error = Some(e.clone());
            }
            let entries = result.unwrap_or_default();
            let mut tasks = self
                .schedules
                .lock()
                .map(|mut s| {
                    let _ = s.refresh();
                    s.tasks
                        .iter()
                        .filter(|t| t.partner_id == Some(partner.id))
                        .cloned()
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();
            tasks.sort_by_key(|t| (!t.running, !t.enabled, t.run_at));
            workspace =
                workspace.child(self.partner_header(partner, &entries, &tasks, padding, cx));
            let mut body = div()
                .id("partner-body")
                .debug_selector(|| "partner-body".into())
                .track_scroll(&self.scroll)
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .px(px(padding))
                .py_6();
            if let Some(e) = error {
                body = body.child(self.partner_notice(e, cx));
            }
            if let Some(notice) = &self.notice {
                body = body.child(self.partner_notice(notice.clone(), cx));
            }
            body = body.child(match self.tab {
                Tab::Overview => {
                    self.partner_overview(partner, &entries, &tasks, width >= 1120., cx)
                }
                Tab::Memories => self.partner_memories(partner, &entries, cx),
                Tab::Wake => self.partner_wakes(partner, &tasks, cx),
                Tab::Settings => self.partner_settings(partner, cx),
            });
            workspace = workspace.child(body).child(
                div()
                    .flex_shrink_0()
                    .px(px(padding))
                    .py_3()
                    .border_t_1()
                    .border_color(rgb(p.border))
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .text_size(px(10.))
                    .text_color(rgb(p.text_muted))
                    .child(Icon::Shield.render(12.))
                    .child(match repo.queue_status() {
                        Ok((n, _)) if n > 0 => format!("{n} 段经历待整理"),
                        _ => "记忆保存在本机".into(),
                    })
                    .child(div().flex_1())
                    .child("跨项目保留经历 · 项目资料按范围访问"),
            );
        } else {
            workspace = workspace
                .when_some(self.notice.as_ref(), |body, notice| {
                    body.child(
                        div()
                            .px(px(padding))
                            .pt_3()
                            .child(self.partner_notice(notice.clone(), cx)),
                    )
                })
                .child(
                    div()
                        .px(px(padding))
                        .py_7()
                        .child(self.partner_section("伙伴")),
                )
                .child(
                    div()
                        .flex_1()
                        .flex()
                        .flex_col()
                        .justify_center()
                        .items_center()
                        .text_center()
                        .px(px(padding))
                        .gap_4()
                        .child(
                            div()
                                .text_size(px(28.))
                                .font_weight(FontWeight::MEDIUM)
                                .child("从一次合作开始"),
                        )
                        .child(
                            div()
                                .text_color(rgb(p.text_muted))
                                .child("创建一个空白伙伴，无需先填写名字、性格或背景。"),
                        )
                        .child(
                            Button::new("创建空白伙伴")
                                .icon(Icon::Plus)
                                .theme(self.theme(cx))
                                .render()
                                .on_click(cx.listener(|this, _, _, cx| this.create_partner(cx))),
                        )
                        .when_some(error, |d, e| d.child(self.partner_notice(e, cx))),
                );
        }
        workspace
    }
    pub(super) fn partner_notice(&self, text: String, cx: &App) -> gpui::Div {
        gpui_glint::components::InlineBanner::new(text)
            .theme(self.theme(cx))
            .render()
            .mb_4()
    }
}

pub(super) fn local_date(timestamp: i64, format: &str) -> String {
    chrono::DateTime::from_timestamp(timestamp, 0)
        .map(|d| d.with_timezone(&chrono::Local).format(format).to_string())
        .unwrap_or_else(|| "未知时间".into())
}
pub(super) fn is_active_goal(kind: &str) -> bool {
    matches!(kind, "goal" | "goal_running" | "goal_review")
}
pub(super) fn entry_status(e: &partners::Entry) -> &'static str {
    match e.kind.as_str() {
        "goal" => "待推进目标",
        "goal_running" => "已安排推进",
        "goal_review" => "结果待核对",
        "goal_done" => "已结束目标",
        "goal_failed" => "推进中断",
        "goal_paused" => "已暂停目标",
        "commitment" => "未完成承诺",
        "identity" => "名字提议",
        _ if e.pinned => "固定保留",
        _ if e.activation(chrono::Utc::now().timestamp()) < 0.2 => "沉睡",
        _ => "活跃",
    }
}
pub(super) fn entry_icon(kind: &str) -> Icon {
    match kind {
        "preference" => Icon::Star,
        "commitment" => Icon::Clock,
        "identity" => Icon::User,
        k if k.starts_with("goal") => Icon::Compass,
        _ => Icon::Text,
    }
}
pub(super) fn entry_scope(e: &partners::Entry) -> String {
    match &e.project {
        Some(path) => format!(
            "项目经历 · {}",
            path.file_name()
                .unwrap_or(path.as_os_str())
                .to_string_lossy()
        ),
        None => "跨项目记忆".into(),
    }
}
pub(super) fn recent_experiences(entries: &[partners::Entry]) -> Vec<&partners::Entry> {
    let mut entries: Vec<_> = entries
        .iter()
        .filter(|e| !e.kind.starts_with("goal") && e.kind != "commitment" && e.kind != "identity")
        .filter(|e| {
            e.kind != "overview"
                || !entries
                    .iter()
                    .any(|other| other.kind != "overview" && other.source == e.source)
        })
        .collect();
    entries.sort_by_key(|e| std::cmp::Reverse(e.occurred_at));
    entries
}
pub(super) fn schedule_status(task: &schedules::Schedule) -> &'static str {
    if task.running {
        "执行中"
    } else if task.last_error.is_some() {
        "执行失败"
    } else if task.enabled {
        "已安排"
    } else if task.last_run.is_some() {
        "已完成"
    } else {
        "已暂停"
    }
}
