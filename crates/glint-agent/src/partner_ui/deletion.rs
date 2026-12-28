//! Native companion deletion view and interactions.
use super::*;

impl AgentWorkspace {
    pub(super) fn request_partner_delete(
        &mut self,
        id: Uuid,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.partners_ui.confirming_partner = Some(id);
        window.focus(&self.partners_ui.cancel_focus, cx);
        cx.notify();
    }
    pub(super) fn dismiss_partner_delete(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.partners_ui.confirming_partner = None;
        window.focus(&self.focus, cx);
        cx.notify();
    }
    pub(super) fn confirm_partner_delete(
        &mut self,
        id: Uuid,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.partners_ui.confirming_partner != Some(id) {
            return;
        }
        let busy = self.runs.iter().any(|(sid, run)| {
            (run.busy()
                && self
                    .history
                    .sessions
                    .iter()
                    .any(|s| s.id == *sid && s.partner_id == Some(id)))
                || run
                    .subagents
                    .lock()
                    .map(|traces| {
                        traces
                            .iter()
                            .any(|trace| trace.partner_id == Some(id) && trace.status.active())
                    })
                    .unwrap_or(true)
        });
        let result = if busy {
            Err("伙伴正在执行任务，请先停止再删除".into())
        } else {
            self.partner_repo().remove_partner(id)
        };
        if let Err(error) = result {
            self.partners_ui.notice = Some(error);
            self.dismiss_partner_delete(window, cx);
            return;
        }
        for session in &mut self.history.sessions {
            if session.partner_id == Some(id) {
                self.memory_runtime
                    .recall_runner
                    .update(cx, |runner, _| runner.cancel(session.id));
                session.partner_id = None;
                session.partner_goal = None;
            }
        }
        if self.history.preferred_partner == Some(id) {
            self.history.preferred_partner = None;
        }
        self.refresh_partner_snapshot(cx);
        self.partners_ui.selected = None;
        if let Ok(partners) = self.partner_repo().list() {
            if let Some(p) = partners.first() {
                self.select_partner(p, cx);
            }
        }
        if let Ok(mut store) = self.schedule.schedules.lock() {
            let _ = store.refresh();
        }
        self.partners_ui.notice = Some("伙伴已删除，历史会话已保留。".into());
        self.save(cx);
        self.dismiss_partner_delete(window, cx);
    }
    pub(super) fn partner_delete_dialog(
        &self,
        id: Uuid,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let name = self
            .partner_repo()
            .list()
            .ok()
            .and_then(|ps| ps.into_iter().find(|p| p.id == id))
            .map(|p| p.name)
            .unwrap_or_else(|| "这个伙伴".into());
        let weak_cancel = cx.entity().downgrade();
        let weak_confirm = cx.entity().downgrade();
        gpui_glint::components::ConfirmDialog::new(
            "partner-delete-dialog",
            format!("删除“{name}”？"),
        )
        .description("将永久删除这个伙伴的身份、个人记忆、成长记录和所属日程。历史会话会保留，并解除与伙伴的绑定。此操作无法撤销。")
        .confirm_label("删除伙伴")
        .danger(true)
        .cancel_kind(ButtonKind::Gray)
        .cancel_debug_selector("cancel-delete-partner")
        .confirm_debug_selector("confirm-delete-partner")
        .focus_handles(
            self.partners_ui.cancel_focus.clone(),
            self.partners_ui.confirm_focus.clone(),
        )
        .width(440.)
        .theme(self.theme(cx))
        .on_cancel(move |window, cx| {
            let _ = weak_cancel.update(cx, |this, cx| this.dismiss_partner_delete(window, cx));
        })
        .on_confirm(move |window, cx| {
            let _ = weak_confirm.update(cx, |this, cx| this.confirm_partner_delete(id, window, cx));
        })
        .render()
    }
}
