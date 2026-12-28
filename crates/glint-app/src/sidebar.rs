use crate::{
    Applications, NavView,
    catalog::Category,
};
use gpui::{Context, ParentElement, Styled, div, prelude::*, px, rgb};
use gpui_glint::components::Icon;

pub(crate) struct SidebarCounts {
    pub all: usize,
    pub store: usize,
    pub sources: usize,
    pub installed: usize,
    pub outdated: usize,
    pub desktop_apps: usize,
    pub ecosystem_tools: usize,
    pub other_installed: usize,
    pub workspace_missing: usize,
    pub doctor_issues: usize,
    pub categories: Vec<(Category, usize)>,
}

impl Applications {
    pub(crate) fn render_sidebar(
        &self,
        counts: &SidebarCounts,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let theme = self.theme(cx);
        let t = theme.tokens();
        let active = self.nav_view;

        let nav_item = |id: &'static str,
                        debug: &'static str,
                        view: NavView,
                        icon: Icon,
                        label: &'static str,
                        count: Option<usize>,
                        badge_color: Option<u32>,
                        cx: &mut Context<Self>| {
            let selected = active == view;
            let mut row = div()
                .id(id)
                .debug_selector(|| debug.into())
                .w_full()
                .h(px(30.))
                .px_2()
                .rounded(px(7.))
                .cursor_pointer()
                .flex()
                .items_center()
                .gap_2()
                .text_size(px(12.5))
                .when(selected, |d| {
                    d.bg(rgb(t.accent_tint))
                        .text_color(rgb(t.accent))
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .hover(|s| s.bg(rgb(t.accent_tint_hover)))
                })
                .when(!selected, |d| {
                    d.text_color(rgb(t.text_secondary))
                        .hover(|s| s.bg(rgb(t.surface_hover)))
                })
                .child(icon.render(14.).text_color(rgb(if selected {
                    t.accent
                } else {
                    t.text_muted
                })))
                .child(div().flex_1().min_w_0().truncate().child(label))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.nav_view = view;
                    cx.notify();
                }));
            if let Some(n) = count {
                let is_alert = badge_color.is_some() && n > 0;
                row = row.child(
                    div()
                        .text_size(px(11.))
                        .px_1p5()
                        .rounded(px(999.))
                        .when(is_alert, |d| {
                            let c = badge_color.unwrap();
                            d.bg(rgb(if c == t.warning {
                                t.warning_tint
                            } else if c == t.danger {
                                t.danger_tint
                            } else {
                                t.accent_tint
                            }))
                            .text_color(rgb(c))
                            .font_weight(gpui::FontWeight::MEDIUM)
                        })
                        .when(!is_alert, |d| d.text_color(rgb(t.text_muted)))
                        .child(n.to_string()),
                );
            }
            row
        };

        let section_title = |label: &'static str| {
            div()
                .px_2()
                .pt_3()
                .pb_1()
                .text_size(px(10.5))
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(rgb(t.text_muted))
                .child(label)
        };

        let mut list = div()
            .id("apps-sidebar-scroll")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap(px(2.))
            .child(
                div()
                    .px_2()
                    .pt_1()
                    .pb_1()
                    .text_size(px(10.5))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(rgb(t.text_muted))
                    .child("视图"),
            )
            .child(nav_item(
                "apps-nav-all",
                "apps-nav-all",
                NavView::All,
                Icon::Box,
                "全部工具",
                Some(counts.all),
                None,
                cx,
            ))
            .child(nav_item(
                "apps-nav-store",
                "apps-nav-store",
                NavView::Store,
                Icon::Compass,
                "应用商店",
                (counts.store > 0).then_some(counts.store),
                None,
                cx,
            ))
            .child(nav_item(
                "apps-nav-installed",
                "apps-nav-installed",
                NavView::Installed,
                Icon::CheckCircle,
                "已安装",
                Some(counts.installed),
                None,
                cx,
            ))
            .child(nav_item(
                "apps-nav-outdated",
                "apps-nav-outdated",
                NavView::Outdated,
                Icon::Upload,
                "可更新",
                Some(counts.outdated),
                (counts.outdated > 0).then_some(t.warning),
                cx,
            ))
            .child(nav_item(
                "apps-nav-desktop",
                "apps-nav-desktop",
                NavView::DesktopApps,
                Icon::Folders,
                "桌面应用",
                Some(counts.desktop_apps),
                None,
                cx,
            ))
            .child(nav_item(
                "apps-nav-eco",
                "apps-nav-eco",
                NavView::EcosystemTools,
                Icon::Sparkles,
                "生态工具",
                Some(counts.ecosystem_tools),
                None,
                cx,
            ))
            .child(nav_item(
                "apps-nav-other",
                "apps-nav-other",
                NavView::OtherInstalled,
                Icon::List,
                "其他已安装",
                Some(counts.other_installed),
                None,
                cx,
            ))
            .child(section_title("分类"));

        for &(cat, count) in &counts.categories {
            let (id, debug) = match cat {
                Category::Languages => ("apps-cat-lang", "apps-cat-lang"),
                Category::PackagesBuild => ("apps-cat-build", "apps-cat-build"),
                Category::Terminal => ("apps-cat-term", "apps-cat-term"),
                Category::CloudOps => ("apps-cat-cloud", "apps-cat-cloud"),
                Category::DesktopApps => ("apps-cat-desk", "apps-cat-desk"),
                Category::EcosystemTools => ("apps-cat-eco", "apps-cat-eco"),
                Category::Plugins => ("apps-cat-plugin", "apps-cat-plugin"),
                Category::OtherInstalled => ("apps-cat-other", "apps-cat-other"),
            };
            list = list.child(nav_item(
                id,
                debug,
                NavView::Category(cat),
                cat.icon(),
                cat.label(),
                Some(count),
                None,
                cx,
            ));
        }

        list = list
            .child(section_title("系统与工作区"))
            .child(nav_item(
                "apps-nav-workspace",
                "apps-nav-workspace",
                NavView::Workspace,
                Icon::Folder,
                "项目工具链",
                (counts.workspace_missing > 0).then_some(counts.workspace_missing),
                (counts.workspace_missing > 0).then_some(t.warning),
                cx,
            ))
            .child(nav_item(
                "apps-nav-sources",
                "apps-nav-sources",
                NavView::Sources,
                Icon::Link,
                "软件源管理",
                (counts.sources > 0).then_some(counts.sources),
                None,
                cx,
            ))
            .child(nav_item(
                "apps-nav-doctor",
                "apps-nav-doctor",
                NavView::Doctor,
                Icon::Shield,
                "环境诊断",
                (counts.doctor_issues > 0).then_some(counts.doctor_issues),
                (counts.doctor_issues > 0).then_some(t.warning),
                cx,
            ));

        let manager_badge = |name: &str, present: bool, version: Option<&str>| {
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap_2()
                .text_size(px(11.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1p5()
                        .child(
                            div()
                                .size(px(6.))
                                .rounded_full()
                                .bg(rgb(if present { t.success } else { t.text_muted })),
                        )
                        .child(div().text_color(rgb(t.text_secondary)).child(name.to_string())),
                )
                .child(
                    div()
                        .truncate()
                        .text_color(rgb(t.text_muted))
                        .child(if present {
                            version.unwrap_or("已就绪").to_string()
                        } else {
                            "未安装".into()
                        }),
                )
        };

        let footer = div()
            .pt_2()
            .mt_2()
            .border_t_1()
            .border_color(rgb(t.border_subtle))
            .flex()
            .flex_col()
            .gap_1p5()
            .px_1()
            .child(manager_badge(
                "mise",
                self.inventory.has_mise(),
                self.inventory.mise_version.as_deref(),
            ))
            .when(!cfg!(windows), |d| {
                d.child(manager_badge(
                    "Homebrew",
                    self.inventory.has_brew(),
                    self.inventory.brew_version.as_deref(),
                ))
            })
            .when(cfg!(windows), |d| {
                d.child(manager_badge(
                    "WinGet",
                    self.inventory.has_winget(),
                    self.inventory.winget_version.as_deref(),
                ))
            });
        let mut eco_summary = Vec::new();
        for &mgr in crate::backend::Manager::ECOSYSTEM_ALL {
            let n = self.inventory.ecosystem_count(mgr);
            if n > 0 {
                eco_summary.push(format!("{} {n}", mgr.short_name()));
            }
        }
        let footer = footer.when(!eco_summary.is_empty(), |d| {
            d.child(
                div()
                    .pt_1()
                    .text_size(px(10.5))
                    .text_color(rgb(t.text_muted))
                    .child(eco_summary.join(" · ")),
            )
        });

        div()
            .debug_selector(|| "apps-sidebar".into())
            .size_full()
            .p_2()
            .flex()
            .flex_col()
            .bg(rgb(t.panel))
            .child(list)
            .child(footer)
    }
}
