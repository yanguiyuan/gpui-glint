#![cfg_attr(
    all(target_os = "windows", not(debug_assertions)),
    windows_subsystem = "windows"
)]
use glint_vault::VaultPage;
use gpui::{
    App, AppContext, Bounds, Context, Entity, FontWeight, Render, TitlebarOptions, Window,
    WindowBounds, WindowOptions, div, point, prelude::*, px, size,
};
use gpui_glint::{
    components::{
        AppLayout, GlintAssets, Icon, IconButton, bind_text_entry_keys, window_drag_region,
    },
    theme::ThemePreset,
};
struct Workspace {
    page: Entity<VaultPage>,
}
impl Render for Workspace {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = gpui_glint::theme::active_theme(cx);
        let topbar = div()
            .size_full()
            .flex()
            .items_center()
            .gap_3()
            .pl(px(if cfg!(target_os = "macos") { 80. } else { 16. }))
            .pr_3()
            .child(Icon::Key.render(18.))
            .child(div().font_weight(FontWeight::SEMIBOLD).child("Glint Vault"))
            .child(window_drag_region())
            .child(
                IconButton::new(Icon::HalfCircle, "切换明暗主题")
                    .theme(theme)
                    .render()
                    .on_click(cx.listener(|_, _, _, cx| {
                        let next = if gpui_glint::theme::active_theme(cx).is_dark() {
                            ThemePreset::Moonstone
                        } else {
                            ThemePreset::DarkObsidian
                        };
                        gpui_glint::theme::set_active_theme(cx, next);
                    })),
            );
        AppLayout::new(topbar, div(), self.page.clone())
            .sidebar_visible(false)
            .theme(theme)
    }
}
fn main() {
    gpui_platform::application()
        .with_assets(GlintAssets)
        .run(|cx: &mut App| {
            bind_text_entry_keys(cx);
            gpui_glint::theme::set_active_theme(cx, ThemePreset::Moonstone);
            cx.on_window_closed(|cx, _| {
                if cx.windows().is_empty() {
                    cx.quit();
                }
            })
            .detach();
            let bounds = Bounds::centered(None, size(px(1100.), px(760.)), cx);
            cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    window_min_size: Some(size(px(760.), px(580.))),
                    titlebar: Some(TitlebarOptions {
                        title: Some("Glint Vault".into()),
                        appears_transparent: true,
                        traffic_light_position: Some(point(px(16.), px(14.))),
                    }),
                    ..Default::default()
                },
                |_, cx| {
                    cx.new(|cx| Workspace {
                        page: cx.new(|cx| VaultPage::new(glint_vault::default_path(), cx)),
                    })
                },
            )
            .expect("无法打开密码箱窗口");
            cx.activate(true);
        });
}
