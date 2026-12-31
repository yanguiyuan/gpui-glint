use super::GitCommitState;
use crate::{git_project, ssh_project};
use gpui::{
    Animation, AnimationExt as _, AnyElement, Context, Div, Entity, Pixels, div, prelude::*, px, rgb,
};
use gpui_glint::{
    components::{Checkbox, Icon, Tooltip},
    theme::ThemePreset,
};
use std::{path::PathBuf, time::Duration};

#[derive(Clone, Copy)]
pub struct CommitFooterIds {
    pub footer: &'static str,
    pub operation_banner: &'static str,
    pub operation_continue: &'static str,
    pub operation_abort: &'static str,
    pub amend: &'static str,
    pub sync: &'static str,
    pub push_and_submit: &'static str,
    pub last_commit_bar: &'static str,
    pub undo_last_commit: &'static str,
    pub generate: &'static str,
    pub generate_spinner: &'static str,
    pub submit: &'static str,
    pub submit_spinner: &'static str,
    pub model_picker: &'static str,
    pub message: &'static str,
    pub message_scroll: &'static str,
}

impl CommitFooterIds {
    pub const PROJECT: Self = Self {
        footer: "project-commit-footer",
        operation_banner: "project-git-operation-banner",
        operation_continue: "project-git-operation-continue",
        operation_abort: "project-git-operation-abort",
        amend: "project-commit-amend",
        sync: "project-commit-sync",
        push_and_submit: "project-commit-and-push",
        last_commit_bar: "project-last-commit-bar",
        undo_last_commit: "project-undo-last-commit",
        generate: "project-commit-generate",
        generate_spinner: "project-commit-generation-spinner",
        submit: "project-commit-submit",
        submit_spinner: "project-commit-spinner",
        model_picker: "project-commit-model",
        message: "project-commit-message",
        message_scroll: "project-commit-message-scroll",
    };

    pub const DIFF: Self = Self {
        footer: "diff-commit-footer",
        operation_banner: "diff-git-operation-banner",
        operation_continue: "diff-git-operation-continue",
        operation_abort: "diff-git-operation-abort",
        amend: "diff-commit-amend",
        sync: "diff-commit-sync",
        push_and_submit: "diff-commit-and-push",
        last_commit_bar: "diff-last-commit-bar",
        undo_last_commit: "diff-undo-last-commit",
        generate: "diff-commit-generate",
        generate_spinner: "diff-commit-generation-spinner",
        submit: "diff-commit-submit",
        submit_spinner: "diff-commit-spinner",
        model_picker: "diff-commit-model",
        message: "diff-commit-message",
        message_scroll: "diff-commit-message-scroll",
    };
}

pub struct CommitFooterProps {
    pub ids: CommitFooterIds,
    pub root: PathBuf,
    pub theme: ThemePreset,
    pub can_commit: bool,
    pub has_changes: bool,
    pub generating: bool,
    pub model_picker: Option<AnyElement>,
    pub bridge: Option<crate::bridge::AgentBridgeHandle>,
    pub outer_padding: Pixels,
    pub card_radius: Pixels,
    pub card_bg: u32,
    pub max_editor_height: Pixels,
}

/// Renders the shared Git commit footer (amend, branch sync, commit message input,
/// AI wand + model picker, commit & push, commit submit, and undo last commit bar).
pub fn render_commit_footer<V: gpui::Render>(
    commit: &Entity<GitCommitState>,
    props: CommitFooterProps,
    cx: &mut Context<V>,
) -> Option<Div> {
    if ssh_project::is_remote(&props.root) {
        return None;
    }
    let entry = commit
        .read(cx)
        .draft(&props.root)
        .unwrap_or_else(|| commit.update(cx, |state, cx| state.ensure_draft(&props.root, cx)));
    let p = props.theme.palette();
    let t = props.theme.tokens();
    let ids = props.ids;
    let state = commit.read(cx);
    let disabled = !props.can_commit;
    let submitting = state.is_committing();
    let syncing_or_undoing = state.is_acting();
    let amend_checked = state.amend_last_commit();
    let operation = state.operation_state_for(&props.root).cloned();
    let operation_active = operation.is_some();
    let notice = state.notice_for(&props.root).map(str::to_owned);
    let sync_badge = state.branch_sync_for(&props.root).map(|s| {
        if s.ahead > 0 || s.behind > 0 {
            format!("↓{} ↑{}", s.behind, s.ahead)
        } else if s.upstream.is_some() {
            "已同步".to_owned()
        } else {
            "未关联上游".to_owned()
        }
    });
    let last_commit = state.last_commit_for(&props.root).cloned();

    let commit_for_continue = commit.downgrade();
    let root_for_continue = props.root.clone();
    let commit_for_abort = commit.downgrade();
    let root_for_abort = props.root.clone();
    let operation_banner = operation.map(|op| {
        let busy = syncing_or_undoing || submitting;
        let has_unresolved = op.unresolved_conflicts > 0;
        let can_continue = !has_unresolved && !busy;
        let (banner_bg, banner_border, title_color, title_text, hint_text) = if has_unresolved {
            (
                rgb(t.warning_tint),
                gpui::rgba((t.warning << 8) | 0x55),
                rgb(t.warning),
                format!(
                    "正在{} · 还有 {} 个冲突未解决",
                    op.kind.label(),
                    op.unresolved_conflicts
                ),
                format!(
                    "解决并暂存全部冲突文件后，可点击「{}」",
                    op.kind.continue_label()
                ),
            )
        } else {
            let hint = if op.kind == git_project::GitOperationKind::Merge {
                "点击「完成合并」提交合并结果（输入框留空将使用默认合并信息）".to_owned()
            } else {
                format!("所有冲突已解决，可点击「{}」", op.kind.continue_label())
            };
            (
                rgb(t.success_tint),
                gpui::rgba((t.success << 8) | 0x66),
                rgb(t.success),
                format!("正在{} · 冲突已全部解决", op.kind.label()),
                hint,
            )
        };

        let continue_btn = div()
            .id(ids.operation_continue)
            .debug_selector(move || ids.operation_continue.into())
            .px_2()
            .h(px(24.))
            .rounded(px(6.))
            .flex()
            .items_center()
            .justify_center()
            .text_size(px(11.))
            .font_weight(gpui::FontWeight::MEDIUM)
            .bg(rgb(if can_continue {
                t.accent
            } else {
                t.surface_muted
            }))
            .text_color(rgb(if can_continue {
                t.text_on_accent
            } else {
                t.text_muted
            }))
            .when(can_continue, |btn| {
                btn.cursor_pointer()
                    .hover(move |style| style.bg(rgb(t.accent_hover)))
                    .on_click(move |_, _, cx| {
                        let _ = commit_for_continue.update(cx, |state, cx| {
                            state.continue_operation(root_for_continue.clone(), cx);
                        });
                    })
            })
            .child(if busy {
                "处理中…"
            } else {
                op.kind.continue_label()
            });

        let continue_el = if has_unresolved {
            Tooltip::new(continue_btn, "请先解决并暂存所有冲突文件")
                .theme(props.theme)
                .render(cx)
                .into_any_element()
        } else {
            continue_btn.into_any_element()
        };

        let abort_btn = div()
            .id(ids.operation_abort)
            .debug_selector(move || ids.operation_abort.into())
            .px_2()
            .h(px(24.))
            .rounded(px(6.))
            .border_1()
            .border_color(rgb(t.border))
            .bg(rgb(t.surface))
            .flex()
            .items_center()
            .justify_center()
            .text_size(px(11.))
            .text_color(rgb(if busy { t.text_muted } else { t.danger }))
            .when(!busy, |btn| {
                btn.cursor_pointer()
                    .hover(move |style| style.bg(rgb(t.danger_tint)))
                    .on_click(move |_, _, cx| {
                        let _ = commit_for_abort.update(cx, |state, cx| {
                            state.abort_operation(root_for_abort.clone(), cx);
                        });
                    })
            })
            .child(op.kind.abort_label());

        div()
            .id(ids.operation_banner)
            .debug_selector(move || ids.operation_banner.into())
            .w_full()
            .min_w_0()
            .overflow_hidden()
            .p_2()
            .rounded(px(8.))
            .border_1()
            .border_color(banner_border)
            .bg(banner_bg)
            .flex()
            .flex_col()
            .gap_1p5()
            .child(
                div()
                    .text_size(px(11.))
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(title_color)
                    .child(title_text),
            )
            .child(
                div()
                    .text_size(px(10.))
                    .text_color(rgb(t.text_muted))
                    .child(hint_text),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .child(continue_el)
                    .child(abort_btn),
            )
    });

    let commit_for_amend = commit.downgrade();
    let root_for_amend = props.root.clone();
    let amend_checkbox = Checkbox::new("修改上次提交")
        .checked(amend_checked && !operation_active)
        .theme(props.theme)
        .on_change(move |_, _, cx| {
            let _ = commit_for_amend.update(cx, |state, cx| {
                state.toggle_amend(&root_for_amend, cx);
            });
        });

    let commit_for_sync = commit.downgrade();
    let root_for_sync = props.root.clone();
    let amend_row = (!operation_active).then(|| {
        div()
            .px_0p5()
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            .child(
                div()
                    .id(ids.amend)
                    .debug_selector(move || ids.amend.into())
                    .text_size(px(11.))
                    .child(amend_checkbox.render()),
            )
            .child(
                div()
                    .id(ids.sync)
                    .debug_selector(move || ids.sync.into())
                    .flex()
                    .items_center()
                    .gap_1()
                    .px_2()
                    .py_0p5()
                    .rounded(px(6.))
                    .text_size(px(11.))
                    .text_color(rgb(if syncing_or_undoing {
                        p.text_muted
                    } else {
                        p.accent
                    }))
                    .when(!syncing_or_undoing, |btn| {
                        btn.cursor_pointer()
                            .hover(move |style| style.bg(rgb(p.accent_tint)))
                            .on_click(move |_, _, cx| {
                                let _ = commit_for_sync.update(cx, |state, cx| {
                                    state.sync_branch(root_for_sync.clone(), cx);
                                });
                            })
                    })
                    .child("同步")
                    .when_some(sync_badge, |row, badge| {
                        row.child(
                            div()
                                .font_family(gpui_glint::code_font::family())
                                .text_size(px(10.))
                                .text_color(rgb(p.text_muted))
                                .child(badge),
                        )
                    }),
            )
    });

    let commit_for_push = commit.downgrade();
    let root_for_push = props.root.clone();
    let push_and_submit = div()
        .id(ids.push_and_submit)
        .debug_selector(move || ids.push_and_submit.into())
        .px_2()
        .h(px(24.))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(6.))
        .text_size(px(11.))
        .text_color(rgb(if disabled { p.text_muted } else { p.text }))
        .when(!disabled, |button| {
            button
                .cursor_pointer()
                .hover(move |style| style.bg(rgb(p.accent_tint)))
                .on_click(move |_, _, cx| {
                    let _ = commit_for_push.update(cx, |state, cx| {
                        state.run_commit(root_for_push.clone(), true, cx);
                    });
                })
        })
        .child("提交并推送");

    let commit_for_undo = commit.downgrade();
    let root_for_undo = props.root.clone();
    let bridge_for_log = props.bridge.clone();
    let last_commit_row = last_commit.map(|last| {
        let can_undo = last.can_undo_to_staged && !syncing_or_undoing && !submitting;
        let commit_id = last.id.clone();
        let bridge_for_open = bridge_for_log.clone();
        div()
            .id(ids.last_commit_bar)
            .debug_selector(move || ids.last_commit_bar.into())
            .w_full()
            .min_w_0()
            .flex()
            .items_center()
            .gap_2()
            .px_2()
            .py_1()
            .rounded(px(6.))
            .bg(rgb(p.panel))
            .text_size(px(11.))
            .child(
                div()
                    .id((ids.last_commit_bar, 0usize))
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_color(rgb(p.text_muted))
                    .when(bridge_for_open.is_some(), |label| {
                        label
                            .cursor_pointer()
                            .hover(move |style| style.text_color(rgb(p.text)))
                            .on_click(move |_, _, cx| {
                                if let Some(bridge) = &bridge_for_open {
                                    bridge.show_git_log_at_commit(commit_id.clone(), cx);
                                }
                            })
                    })
                    .child(format!("{} · {}", last.summary, last.date)),
            )
            .when(last.can_undo_to_staged, |row| {
                row.child(
                    div()
                        .id(ids.undo_last_commit)
                        .debug_selector(move || ids.undo_last_commit.into())
                        .px_1p5()
                        .py_0p5()
                        .rounded(px(4.))
                        .text_color(rgb(if can_undo { p.accent } else { p.text_muted }))
                        .when(can_undo, |btn| {
                            btn.cursor_pointer()
                                .hover(move |style| style.bg(rgb(p.accent_tint)))
                                .on_click(move |_, _, cx| {
                                    let _ = commit_for_undo.update(cx, |state, cx| {
                                        state.undo_last_commit(root_for_undo.clone(), cx);
                                    });
                                })
                        })
                        .child("撤销"),
                )
            })
    });

    let generating = props.generating;

    let commit_for_submit = commit.downgrade();
    let root_for_submit = props.root.clone();
    let submit = div()
        .id(ids.submit)
        .debug_selector(move || ids.submit.into())
        .size(px(24.))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .rounded_full()
        .when(disabled, |button| {
            button.bg(rgb(p.surface_subtle)).text_color(rgb(p.text_muted))
        })
        .when(!disabled, |button| {
            button
                .bg(rgb(p.accent))
                .text_color(rgb(0xffffff))
                .cursor_pointer()
                .hover(move |style| style.opacity(0.9))
                .on_click(move |_, _, cx| {
                    let _ = commit_for_submit.update(cx, |state, cx| {
                        state.run_commit(root_for_submit.clone(), false, cx);
                    });
                })
        })
        .child(if submitting {
            Icon::Spinner
                .render(13.)
                .with_animation(
                    ids.submit_spinner,
                    Animation::new(Duration::from_millis(900)).repeat(),
                    |spinner, delta| {
                        spinner.with_transformation(gpui::Transformation::rotate(gpui::radians(
                            std::f32::consts::TAU * delta,
                        )))
                    },
                )
                .into_any_element()
        } else {
            Icon::ArrowUp.render(14.).into_any_element()
        });

    let wand_enabled = !generating && !submitting && props.bridge.is_some();
    let bridge_for_wand = props.bridge.clone();
    let root_for_wand = props.root.clone();
    let entry_for_wand = entry.clone();
    let wand = div()
        .id(ids.generate)
        .debug_selector(move || ids.generate.into())
        .size(px(24.))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(6.))
        .text_color(rgb(if (wand_enabled && props.has_changes) || generating {
            p.accent
        } else {
            p.text_muted
        }))
        .when(wand_enabled, |button| {
            button
                .cursor_pointer()
                .hover(move |style| style.bg(rgb(p.accent_tint)))
                .on_click(move |_, _, cx| {
                    if let Some(bridge) = &bridge_for_wand {
                        bridge.generate_commit_message(
                            root_for_wand.clone(),
                            entry_for_wand.clone(),
                            cx,
                        );
                    }
                })
        })
        .child(if generating {
            Icon::Spinner
                .render(14.)
                .with_animation(
                    ids.generate_spinner,
                    Animation::new(Duration::from_millis(900)).repeat(),
                    |spinner, delta| {
                        spinner.with_transformation(gpui::Transformation::rotate(gpui::radians(
                            std::f32::consts::TAU * delta,
                        )))
                    },
                )
                .into_any_element()
        } else {
            Icon::Wand.render(15.).into_any_element()
        });

    let model = props.model_picker;

    let wand_tip = Tooltip::new(
        wand,
        if generating {
            "正在生成提交信息…"
        } else {
            "AI 生成提交信息"
        },
    )
    .theme(props.theme)
    .render(cx);

    let notice_row = notice.map(|msg| {
        let is_error = msg.contains("失败") || msg.contains("仍有");
        div()
            .px_1()
            .text_size(px(11.))
            .text_color(rgb(if is_error { t.danger } else { p.text_muted }))
            .child(msg)
    });

    Some(
        div()
            .debug_selector(move || ids.footer.into())
            .flex_shrink_0()
            .p(props.outer_padding)
            .flex()
            .flex_col()
            .gap_2()
            .children(operation_banner)
            .children(amend_row)
            .child(
                div()
                    .id(ids.message)
                    .key_context("DiffCommitMessage")
                    .w_full()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .p_2()
                    .rounded(props.card_radius)
                    .border_1()
                    .border_color(rgb(p.border))
                    .bg(rgb(props.card_bg))
                    .debug_selector(move || ids.message.into())
                    .child(
                        div()
                            .id(ids.message_scroll)
                            .max_h(props.max_editor_height)
                            .overflow_y_scroll()
                            .child(entry),
                    )
                    .child(
                        div()
                            .w_full()
                            .min_w_0()
                            .flex()
                            .items_center()
                            .gap_1()
                            .child(div().flex_shrink_0().child(wand_tip))
                            .child(div().flex_1().min_w_0().overflow_hidden().children(model))
                            .child(push_and_submit)
                            .child(
                                div().flex_shrink_0().child(
                                    Tooltip::new(
                                        submit,
                                        if submitting { "提交中…" } else { "提交" },
                                    )
                                    .theme(props.theme)
                                    .render(cx),
                                ),
                            ),
                    ),
            )
            .children(last_commit_row)
            .children(notice_row),
    )
}

