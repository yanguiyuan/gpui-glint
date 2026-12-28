use super::*;

impl AgentWorkspace {
    pub(super) fn answer_question(
        &mut self,
        session: Uuid,
        id: Uuid,
        answer: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let questions = &mut self.run_mut(session).questions;
        if let Some(index) = questions.iter().position(|q| q.request.id == id) {
            let question = questions.remove(index);
            let _ = question.request.respond.send(answer);
        }
        cx.notify();
    }

    pub fn question_panel(&self, cx: &mut Context<Self>) -> gpui::Div {
        const MAX_WIDTH: f32 = 800.;
        // Bound text during intrinsic measurement as well as final layout.
        // The card's padding and border leave 26 px less for wrapped content.
        const CONTENT_WIDTH: f32 = MAX_WIDTH - 26.;
        let p = self.theme(cx).palette();
        let session = self.history.active;
        let mut panel = div()
            .debug_selector(|| "agent-question-panel".into())
            .w_full()
            .max_w(px(MAX_WIDTH))
            .min_w_0()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .gap_3();
        for question in self
            .active_run()
            .questions
            .iter()
            .filter(|q| !q.request.respond.is_closed())
        {
            let id = question.request.id;
            let input = question.input.clone();
            let source = question
                .request
                .agent_id
                .and_then(|id| {
                    self.active_run()
                        .subagents
                        .lock()
                        .ok()?
                        .iter()
                        .find(|trace| trace.id == id)
                        .map(|trace| format!("子 Agent「{}」提问", trace.title))
                })
                .unwrap_or_else(|| "Agent 提问".into());
            let mut choices = div()
                .max_w(px(CONTENT_WIDTH))
                .min_w_0()
                .flex_shrink_0()
                .flex()
                .flex_col()
                .gap_2();
            for (index, option) in question.request.options.iter().enumerate() {
                let answer = option.clone();
                choices = choices.child(
                    div()
                        .id(("question-option", index))
                        .debug_selector(move || format!("question-option-{id}-{index}"))
                        .max_w(px(CONTENT_WIDTH))
                        .min_w_0()
                        .flex_shrink_0()
                        .whitespace_normal()
                        .px_3()
                        .py_2()
                        .rounded(px(7.))
                        .border_1()
                        .border_color(rgb(p.border))
                        .bg(rgb(p.surface))
                        .text_size(px(12.))
                        .cursor_pointer()
                        .hover(|style| style.bg(rgb(p.accent_tint)).border_color(rgb(p.accent)))
                        .child(format!("{}. {option}", index + 1))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.answer_question(session, id, Some(answer.clone()), cx)
                        })),
                );
            }
            panel = panel.child(
                div()
                    .id(SharedString::from(format!("agent-question-{id}")))
                    .debug_selector(move || format!("agent-question-{id}"))
                    .max_w(px(MAX_WIDTH))
                    .min_w_0()
                    .flex_shrink_0()
                    .p_3()
                    .rounded_lg()
                    .border_1()
                    .border_color(rgb(p.border))
                    .bg(rgb(p.panel))
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(
                        div()
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .gap_2()
                            .text_size(px(11.))
                            .text_color(rgb(p.text_muted))
                            .child(Icon::Text.render(14.).text_color(rgb(p.accent)))
                            .child(source)
                            .child("· 等待你的回答"),
                    )
                    .child(
                        div()
                            .max_w(px(CONTENT_WIDTH))
                            .min_w_0()
                            .flex_shrink_0()
                            .whitespace_normal()
                            .text_size(px(13.))
                            .font_weight(FontWeight::MEDIUM)
                            .child(question.request.question.clone()),
                    )
                    .when(!question.request.options.is_empty(), |card| {
                        card.child(
                            div()
                                .flex_shrink_0()
                                .text_size(px(11.))
                                .text_color(rgb(p.text_muted))
                                .child("点击一项直接回答，也可以在下方自行填写"),
                        )
                        .child(choices)
                    })
                    .child(
                        div()
                            .flex_shrink_0()
                            .h(px(38.))
                            .px_3()
                            .rounded(px(7.))
                            .border_1()
                            .border_color(rgb(p.border))
                            .bg(rgb(p.surface))
                            .child(input.clone()),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                Button::new("提交回答")
                                    .theme(self.theme(cx))
                                    .render()
                                    .debug_selector(move || format!("question-submit-{id}"))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        let answer = input.read(cx).value().trim().to_owned();
                                        if !answer.is_empty() {
                                            this.answer_question(session, id, Some(answer), cx);
                                        }
                                    })),
                            )
                            .child(
                                Button::new("跳过")
                                    .kind(ButtonKind::Plain)
                                    .theme(self.theme(cx))
                                    .render()
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.answer_question(session, id, None, cx)
                                    })),
                            ),
                    ),
            );
        }
        panel
    }

    pub fn approval_panel(&self, cx: &mut Context<Self>) -> gpui::Div {
        let p = self.theme(cx).palette();
        let mut panel = div();
        let session = self.history.active;
        if let Some(approval) = &self.active_run().approval {
            let source = approval
                .agent_id
                .and_then(|id| {
                    self.active_run()
                        .subagents
                        .lock()
                        .ok()?
                        .iter()
                        .find(|trace| trace.id == id)
                        .cloned()
                })
                .map(|trace| format!("子代理「{}」 · ", trace.title))
                .unwrap_or_default();
            panel = panel.w_full().max_w(px(800.)).p_4().flex().flex_col().gap_3().rounded(px(10.)).border_1().border_color(rgb(p.accent)).bg(rgb(p.panel))
                .child(div().font_weight(FontWeight::SEMIBOLD).child(format!("{source}确认工具调用：{}", approval.call.name)))
                .child(approval_arguments_view(approval, self.theme(cx)))
                .when(approval.call.name == "run_command", |panel| panel.child(div().text_size(px(11.)).text_color(rgb(p.text_muted)).child("命令在项目目录运行，批准前请检查程序和参数；命令自身可以访问项目外部。")))
                .child(div().flex().gap_3()
                    .child(Button::new("允许本次").theme(self.theme(cx)).render().on_click(cx.listener(move |this, _, _, cx| { if let Some(approval) = this.runs.get_mut(&session).and_then(|run| run.approval.take()) { let _=approval.respond.send(true); } cx.notify(); })))
                    .child(Button::new("拒绝").kind(ButtonKind::Glass).theme(self.theme(cx)).render().on_click(cx.listener(move |this, _, _, cx| { if let Some(approval) = this.runs.get_mut(&session).and_then(|run| run.approval.take()) { let _=approval.respond.send(false); } cx.notify(); }))));
        }
        panel
    }
}

/// Approval arguments scroll on their own; the dialogue must stay put while the
/// reader inspects a long call, then take over once the arguments hit an edge.
fn approval_arguments_view(approval: &Approval, theme: ThemePreset) -> gpui::Stateful<gpui::Div> {
    let p = theme.palette();
    use std::cell::RefCell;
    thread_local! {
        static HANDLES: RefCell<std::collections::HashMap<String, ScrollHandle>> =
            RefCell::new(std::collections::HashMap::new());
    }
    let scroll = HANDLES.with(|handles| {
        let mut handles = handles.borrow_mut();
        if handles.len() >= 32 && !handles.contains_key(&approval.call.id) {
            handles.clear();
        }
        handles.entry(approval.call.id.clone()).or_default().clone()
    });
    div()
        .id("approval-arguments")
        .max_h(px(180.))
        .overflow_y_scroll()
        .track_scroll(&scroll)
        .chain_scroll_y(&scroll)
        .text_size(px(11.))
        .text_color(rgb(p.text_muted))
        .child(serde_json::to_string_pretty(&approval.call.arguments).unwrap_or_default())
}
