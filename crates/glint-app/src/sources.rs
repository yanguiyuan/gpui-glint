use crate::{
    Applications,
    backend::{MaintenanceOp, Manager, validate_tap_name},
    store::{CUSTOM_FEED_TEMPLATE, format_timestamp},
};
use gpui::{ClipboardItem, Context, ParentElement, Styled, div, prelude::*, px, rgb};
use gpui_glint::components::{Button, ButtonKind, ButtonSize, Icon, IndeterminateProgressBar};

impl Applications {
    pub(crate) fn render_sources_view(&self, cx: &mut Context<Self>) -> gpui::Div {
        let theme = self.theme(cx);
        let t = theme.tokens();

        let card = |title: &str, body: gpui::Div| {
            div()
                .w_full()
                .rounded(px(10.))
                .border_1()
                .border_color(rgb(t.border_subtle))
                .bg(rgb(t.surface))
                .p_3p5()
                .flex()
                .flex_col()
                .gap_2()
                .child(
                    div()
                        .text_size(px(13.5))
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .child(title.to_string()),
                )
                .child(body)
        };

        // 1. Homebrew Official JSON Store API
        let mut brew_api_body = div().flex().flex_col().gap_2().child(
            div()
                .text_size(px(12.))
                .text_color(rgb(t.text_secondary))
                .child(format!(
                    "已缓存 {} 款 Cask · {} 个 Formula · 上次同步: {}",
                    self.store_catalog.casks.len(),
                    self.store_catalog.formulae.len(),
                    format_timestamp(self.store_catalog.updated_at)
                )),
        );
        if self.store_syncing {
            brew_api_body = brew_api_body
                .child(IndeterminateProgressBar::new("apps-store-sync-bar").theme(self.theme(cx)));
        }
        if let Some(err) = &self.store_error {
            brew_api_body = brew_api_body.child(
                div()
                    .text_size(px(11.5))
                    .text_color(rgb(t.danger))
                    .child(err.clone()),
            );
        }
        brew_api_body = brew_api_body.child(
            div()
                .flex()
                .flex_wrap()
                .gap_2()
                .child(
                    Button::new(if self.store_syncing {
                        "同步中…"
                    } else {
                        "立即同步商店目录"
                    })
                    .icon(Icon::Refresh)
                    .kind(ButtonKind::Primary)
                    .size(ButtonSize::Small)
                    .theme(self.theme(cx))
                    .render()
                    .id("apps-src-sync-brew")
                    .on_click(cx.listener(|this, _, _, cx| this.sync_store_catalog(cx))),
                )
                .when(!self.store_catalog.is_empty(), |d| {
                    d.child(
                        Button::new("清除本地缓存")
                            .icon(Icon::Trash)
                            .kind(ButtonKind::Plain)
                            .size(ButtonSize::Small)
                            .theme(self.theme(cx))
                            .render()
                            .id("apps-src-clear-brew")
                            .on_click(cx.listener(|this, _, _, cx| this.clear_store_cache(cx))),
                    )
                }),
        );

        let mut scroll = div()
            .id("apps-sources-view")
            .debug_selector(|| "apps-sources-view".into())
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap_3()
            .child(card(
                "Homebrew 官方软件商店源 (formulae.brew.sh)",
                brew_api_body,
            ));

        // 2. Homebrew Taps
        if !cfg!(windows) && self.inventory.has_brew() {
            let mut taps_list = div().flex().flex_wrap().gap_1p5();
            if self.inventory.brew_taps.is_empty() {
                taps_list = taps_list.child(
                    div()
                        .text_size(px(12.))
                        .text_color(rgb(t.text_muted))
                        .child("未检测到已添加的第三方 Tap"),
                );
            } else {
                for tap in &self.inventory.brew_taps {
                    let is_core = matches!(tap.as_str(), "homebrew/core" | "homebrew/cask");
                    let tap_name = tap.clone();
                    taps_list = taps_list.child(
                        div()
                            .px_2()
                            .py_1()
                            .rounded(px(6.))
                            .bg(rgb(t.surface_subtle))
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .text_size(px(11.5))
                            .child(tap.clone())
                            .when(!is_core, |d| {
                                d.child(
                                    Button::new("")
                                        .icon(Icon::Close)
                                        .kind(ButtonKind::Ghost)
                                        .size(ButtonSize::Mini)
                                        .theme(self.theme(cx))
                                        .render()
                                        .id(gpui::ElementId::Name(
                                            format!("apps-untap-{tap_name}").into(),
                                        ))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.pending_maintenance =
                                                Some(MaintenanceOp::BrewUntap(tap_name.clone()));
                                            cx.notify();
                                        })),
                                )
                            }),
                    );
                }
            }

            let tap_body = div()
                .flex()
                .flex_col()
                .gap_2()
                .child(taps_list)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(div().flex_1().min_w_0().child(self.tap_input.clone()))
                        .child(
                            Button::new("添加 Tap")
                                .icon(Icon::Plus)
                                .kind(ButtonKind::Tinted)
                                .size(ButtonSize::Small)
                                .theme(self.theme(cx))
                                .render()
                                .id("apps-src-add-tap")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    let raw = this.tap_input.read(cx).value().to_string();
                                    match validate_tap_name(&raw) {
                                        Ok(tap) => {
                                            this.tap_feedback = None;
                                            this.pending_maintenance =
                                                Some(MaintenanceOp::BrewTap(tap));
                                        }
                                        Err(e) => {
                                            this.tap_feedback = Some(e);
                                        }
                                    }
                                    cx.notify();
                                })),
                        ),
                )
                .when_some(self.tap_feedback.clone(), |d, msg| {
                    d.child(
                        div()
                            .text_size(px(11.5))
                            .text_color(rgb(t.danger))
                            .child(msg),
                    )
                });
            scroll = scroll.child(card("Homebrew Tap 第三方源", tap_body));
        }

        // 3. Cross-platform Open-Source Package Managers
        let mgr_line = |mgr: Manager, action: Option<(&'static str, MaintenanceOp)>| {
            let path = self.inventory.manager_path(mgr);
            let count = self.inventory.ecosystem_count(mgr);
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap_2()
                .py_1()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .min_w_0()
                        .child(
                            div()
                                .size(px(8.))
                                .rounded_full()
                                .bg(rgb(if path.is_some() {
                                    t.success
                                } else {
                                    t.text_muted
                                })),
                        )
                        .child(div().font_weight(gpui::FontWeight::MEDIUM).child(mgr.name()))
                        .child(
                            div()
                                .text_size(px(11.))
                                .text_color(rgb(t.text_muted))
                                .child(if path.is_some() {
                                    format!("已检测到 · {count} 个应用")
                                } else {
                                    "未检测到".into()
                                }),
                        ),
                )
                .when_some(action, |d, (label, op)| {
                    d.child(
                        Button::new(label)
                            .kind(ButtonKind::Tinted)
                            .size(ButtonSize::Mini)
                            .theme(self.theme(cx))
                            .render()
                            .id(gpui::ElementId::Name(
                                format!("apps-src-action-{:?}", mgr).into(),
                            ))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.pending_maintenance = Some(op.clone());
                                cx.notify();
                            })),
                    )
                })
        };

        let cross_body = div()
            .flex()
            .flex_col()
            .gap_1()
            .child(mgr_line(
                Manager::Scoop,
                self.inventory
                    .manager_path(Manager::Scoop)
                    .map(|_| ("添加 extras bucket", MaintenanceOp::ScoopBucketAdd("extras".into()))),
            ))
            .child(mgr_line(
                Manager::Flatpak,
                self.inventory
                    .manager_path(Manager::Flatpak)
                    .map(|_| ("确保 Flathub 源", MaintenanceOp::FlatpakAddFlathub)),
            ))
            .child(mgr_line(Manager::Mas, None));
        scroll = scroll.child(card(
            "跨平台开源应用源 (Scoop / Flatpak·Flathub / Mac App Store)",
            cross_body,
        ));

        // 4. Custom JSON Feeds
        let mut feeds_body = div().flex().flex_col().gap_2();
        if self.custom_feeds.is_empty() {
            feeds_body = feeds_body.child(
                div()
                    .text_size(px(12.))
                    .text_color(rgb(t.text_muted))
                    .child("尚未订阅自定义 JSON 软件清单。支持 https://、http:// 或本地 file:// JSON 文件。"),
            );
        } else {
            for feed in &self.custom_feeds {
                let url_refresh = feed.url.clone();
                let url_rm = feed.url.clone();
                let is_syncing = self.feed_syncing.as_deref() == Some(feed.url.as_str());
                feeds_body = feeds_body.child(
                    div()
                        .rounded(px(8.))
                        .p_2p5()
                        .bg(rgb(t.surface_subtle))
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .child(
                            div()
                                .min_w_0()
                                .flex_1()
                                .flex()
                                .flex_col()
                                .gap(px(2.))
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap_2()
                                        .child(
                                            div()
                                                .font_weight(gpui::FontWeight::MEDIUM)
                                                .child(feed.name.clone()),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(11.))
                                                .text_color(rgb(t.text_muted))
                                                .child(format!(
                                                    "{} 项 · {}",
                                                    feed.entries.len(),
                                                    format_timestamp(feed.updated_at)
                                                )),
                                        ),
                                )
                                .child(
                                    div()
                                        .truncate()
                                        .text_size(px(11.))
                                        .text_color(rgb(t.text_muted))
                                        .child(feed.url.clone()),
                                )
                                .when_some(feed.last_error.clone(), |d, e| {
                                    d.child(
                                        div()
                                            .text_size(px(11.))
                                            .text_color(rgb(t.danger))
                                            .child(e),
                                    )
                                }),
                        )
                        .child(
                            div()
                                .flex_shrink_0()
                                .flex()
                                .gap_1()
                                .child(
                                    Button::new(if is_syncing { "刷新中…" } else { "刷新" })
                                        .kind(ButtonKind::Tinted)
                                        .size(ButtonSize::Mini)
                                        .theme(self.theme(cx))
                                        .render()
                                        .id(gpui::ElementId::Name(
                                            format!("apps-feed-refresh-{url_refresh}").into(),
                                        ))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.sync_custom_feed(url_refresh.clone(), cx);
                                        })),
                                )
                                .child(
                                    Button::new("删除")
                                        .kind(ButtonKind::DangerTinted)
                                        .size(ButtonSize::Mini)
                                        .theme(self.theme(cx))
                                        .render()
                                        .id(gpui::ElementId::Name(
                                            format!("apps-feed-rm-{url_rm}").into(),
                                        ))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.remove_custom_feed(&url_rm, cx);
                                        })),
                                ),
                        ),
                );
            }
        }

        feeds_body = feeds_body
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().flex_1().min_w_0().child(self.feed_input.clone()))
                    .child(
                        Button::new("添加订阅源")
                            .icon(Icon::Plus)
                            .kind(ButtonKind::Primary)
                            .size(ButtonSize::Small)
                            .theme(self.theme(cx))
                            .render()
                            .id("apps-src-add-feed")
                            .on_click(cx.listener(|this, _, _, cx| {
                                let url = this.feed_input.read(cx).value().trim().to_string();
                                if !url.is_empty() {
                                    this.sync_custom_feed(url, cx);
                                    this.feed_input
                                        .update(cx, |f, cx| f.set_value("", cx));
                                }
                            })),
                    )
                    .child(
                        Button::new("复制 JSON 模板")
                            .icon(Icon::Copy)
                            .kind(ButtonKind::Plain)
                            .size(ButtonSize::Small)
                            .theme(self.theme(cx))
                            .render()
                            .id("apps-src-copy-feed-tpl")
                            .on_click(|_, _, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(
                                    CUSTOM_FEED_TEMPLATE.into(),
                                ));
                            }),
                    ),
            )
            .when_some(self.feed_feedback.clone(), |d, msg| {
                d.child(
                    div()
                        .text_size(px(11.5))
                        .text_color(rgb(t.text_muted))
                        .child(msg),
                )
            });

        scroll = scroll.child(card("自定义 JSON 软件清单订阅源", feeds_body));

        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(
                        div()
                            .text_size(px(17.))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child("软件源管理"),
                    )
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(rgb(t.text_muted))
                            .child("管理 Homebrew 官方目录缓存、Tap 第三方源、跨平台开源源及自定义 JSON 订阅"),
                    ),
            )
            .child(scroll)
    }
}
