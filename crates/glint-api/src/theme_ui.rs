//! Theme switching and propagation to workbench controls.

use super::*;

impl Workbench {
    pub(super) fn toggle_theme(&mut self, cx: &mut Context<Self>) {
        self.set_theme(
            if self.theme.is_dark() {
                self.preferred_light_theme
            } else {
                self.preferred_dark_theme
            },
            cx,
        );
    }

    pub(super) fn set_theme(&mut self, theme: ThemePreset, cx: &mut Context<Self>) {
        self.mcp_history
            .update(cx, |view, cx| view.set_theme(theme, cx));
        self.update
            .update(cx, |panel, cx| panel.set_theme(theme, cx));
        self.ws
            .decoder_select
            .update(cx, |select, cx| select.set_theme(theme, cx));
        self.ws
            .format_select
            .update(cx, |select, cx| select.set_theme(theme, cx));
        self.ws
            .output
            .update(cx, |output, cx| output.set_theme(theme, cx));
        self.theme = theme;
        if theme.is_dark() {
            self.preferred_dark_theme = theme;
        } else {
            self.preferred_light_theme = theme;
        }
        if self.directory_settings.is_some() {
            self.sync_reference_inputs(cx);
        }
        self.curl
            .update(cx, |dialog, cx| dialog.set_theme(theme, cx));
        self.toasts.update(cx, |host, cx| host.set_theme(theme, cx));
        self.plugin_workspace
            .update(cx, |ws, cx| ws.set_theme(theme, cx));
        self.sync_groups(cx);
        self.sync_pair_tables(cx);
        self.response_headers_table
            .update(cx, |table, cx| table.set_theme(theme, cx));
        for entry in self.response_header_entries.iter().flatten() {
            entry.update(cx, |entry, cx| entry.set_theme(theme, cx));
        }
        for entry in [
            &self.filter,
            &self.history_search,
            &self.response_search,
            &self.group_name,
            &self.request_name,
            &self.version_tag_input,
        ] {
            entry.update(cx, |e, cx| e.set_theme(theme, cx));
        }
        self.workspaces
            .update(cx, |dialog, cx| dialog.set_theme(theme, cx));
        self.workspace_transfer
            .update(cx, |dialog, cx| dialog.set_theme(theme, cx));
        self.variables
            .update(cx, |view, cx| view.set_theme(theme, cx));
        self.proxy.update(cx, |view, cx| view.set_theme(theme, cx));
        for row in self
            .params
            .iter()
            .chain(self.headers.iter())
            .chain(self.cookies.iter())
            .chain(self.form.iter())
            .chain(self.extractors.iter())
        {
            for entry in [&row.key, &row.value, &row.note] {
                entry.update(cx, |e, cx| e.set_theme(theme, cx));
            }
        }
        for editor in [&self.body, &self.response, &self.request_preview] {
            editor.update(cx, |e, cx| e.set_theme(theme, cx));
        }
        self.endpoint.update(cx, |field, cx| {
            field.set_theme(theme, cx);
            field.set_options(
                [
                    "GET", "POST", "PUT", "PATCH", "DELETE", "HEAD", "OPTIONS", "WS",
                ]
                .map(|s| SelectOption::new(s, s).color(theme.color(method_color(s)))),
                cx,
            );
        });
        for field in self
            .oauth
            .fields
            .iter()
            .chain([&self.oauth.secret, &self.oauth.callback])
            .chain(self.oauth.inherited_fields.iter())
        {
            field.update(cx, |entry, cx| entry.set_theme(theme, cx));
        }
        self.authentication
            .update(cx, |field, cx| field.set_theme(theme, cx));
        self.environment.update(cx, |e, cx| e.set_theme(theme, cx));
        self.commands.update(cx, |e, cx| e.set_theme(theme, cx));
        cx.notify();
    }
}
