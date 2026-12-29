use super::*;

/// Shared confirmation for request rows and directory defaults.
pub(super) fn delete_popover(
    selector: String,
    label: String,
    open: bool,
    theme: ThemePreset,
    on_change: impl Fn(bool, &mut Window, &mut App) + Clone + 'static,
    on_confirm: impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static,
) -> Popover {
    let trigger_selector = selector.clone();
    let cancel_selector = format!("{selector}-cancel");
    let confirm_selector = format!("{selector}-confirm");
    let title = if label.trim().is_empty() {
        "删除此空行？".to_owned()
    } else {
        format!("删除“{label}”这一行？")
    };
    gpui_glint::components::ConfirmPopover::new(
        format!("{selector}-popover"),
        IconButton::new(Icon::Close, "删除行")
            .plain()
            .theme(theme)
            .render()
            .size(px(22.))
            .debug_selector(move || trigger_selector.clone()),
        title,
    )
    .cancel_kind(ButtonKind::Gray)
    .cancel_debug_selector(cancel_selector)
    .confirm_debug_selector(confirm_selector)
    .theme(theme)
    .width(260.)
    .trigger_height(22.)
    .padding(12.)
    .open(open)
    .on_open_change(on_change)
    .on_confirm(on_confirm)
    .into_popover()
}
