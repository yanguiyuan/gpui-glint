use super::*;
use chrono::Datelike;
use gpui_glint::components::{InputField, SegmentOption, SegmentedControl};

impl Render for ScheduleView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.render_page(cx)
    }
}

impl Render for ScheduleSidebar {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.view.update(cx, |view, cx| view.render_sidebar(cx))
    }
}

impl ScheduleView {
    fn render_sidebar(&self, cx: &mut Context<Self>) -> gpui::Div {
        let theme = gpui_glint::theme::active_theme(cx);
        let p = theme.palette();
        let date = self.selected_date(cx);
        let mut list = div()
            .id("scheduled-tasks")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .px_3();
        let tasks = self
            .tasks
            .iter()
            .filter(|task| scheduled_on(task, date))
            .collect::<Vec<_>>();
        if tasks.is_empty() {
            list = list.child(
                div()
                    .p_3()
                    .text_color(rgb(p.text_muted))
                    .child("这一天没有定时任务"),
            );
        }
        for task in tasks {
            let id = task.id;
            list = list.child(
                div()
                    .id(gpui::SharedString::from(format!("schedule-{id}")))
                    .px_3()
                    .py_3()
                    .mb_2()
                    .rounded(px(8.))
                    .bg(rgb(p.surface_subtle))
                    .cursor_pointer()
                    .child(
                        div()
                            .font_weight(FontWeight::MEDIUM)
                            .child(task.title.clone()),
                    )
                    .child(
                        div()
                            .pt_1()
                            .text_size(px(10.))
                            .text_color(rgb(p.text_muted))
                            .child(format!(
                                "{} · {}",
                                task.run_at.format("%H:%M"),
                                if task.running {
                                    "执行中"
                                } else if task.last_error.is_some() {
                                    "执行失败"
                                } else if !task.enabled && task.last_run.is_some() {
                                    "已执行"
                                } else if !task.enabled {
                                    "已暂停"
                                } else {
                                    "已启用"
                                }
                            )),
                    )
                    .child(
                        div()
                            .text_size(px(10.))
                            .text_color(rgb(p.text_muted))
                            .child(format!(
                                "{} · {}",
                                task.wake_mode.label(),
                                task.partner_id
                                    .and_then(|id| self.partners.get(&id).cloned())
                                    .unwrap_or_else(|| "普通 Agent".into())
                            )),
                    )
                    .when_some(task.project.as_ref(), |row, path| {
                        row.child(
                            div()
                                .pt_1()
                                .text_size(px(10.))
                                .text_color(rgb(p.text_muted))
                                .child(gpui_glint::paths::display_path(
                                    path.file_name().map(std::path::Path::new).unwrap_or(path),
                                )),
                        )
                    })
                    .on_click(cx.listener(move |this, _, _, cx| this.edit_schedule(id, cx))),
            );
        }
        div()
            .size_full()
            .flex()
            .flex_col()
            .when(!theme.uses_floating_islands(), |column| {
                column.bg(rgb(p.panel))
            })
            .child(
                div()
                    .px_4()
                    .py_4()
                    .flex()
                    .items_center()
                    .child(
                        div()
                            .flex_1()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(format!("{} 月 {} 日", date.month(), date.day())),
                    )
                    .child(
                        IconButton::new(Icon::Plus, "新建定时任务")
                            .theme(theme)
                            .render()
                            .debug_selector(|| "schedule-sidebar-new".into())
                            .on_click(cx.listener(|this, _, _, cx| this.new_schedule(cx))),
                    ),
            )
            .child(list)
    }

    fn render_page(&self, cx: &mut Context<Self>) -> gpui::Div {
        let theme = gpui_glint::theme::active_theme(cx);
        let p = theme.palette();
        let mut page = div()
            .w_full()
            .max_w(px(980.))
            .mx_auto()
            .flex()
            .flex_col()
            .gap_5()
            .child(
                div()
                    .flex()
                    .items_center()
                    .child(
                        div()
                            .flex_1()
                            .text_size(px(26.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("日程"),
                    )
                    .child(
                        Button::new(if self.editor.open {
                            "返回日历"
                        } else {
                            "新建任务"
                        })
                        .theme(theme)
                        .render()
                        .debug_selector(|| "schedule-editor-toggle".into())
                        .on_click(cx.listener(|this, _, _, cx| {
                            if this.editor.open {
                                this.editor.open = false;
                                cx.notify();
                            } else {
                                this.new_schedule(cx);
                            }
                        })),
                    ),
            );
        if self.editor.open {
            let editor = &self.editor;
            let weak = cx.entity().downgrade();
            let wake_mode = SegmentedControl::new([
                SegmentOption::new("执行任务"),
                SegmentOption::new("回顾整理"),
            ])
            .id("schedule-wake-mode")
            .selected(editor.wake_mode)
            .theme(theme)
            .on_change({
                let weak = weak.clone();
                move |index, _, cx| {
                    let _ = weak.update(cx, |this, cx| {
                        this.editor.wake_mode = index;
                        cx.notify();
                    });
                }
            });
            let repeat = SegmentedControl::new([
                SegmentOption::new("一次"),
                SegmentOption::new("每天"),
                SegmentOption::new("每周"),
            ])
            .id("schedule-repeat")
            .selected(editor.repeat)
            .theme(theme)
            .on_change(move |index, _, cx| {
                let _ = weak.update(cx, |this, cx| {
                    this.editor.repeat = index;
                    cx.notify();
                });
            });
            let actions = div()
                .flex()
                .gap_3()
                .child(
                    Button::new("保存任务")
                        .theme(theme)
                        .render()
                        .debug_selector(|| "schedule-save".into())
                        .on_click(cx.listener(|_, _, _, cx| cx.emit(ScheduleEvent::SaveRequested))),
                )
                .when_some(editor.editing, |row, id| {
                    row.child(
                        Button::new("删除任务")
                            .kind(ButtonKind::DangerTinted)
                            .theme(theme)
                            .render()
                            .on_click(
                                cx.listener(move |this, _, _, cx| this.remove_schedule(id, cx)),
                            ),
                    )
                });
            let hint = "使用创建时的项目、供应商与模型。应用关闭期间不会执行；重新打开后补执行到期任务一次。";
            page = page
                .child(
                    InputField::new("")
                        .label("任务名称")
                        .control(editor.title.clone())
                        .theme(theme)
                        .render()
                        .w_full(),
                )
                .child(
                    div()
                        .rounded(px(8.))
                        .border_1()
                        .border_color(rgb(p.border))
                        .p_3()
                        .child(editor.prompt.clone()),
                )
                .child(
                    div()
                        .flex()
                        .items_end()
                        .gap_3()
                        .child(editor.date.clone())
                        .child(
                            InputField::new("")
                                .label("本地时间")
                                .control(editor.time.clone())
                                .theme(theme)
                                .render(),
                        ),
                )
                .child(wake_mode.render())
                .child(repeat.render())
                .when_some(editor.notice.clone(), |page, message| {
                    page.child(div().text_color(rgb(theme.tokens().danger)).child(message))
                })
                .child(
                    div()
                        .text_size(px(11.))
                        .text_color(rgb(p.text_muted))
                        .child(hint),
                )
                .child(actions);
        } else {
            page = page.child(self.calendar.clone());
        }
        div().size_full().child(
            div()
                .id("calendar-page")
                .size_full()
                .overflow_y_scroll()
                .p_6()
                .child(page),
        )
    }
}
