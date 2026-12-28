//! Native companion settings view and interactions.
use super::*;

impl AgentWorkspace {
    fn partner_model_draft(&self, cx: &App) -> Option<crate::partner_model::Selection> {
        let key = self.partners_ui.model.read(cx).value()?;
        let (id, model) = key.split_once(':')?;
        Some(crate::partner_model::Selection {
            provider_id: Uuid::parse_str(id).ok()?,
            model: model.into(),
            thinking: self
                .partners_ui
                .thinking
                .read(cx)
                .value()
                .map(|s| s.to_string())
                .unwrap_or_else(|| "default".into()),
        })
    }

    pub(super) fn partner_settings(
        &self,
        partner: &partners::Partner,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let p = self.theme(cx).palette();
        let id = partner.id;
        let selection = self.partner_model_draft(cx);
        let dirty = selection.as_ref() != self.history.partner_models.get(&id)
            || self.partners_ui.name.read(cx).value() != partner.name
            || self.partners_ui.avatar.read(cx).value() != partner.avatar
            || self.partners_ui.description.read(cx).value() != partner.description;
        div()
            .max_w(px(600.))
            .w_full()
            .flex()
            .flex_col()
            .gap_6()
            .debug_selector(|| "partner-settings-page".into())
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(self.partner_section("伙伴设定"))
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(rgb(p.text_muted))
                            .child("只定义你想定义的部分，其余留给相处。"),
                    ),
            )
            .child(div().flex().flex_col().gap_3()
                .child(self.partner_section("模型"))
                .child(div().debug_selector(|| "partner-model-setting".into()).child(self.partners_ui.model.clone()))
                .child(div().debug_selector(|| "partner-thinking-setting".into()).child(self.partners_ui.thinking.clone()))
                .child(div().text_size(px(11.)).text_color(rgb(p.text_muted))
                    .child("为这位伙伴选择供应商、模型与思考强度；新请求和会话压缩使用此配置。")))
            .child(self.partner_avatar_settings(partner, cx))
            .child(
                InputField::new("名字可以以后再起")
                    .label("名字")
                    .control(self.partners_ui.name.clone())
                    .theme(self.theme(cx))
                    .render()
                    .w_full()
                    .debug_selector(|| "partner-name-field".into()),
            )
            .child(
                div()
                    .text_size(px(11.))
                    .text_color(rgb(p.text_muted))
                    .child("也可以保留“未命名伙伴”，等伙伴提出自己的名字。"),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .text_size(px(12.))
                            .font_weight(FontWeight::MEDIUM)
                            .child("初始设定"),
                    )
                    .child(
                        div()
                            .id("partner-description-editor")
                            .debug_selector(|| "partner-description-editor".into())
                            .h(px(150.))
                            .overflow_y_scroll()
                            .rounded(px(8.))
                            .border_1()
                            .border_color(rgb(p.border))
                            .bg(rgb(p.panel))
                            .p_3()
                            .child(self.partners_ui.description.clone()),
                    )
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(rgb(p.text_muted))
                            .child("可以留空。明确设定会优先保留，成长不会改变你的授权范围。"),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(
                        Button::new("保存设定")
                            .when(!dirty, |button| button.disabled())
                            .theme(self.theme(cx))
                            .render()
                            .id("save-partner-settings")
                            .debug_selector(|| "save-partner-settings".into())
                            .on_click(cx.listener(move |this, _, _, cx| {
                                let result = this.partner_repo().update(
                                    id,
                                    this.partners_ui.name.read(cx).value(),
                                    this.partners_ui.avatar.read(cx).value(),
                                    this.partners_ui.description.read(cx).value(),
                                );
                                if result.is_ok() {
                                    if let Some(selection) = this.partner_model_draft(cx) {
                                        this.history.partner_models.insert(id, selection);
                                    } else {
                                        this.history.partner_models.remove(&id);
                                    }
                                    this.save(cx);
                                    this.refresh_partner_snapshot(cx);
                                    this.sync_skill_context(cx);
                                }
                                this.partners_ui.notice =
                                    Some(result.err().unwrap_or_else(|| "设定已保存".into()));
                                cx.notify();
                            })),
                    )
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(rgb(p.text_muted))
                            .child(if dirty {
                                "有未保存的更改"
                            } else {
                                "设定已保存"
                            }),
                    ),
            )
            .child(
                div().mt_6().pt_5().border_t_1().border_color(rgb(p.border)).flex().flex_col().gap_3()
                    .child(div().font_weight(FontWeight::MEDIUM).child("迁移伙伴"))
                    .child(div().text_size(px(12.)).text_color(rgb(p.text_muted)).child("将设定、头像、人格、全部记忆、经历和唤醒计划保存到一个迁移文件。导入时创建新伙伴，唤醒计划默认暂停。"))
                    .child(div().child(
                        Button::new("导出伙伴").icon(Icon::Download).theme(self.theme(cx))
                            .when(self.partners_ui.transfer_task.is_some(), |button| button.disabled())
                            .render().id("export-partner-settings").debug_selector(|| "export-partner-settings".into())
                            .on_click(cx.listener(move |this,_,_,cx| this.export_partner_file(id,cx)))
                    ))
            )
            .into_any_element()
    }
}
