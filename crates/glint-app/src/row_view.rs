use crate::{
    Applications,
    backend::{self, Action, Manager, Operation, Row},
    catalog::tool_icon,
};
use gpui::{Context, ParentElement, Styled, div, prelude::*, px, rgb};
use gpui_glint::components::{Button, ButtonKind, ButtonSize};

impl Applications {
    pub(crate) fn row(
        &self,
        row: Row,
        first: bool,
        last: bool,
        is_discover: bool,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let theme = self.theme(cx);
        let t = theme.tokens();
        let icon = tool_icon(&row.tool);
        let inspected = self.inspected_tool.as_deref() == Some(row.tool.id.as_str());
        let tool_id = row.tool.id.clone();

        let (mgr_bg, mgr_fg) = match row.manager {
            Manager::Mise | Manager::WinGet => (t.accent_tint, t.accent),
            Manager::Brew | Manager::Cargo => (t.warning_tint, t.warning),
            Manager::BrewCask => (t.surface_subtle, t.text_secondary),
            Manager::Scoop
            | Manager::Flatpak
            | Manager::Mas
            | Manager::Npm
            | Manager::Pnpm
            | Manager::Bun => (t.success_tint, t.success),
            Manager::UvTool | Manager::Pipx | Manager::Go => (t.accent_tint, t.accent),
        };

        let conflict = row.manager == Manager::Mise
            && row.version.is_some()
            && self
                .inventory
                .resolved_bins
                .get(&row.tool.id)
                .is_some_and(|b| b.origin != backend::BinaryOrigin::Mise);

        let mut source = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_1p5()
            .text_size(px(11.))
            .text_color(rgb(t.text_muted))
            .child(
                div()
                    .px_1p5()
                    .py(px(1.))
                    .rounded(px(4.))
                    .bg(rgb(mgr_bg))
                    .text_color(rgb(mgr_fg))
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .child(row.manager.short_name()),
            )
            .child(div().truncate().child(row.package.clone()));

        if let Some(id) = &row.tool.plugin {
            source = source.child(
                div()
                    .px_1()
                    .rounded(px(4.))
                    .bg(rgb(t.surface_subtle))
                    .text_color(rgb(t.text_muted))
                    .child(format!("插件 {id}")),
            );
        }

        if let Some(latest) = &row.outdated {
            source = source.child(
                div()
                    .rounded(px(4.))
                    .px_1p5()
                    .py(px(1.))
                    .bg(rgb(t.warning_tint))
                    .text_color(rgb(t.warning))
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .child(format!(
                        "{} → {}",
                        row.active_version().unwrap_or(""),
                        latest
                    )),
            );
        } else if let Some(active) = row.active_version() {
            source = source.child(
                div()
                    .rounded(px(4.))
                    .px_1p5()
                    .py(px(1.))
                    .bg(rgb(t.success_tint))
                    .text_color(rgb(t.success))
                    .child(active.to_owned()),
            );
        }

        if !row.old_versions.is_empty() {
            source = source.child(
                div()
                    .rounded(px(4.))
                    .px_1p5()
                    .py(px(1.))
                    .bg(rgb(t.warning_tint))
                    .text_color(rgb(t.warning))
                    .child(format!("含 {} 个旧版本", row.old_versions.len())),
            );
        }

        if !row.local_versions.is_empty() && row.manager == Manager::Mise {
            source = source.child(
                div()
                    .rounded(px(4.))
                    .px_1()
                    .bg(rgb(t.surface_subtle))
                    .text_color(rgb(t.text_muted))
                    .child(format!("+{} 本地版本", row.local_versions.len())),
            );
        }

        if conflict {
            source = source.child(
                div()
                    .rounded(px(4.))
                    .px_1p5()
                    .py(px(1.))
                    .bg(rgb(t.warning_tint))
                    .text_color(rgb(t.warning))
                    .child("PATH 冲突"),
            );
        } else if row.version.is_none()
            && let Some(path) = self.inventory.external.get(&row.tool.id)
        {
            source = source.child(
                div()
                    .truncate()
                    .text_color(rgb(t.text_muted))
                    .child(format!("其他安装 {}", path.display())),
            );
        }

        let mut info = div().flex_1().min_w_0().flex().flex_col().gap(px(3.));
        if first {
            info = info.child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .min_w_0()
                    .child(
                        div()
                            .flex_shrink_0()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child(row.tool.name.clone()),
                    )
                    .when(!row.tool.description.is_empty(), |d| {
                        d.child(
                            div()
                                .min_w_0()
                                .truncate()
                                .text_size(px(11.5))
                                .text_color(rgb(t.text_muted))
                                .child(row.tool.description.clone()),
                        )
                    }),
            );
        }
        info = info.child(source);

        let prefix = if is_discover { "apps-discover" } else { "apps" };
        let clickable_body = div()
            .id(gpui::ElementId::Name(
                format!(
                    "{prefix}-row-body-{}-{}-{}",
                    row.tool.id,
                    row.manager.short_name(),
                    row.package
                )
                .into(),
            ))
            .when(first && !is_discover, |d| {
                d.debug_selector(move || format!("apps-row-{}", tool_id))
            })
            .flex_1()
            .min_w_0()
            .cursor_pointer()
            .flex()
            .items_center()
            .gap_2p5()
            .child(div().w(px(34.)).flex_shrink_0().when(first, |d| {
                d.h(px(34.))
                    .rounded(px(9.))
                    .bg(rgb(if inspected && !is_discover {
                        t.surface
                    } else {
                        t.surface_subtle
                    }))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(icon.render(18.).text_color(rgb(t.accent)))
            }))
            .child(info)
            .on_click(cx.listener({
                let tid = row.tool.id.clone();
                move |this, _, _, cx| {
                    if this.inspected_tool.as_deref() == Some(tid.as_str()) {
                        this.inspected_tool = None;
                    } else {
                        this.inspected_tool = Some(tid.clone());
                    }
                    cx.notify();
                }
            }));

        let selected = inspected && !is_discover;
        let line_id = format!(
            "{prefix}-row-card-{}-{}-{}-{}",
            row.tool.id,
            row.manager.short_name(),
            row.package,
            row.version.as_deref().unwrap_or_default()
        );
        let mut line = div()
            .id(gpui::ElementId::Name(line_id.into()))
            .w_full()
            .min_w_0()
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap_2()
            .px_2p5()
            .when(first && last, |d| d.rounded(px(9.)))
            .when(first && !last, |d| d.rounded_t(px(9.)))
            .when(!first && last, |d| d.rounded_b(px(9.)))
            .when(selected, |d| {
                d.bg(rgb(t.accent_tint))
                    .hover(|s| s.bg(rgb(t.accent_tint_hover)))
            })
            .when(!selected, |d| {
                d.hover(|s| s.bg(rgb(t.surface_hover)))
            })
            .when(first, |d| d.pt_2())
            .when(!first, |d| d.pt_1())
            .when(last, |d| d.pb_2())
            .when(!last, |d| d.pb_1())
            .child(clickable_body);

        let wrap = |card: gpui::Stateful<gpui::Div>| {
            div()
                .w_full()
                .min_w_0()
                .flex_shrink_0()
                .flex()
                .flex_col()
                .when(first, |d| d.pt(px(2.)))
                .child(card)
                .when(last && !selected, |d| {
                    d.child(
                        div()
                            .mx_2p5()
                            .mt(px(2.))
                            .h(px(1.))
                            .bg(rgb(t.border_subtle)),
                    )
                })
                .when(last && selected, |d| d.pb(px(3.)))
        };

        if let Some(job) = self.active(&row) {
            let id = job.id;
            line = line.child(
                Button::new(format!("{}中 · 日志", job.label_action()))
                    .size(ButtonSize::Small)
                    .theme(self.theme(cx))
                    .kind(ButtonKind::Tinted)
                    .render()
                    .id(("apps-show", id))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.selected = Some(id);
                        this.drawer_open = true;
                        cx.notify();
                    })),
            );
            return wrap(line);
        }
        if !row.available {
            line = line.child(
                div()
                    .flex_shrink_0()
                    .text_size(px(11.))
                    .text_color(rgb(t.text_muted))
                    .child(if row.version.is_some() {
                        "请在 mise 中检查重复版本"
                    } else if cfg!(windows) && row.tool.winget.is_some() {
                        "需要 WinGet"
                    } else if self.inventory.has_mise() {
                        "注册表中不可用"
                    } else {
                        "需要 mise"
                    }),
            );
            return wrap(line);
        }

        let actions: &[Action] = if row.version.is_some() {
            if row.manager == Manager::Go && row.bin_path.is_some() && !row.package.contains('/') {
                &[Action::Remove]
            } else {
                &[Action::Update, Action::Remove]
            }
        } else {
            &[Action::Install]
        };
        let mut action_bar = div().flex_shrink_0().flex().items_center().gap_1p5();
        for action in actions {
            let op = Operation(row.clone(), action.clone());
            let key = format!(
                "{prefix}-{}-{}-{}",
                row.manager.name(),
                row.package,
                action.label()
            );
            let kind = match action {
                Action::Install => ButtonKind::Primary,
                Action::Update if row.outdated.is_some() => ButtonKind::Primary,
                Action::Update => ButtonKind::Tinted,
                Action::Remove => ButtonKind::DangerTinted,
                _ => ButtonKind::Tinted,
            };
            let key = if row.mise_slots.len() > 1 {
                format!("{key}-{}", row.version.as_deref().unwrap_or_default())
            } else {
                key
            };
            let btn = Button::new(action.label())
                .kind(kind)
                .size(ButtonSize::Small)
                .theme(self.theme(cx));
            action_bar = action_bar.child(
                btn.render()
                    .id(gpui::ElementId::Name(key.clone().into()))
                    .debug_selector(|| key)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.pending = Some(op.clone());
                        cx.notify();
                    })),
            );
        }
        wrap(line.child(action_bar))
    }

}
