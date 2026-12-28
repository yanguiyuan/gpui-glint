use crate::{
    Applications, NavView,
    backend::{Action, Manager, Operation, Row},
    store::{self, StoreCategory},
};
use gpui::{Context, IntoElement, Render, Window, div, prelude::*, px, rgb};
use gpui_glint::components::{
    Button, ButtonKind, ButtonSize, Dialog, Icon, IndeterminateProgressBar, Scrollbar, SearchInput,
    WorkspaceSlots, WorkspaceStatusBar,
};

impl Render for Applications {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.theme(cx);
        let t = theme.tokens();
        let viewport_width = window.viewport_size().width;
        let compact = viewport_width < px(780.);
        let wide_inspector = viewport_width >= px(960.);

        let query = self.search.read(cx).value().trim().to_lowercase();

        // Populate registry search cache only when query changes.
        if !query.is_empty()
            && matches!(
                self.nav_view,
                NavView::All | NavView::OtherInstalled | NavView::EcosystemTools
            )
            && self.registry_search_cache.0 != query
        {
            let reg_tools = self
                .inventory
                .search_registry(&query, &self.cache.all_tools, 12);
            let reg_rows = self.inventory.rows(&reg_tools);
            self.registry_search_cache = (query.clone(), reg_rows);
        }

        let outdated_ops: Vec<Operation> = self
            .cache
            .rows
            .iter()
            .filter(|r| r.outdated.is_some() && r.available && self.active(r).is_none())
            .map(|r| Operation(r.clone(), Action::Update))
            .collect();

        let topbar = div()
            .size_full()
            .flex()
            .items_center()
            .gap_2()
            .pr_2()
            .when(!compact, |d| {
                d.child(
                    Button::new("")
                        .icon(Icon::Sidebar)
                        .kind(ButtonKind::Ghost)
                        .size(ButtonSize::Small)
                        .theme(self.theme(cx))
                        .render()
                        .id("apps-sidebar-toggle")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.sidebar_open = !this.sidebar_open;
                            cx.notify();
                        })),
                )
            })
            .child(
                div().flex_1().min_w_0().max_w(px(360.)).child(
                    SearchInput::new("")
                        .pill()
                        .full_width()
                        .control(self.search.clone())
                        .theme(self.theme(cx))
                        .render(),
                ),
            )
            .child(
                Button::new(if self.checking_outdated {
                    "检查中…"
                } else {
                    "检查更新"
                })
                .icon(Icon::Upload)
                .kind(ButtonKind::Plain)
                .size(ButtonSize::Small)
                .theme(self.theme(cx))
                .render()
                .id("apps-check-outdated")
                .on_click(cx.listener(|this, _, _, cx| this.check_outdated(cx))),
            )
            .child(
                Button::new(if self.scanning {
                    "检测中…"
                } else {
                    "刷新"
                })
                .icon(Icon::Refresh)
                .kind(ButtonKind::Plain)
                .size(ButtonSize::Small)
                .theme(self.theme(cx))
                .render()
                .id("apps-refresh")
                .on_click(cx.listener(|this, _, _, cx| this.refresh(cx))),
            );

        if self.nav_view == NavView::Store
            && self.auto_store_sync_enabled
            && self.store_catalog.is_empty()
            && !self.store_syncing
        {
            self.auto_store_sync_enabled = false;
            self.sync_store_catalog(cx);
        }

        let main_area = match self.nav_view {
            NavView::Doctor => div()
                .flex_1()
                .min_h_0()
                .min_w_0()
                .p_4()
                .flex()
                .flex_col()
                .child(self.render_doctor_view(cx)),
            NavView::Sources => div()
                .flex_1()
                .min_h_0()
                .min_w_0()
                .p_4()
                .flex()
                .flex_col()
                .child(self.render_sources_view(cx)),
            NavView::Workspace => div()
                .flex_1()
                .min_h_0()
                .min_w_0()
                .p_4()
                .flex()
                .flex_col()
                .child(self.render_workspace_view(cx)),
            NavView::Store => {
                let mut cat_pills = div().flex().flex_wrap().items_center().gap_1();
                for &cat in StoreCategory::ALL {
                    let selected = self.store_category == cat;
                    cat_pills = cat_pills.child(
                        Button::new(cat.label())
                            .kind(if selected {
                                ButtonKind::Tinted
                            } else {
                                ButtonKind::Ghost
                            })
                            .size(ButtonSize::Mini)
                            .theme(self.theme(cx))
                            .render()
                            .id(gpui::ElementId::Name(format!("apps-sc-{cat:?}").into()))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.store_category = cat;
                                cx.notify();
                            })),
                    );
                }
                let subtitle = if self.store_catalog.is_empty() {
                    format!(
                        "内置 {} 款精选开源应用 · 同步可浏览全量 Homebrew Cask 与 Formula 目录",
                        self.curated_store.len()
                    )
                } else {
                    format!(
                        "已缓存 {} 款 Cask · {} 个 Formula · {}",
                        self.store_catalog.casks.len(),
                        self.store_catalog.formulae.len(),
                        store::format_timestamp(self.store_catalog.updated_at)
                    )
                };
                let mut header = div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(
                                div()
                                    .flex()
                                    .items_baseline()
                                    .gap_2p5()
                                    .child(
                                        div()
                                            .text_size(px(18.))
                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                            .child("应用商店"),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(11.5))
                                            .text_color(rgb(t.text_muted))
                                            .child(subtitle),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_1p5()
                                    .child(
                                        Button::new(if self.store_syncing {
                                            "同步中…"
                                        } else {
                                            "同步目录"
                                        })
                                        .icon(Icon::Refresh)
                                        .kind(ButtonKind::Tinted)
                                        .size(ButtonSize::Small)
                                        .theme(self.theme(cx))
                                        .render()
                                        .id("apps-store-sync")
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.sync_store_catalog(cx);
                                        })),
                                    )
                                    .child(
                                        Button::new("管理源")
                                            .icon(Icon::Link)
                                            .kind(ButtonKind::Plain)
                                            .size(ButtonSize::Small)
                                            .theme(self.theme(cx))
                                            .render()
                                            .id("apps-store-sources")
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.nav_view = NavView::Sources;
                                                cx.notify();
                                            })),
                                    ),
                            ),
                    )
                    .child(cat_pills);
                if self.store_syncing {
                    header = header.child(
                        IndeterminateProgressBar::new("apps-store-progress").theme(self.theme(cx)),
                    );
                }
                if let Some(err) = &self.store_error {
                    header = header.child(
                        div()
                            .text_size(px(12.))
                            .text_color(rgb(t.danger))
                            .child(err.clone()),
                    );
                }

                self.sync_visible_items(&query);
                let list_area = if self.visible_items.is_empty() {
                    div()
                        .flex_1()
                        .min_h_0()
                        .min_w_0()
                        .p_6()
                        .text_size(px(12.5))
                        .text_color(rgb(t.text_muted))
                        .child(match self.store_category {
                            StoreCategory::AllCasks | StoreCategory::AllFormulae
                                if self.store_catalog.is_empty() =>
                            {
                                "尚未缓存 Homebrew 全量目录，点击右上角「同步目录」即可拉取（支持代理与离线秒搜）"
                            }
                            StoreCategory::CustomFeeds if self.custom_feeds.is_empty() => {
                                "尚未添加自定义 JSON 订阅源，可前往「软件源管理」添加"
                            }
                            _ => "没有匹配的商店应用",
                        })
                        .into_any_element()
                } else {
                    let list_state = self.list_state.clone();
                    let vlist = gpui::list(
                        list_state.clone(),
                        cx.processor(|this: &mut Self, index: usize, _, cx| {
                            this.render_list_item(index, cx)
                        }),
                    )
                    .flex_1()
                    .min_h_0()
                    .w_full();
                    div()
                        .id("apps-store-list")
                        .flex_1()
                        .min_h_0()
                        .min_w_0()
                        .relative()
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .flex_1()
                                .min_h_0()
                                .w_full()
                                .pr_2()
                                .flex()
                                .flex_col()
                                .child(vlist),
                        )
                        .child(
                            Scrollbar::vertical_list(&list_state, &self.list_scrollbar)
                                .theme(self.theme(cx))
                                .render()
                                .absolute()
                                .top_0()
                                .bottom_0()
                                .right_0(),
                        )
                        .into_any_element()
                };

                div()
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
                    .p_4()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(header)
                    .child(list_area)
            }
            _ => {
                let (view_title, view_subtitle) = match self.nav_view {
                    NavView::All => (
                        "全部工具",
                        if cfg!(windows) {
                            "WinGet、mise 与语言生态全局工具"
                        } else {
                            "mise、Homebrew、Cask 与语言生态全局工具"
                        },
                    ),
                    NavView::Installed => ("已安装", "当前本机通过所有已检测源安装的软件"),
                    NavView::Outdated => ("可更新", "检测到有新版本可用的软件包"),
                    NavView::DesktopApps => ("桌面应用", "Homebrew Cask 管理的图形桌面应用"),
                    NavView::EcosystemTools => (
                        "生态工具",
                        "npm / pnpm / Bun / Cargo / uv / pipx / Go 全局工具",
                    ),
                    NavView::OtherInstalled => ("其他已安装", "清单外已检测到的本机 CLI（已按 brew leaves 过滤）"),
                    NavView::Category(cat) => (cat.label(), "按分类浏览受管工具与环境"),
                    _ => ("应用管理", ""),
                };

                let mut header_actions = div().flex_shrink_0().flex().items_center().gap_2();
                if !outdated_ops.is_empty() {
                    let batch = outdated_ops.clone();
                    let n = batch.len();
                    header_actions = header_actions.child(
                        Button::new(format!("全部更新 ({n})"))
                            .icon(Icon::Upload)
                            .kind(ButtonKind::Primary)
                            .size(ButtonSize::Small)
                            .theme(self.theme(cx))
                            .render()
                            .id("apps-batch-update")
                            .debug_selector(|| "apps-batch-update".into())
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.pending_batch = Some(batch.clone());
                                cx.notify();
                            })),
                    );
                }
                if !compact {
                    header_actions = header_actions.child(
                        Button::new("快照")
                            .icon(Icon::Download)
                            .kind(ButtonKind::Tinted)
                            .size(ButtonSize::Small)
                            .theme(self.theme(cx))
                            .render()
                            .id("apps-open-snapshot")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.snapshot_open = true;
                                this.snapshot_import_feedback = None;
                                cx.notify();
                            })),
                    );
                }

                let mut filter_bar = div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_2();
                let mut source_pills = div().flex().flex_wrap().items_center().gap_1();
                let mut filter_options: Vec<Option<Manager>> = vec![None, Some(Manager::Mise)];
                if cfg!(windows) {
                    filter_options.push(Some(Manager::WinGet));
                } else {
                    filter_options.push(Some(Manager::Brew));
                    filter_options.push(Some(Manager::BrewCask));
                }
                for &m in &self.cache.active_eco_managers {
                    filter_options.push(Some(m));
                }
                for sf in filter_options {
                    let selected = self.source_filter == sf;
                    let label = sf.map(|m| m.short_name()).unwrap_or("全部");
                    source_pills = source_pills.child(
                        Button::new(label)
                            .kind(if selected {
                                ButtonKind::Tinted
                            } else {
                                ButtonKind::Ghost
                            })
                            .size(ButtonSize::Mini)
                            .theme(self.theme(cx))
                            .render()
                            .id(gpui::ElementId::Name(format!("apps-sf-{sf:?}").into()))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.source_filter = sf;
                                cx.notify();
                            })),
                    );
                }
                filter_bar = filter_bar.child(source_pills).child(
                    Button::new(format!("排序: {}", self.sort_mode.label()))
                        .icon(Icon::Sort)
                        .kind(ButtonKind::Ghost)
                        .size(ButtonSize::Mini)
                        .theme(self.theme(cx))
                        .render()
                        .id("apps-sort-toggle")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.sort_mode = this.sort_mode.next();
                            cx.notify();
                        })),
                );

                let mut header = div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(
                                div()
                                    .flex()
                                    .items_baseline()
                                    .gap_2p5()
                                    .child(
                                        div()
                                            .text_size(px(18.))
                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                            .child(view_title),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(11.5))
                                            .text_color(rgb(t.text_muted))
                                            .child(view_subtitle),
                                    ),
                            )
                            .child(header_actions),
                    )
                    .child(filter_bar);

                if !self.scanning && !self.inventory.has_mise() && !self.inventory.has_winget() {
                    header = header.child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .text_size(px(12.))
                            .child(if cfg!(windows) {
                                "请安装或更新应用安装程序以启用 WinGet"
                            } else {
                                "安装 mise 可管理更多工具和插件应用"
                            })
                            .child(
                                Button::new("安装指南")
                                    .kind(ButtonKind::Tinted)
                                    .size(ButtonSize::Small)
                                    .theme(self.theme(cx))
                                    .render()
                                    .on_click(|_, _, cx| {
                                        cx.open_url(if cfg!(windows) {
                                            "https://learn.microsoft.com/zh-cn/windows/package-manager/winget/"
                                        } else {
                                            "https://mise.jdx.dev/getting-started.html"
                                        })
                                    }),
                            ),
                    );
                }
                for warning in &self.inventory.warnings {
                    header = header.child(
                        div()
                            .text_size(px(12.))
                            .text_color(rgb(t.warning))
                            .child(warning.clone()),
                    );
                }

                // Sync virtualized list items (no-op unless cache/view/filter/sort/query changed).
                self.sync_visible_items(&query);

                let list_area = if self.visible_items.is_empty() {
                    div()
                        .flex_1()
                        .min_h_0()
                        .min_w_0()
                        .p_6()
                        .text_size(px(12.5))
                        .text_color(rgb(t.text_muted))
                        .child(if self.nav_view == NavView::Outdated {
                            "所有已检测软件均无可用更新（可点击顶部「检查更新」重新联网检测）"
                        } else {
                            "没有匹配的应用"
                        })
                        .into_any_element()
                } else {
                    let list_state = self.list_state.clone();
                    let vlist = gpui::list(
                        list_state.clone(),
                        cx.processor(|this: &mut Self, index: usize, _, cx| {
                            this.render_list_item(index, cx)
                        }),
                    )
                    .flex_1()
                    .min_h_0()
                    .w_full();
                    div()
                        .id("apps-list")
                        .flex_1()
                        .min_h_0()
                        .min_w_0()
                        .relative()
                        .flex()
                        .flex_col()
                        .child(div().flex_1().min_h_0().w_full().pr_2().flex().flex_col().child(vlist))
                        .child(
                            Scrollbar::vertical_list(&list_state, &self.list_scrollbar)
                                .theme(self.theme(cx))
                                .render()
                                .absolute()
                                .top_0()
                                .bottom_0()
                                .right_0(),
                        )
                        .into_any_element()
                };

                div()
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
                    .p_4()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(header)
                    .child(list_area)
            }
        };

        // Detail inspector (side-by-side on wide windows, dialog on narrow windows)
        let inspected_data = self.inspected_tool.as_deref().and_then(|tid| {
            let tool = self.cache.all_tools.iter().find(|t| t.id == tid)?.clone();
            let tool_rows: Vec<Row> = self
                .cache
                .rows
                .iter()
                .filter(|r| r.tool.id == tid)
                .cloned()
                .collect();
            Some((tool, tool_rows))
        });

        let mut body_row = div()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .flex()
            .child(main_area);
        if wide_inspector
            && let Some((ref tool, ref tool_rows)) = inspected_data
        {
            body_row = body_row.child(self.render_detail_inspector(tool, tool_rows, false, cx));
        }

        let mut content = div()
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .text_size(px(13.))
            .text_color(rgb(t.text))
            .bg(rgb(t.surface))
            .child(body_row);

        if !self.jobs.is_empty() {
            content = content.child(self.render_jobs_drawer(cx));
        }

        if let Some(dialog) = self.render_confirm_dialog(cx) {
            content = content.child(dialog);
        } else if self.snapshot_open {
            content = content.child(self.render_snapshot_dialog(cx));
        } else if !wide_inspector
            && let Some((ref tool, ref tool_rows)) = inspected_data
        {
            let weak = cx.entity().downgrade();
            content = content.child(
                Dialog::new(
                    "apps-detail-dialog",
                    self.render_detail_inspector(tool, tool_rows, true, cx),
                )
                .width(440.)
                .theme(self.theme(cx))
                .on_close(move |_, _, cx| {
                    let _ = weak.update(cx, |this, cx| {
                        this.inspected_tool = None;
                        cx.notify();
                    });
                })
                .render(),
            );
        }

        let show_sidebar = !compact && self.sidebar_open;
        let sidebar = if show_sidebar {
            self.render_sidebar(&self.cache.counts, cx).into_any_element()
        } else {
            div().into_any_element()
        };

        let outdated_status = if self.cache.counts.outdated > 0 {
            format!("{} 个可更新", self.cache.counts.outdated)
        } else {
            format!(
                "{} 个插件应用",
                self.tools.iter().filter(|t| t.plugin.is_some()).count()
            )
        };

        (self.shell)(WorkspaceSlots {
            topbar: topbar.into_any_element(),
            sidebar,
            content: content.into_any_element(),
            status_bar: Some(WorkspaceStatusBar::text(
                format!(
                    "应用管理  ·  {} / {} 内置已安装  ·  {} 生态工具",
                    self.cache.builtin_installed,
                    self.tools.len(),
                    self.cache.counts.ecosystem_tools
                ),
                outdated_status,
            )),
            sidebar_visible: show_sidebar,
            sidebar_width: if show_sidebar { 212. } else { 0. },
            sidebar_resize_handle: None,
            content_manages_islands: false,
            theme: self.theme(cx),
        })
    }
}
