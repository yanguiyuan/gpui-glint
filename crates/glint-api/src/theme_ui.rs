//! Theme switching and propagation to workbench controls.

use super::*;

impl Workbench {
    pub(super) fn theme(&self, cx: &App) -> ThemePreset {
        gpui_glint::theme::active_theme(cx)
    }

    pub(super) fn sync_theme_state(&mut self, cx: &mut Context<Self>) {
        let theme = self.theme(cx);
        if theme.is_dark() {
            self.preferred_dark_theme = theme;
        } else {
            self.preferred_light_theme = theme;
        }
        self.endpoint.update(cx, |field, cx| {
            field.set_options(
                [
                    "GET", "POST", "PUT", "PATCH", "DELETE", "HEAD", "OPTIONS", "WS",
                ]
                .map(|s| SelectOption::new(s, s).color(theme.color(method_color(s)))),
                cx,
            );
        });
        self.sync_pair_tables(cx);
        cx.notify();
    }

    pub(super) fn toggle_theme(&mut self, cx: &mut Context<Self>) {
        let next = if self.theme(cx).is_dark() {
            self.preferred_light_theme
        } else {
            self.preferred_dark_theme
        };
        gpui_glint::theme::set_active_theme(cx, next);
    }
}
