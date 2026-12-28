use crate::{
    Applications, ListItem, NavView, SortMode, VisibleKey,
    backend::{Action, Manager, Operation, Row},
    catalog::{Category, Tool},
    store::{StoreCategory, StoreEntry},
};
use gpui::{
    Context, IntoElement, ListAlignment, ListState, ParentElement, Styled, div, prelude::*, px, rgb,
};
use gpui_glint::components::{Button, ButtonKind, ButtonSize, Icon, IndeterminateProgressBar};

impl Applications {
    pub(crate) fn sync_visible_items(&mut self, query: &str) {
        let key: VisibleKey = (
            self.cache_version,
            self.store_version,
            self.nav_view,
            self.store_category,
            self.source_filter,
            self.sort_mode,
            query.to_string(),
            self.brew_search_loading,
            self.brew_search_results.len(),
        );
        if self.visible_key.as_ref() == Some(&key) {
            return;
        }
        let reset_scroll = self.visible_key.as_ref().is_none_or(|prev| {
            prev.2 != key.2 || prev.3 != key.3 || prev.4 != key.4 || prev.5 != key.5 || prev.6 != key.6
        });

        if self.nav_view == NavView::Store {
            let source_iter: Vec<&StoreEntry> = match self.store_category {
                StoreCategory::Popular => {
                    if !self.store_catalog.casks.is_empty() {
                        self.store_catalog.casks.iter().take(200).collect()
                    } else {
                        self.curated_store.iter().collect()
                    }
                }
                StoreCategory::AllCasks => self.store_catalog.casks.iter().collect(),
                StoreCategory::AllFormulae => self.store_catalog.formulae.iter().collect(),
                StoreCategory::CustomFeeds => self
                    .custom_feeds
                    .iter()
                    .flat_map(|f| f.entries.iter())
                    .collect(),
                cat => self
                    .curated_store
                    .iter()
                    .filter(|e| e.category == cat)
                    .chain(
                        self.custom_feeds
                            .iter()
                            .flat_map(|f| f.entries.iter())
                            .filter(|e| e.category == cat),
                    )
                    .collect(),
            };
            let mut items = Vec::with_capacity(source_iter.len().min(2000));
            for entry in source_iter {
                if !query.is_empty() {
                    let hay = format!(
                        "{} {} {} {} {}",
                        entry.name, entry.token, entry.description, entry.source_label, entry.id
                    )
                    .to_lowercase();
                    if !hay.contains(query) {
                        continue;
                    }
                }
                let row = self.inventory.resolve_store_entry(entry);
                items.push(ListItem::StoreRow {
                    entry: entry.clone(),
                    row,
                });
            }
            let new_len = items.len();
            self.visible_items = items;
            self.visible_key = Some(key);
            if reset_scroll {
                self.list_state = ListState::new(new_len, ListAlignment::Top, px(240.));
            } else {
                self.list_state.reset(new_len);
            }
            return;
        }

        let mut groups: Vec<&[Row]> = self
            .cache
            .rows
            .chunk_by(|a, b| a.tool.id == b.tool.id)
            .filter(|group| {
                let tool = &group[0].tool;
                let view_ok = match self.nav_view {
                    NavView::All => true,
                    NavView::Installed => group.iter().any(|r| r.version.is_some()),
                    NavView::Outdated => group.iter().any(|r| r.outdated.is_some()),
                    NavView::DesktopApps => tool.is_cask,
                    NavView::EcosystemTools => tool.category == Category::EcosystemTools,
                    NavView::OtherInstalled => {
                        tool.is_extra
                            && !tool.is_cask
                            && tool.category != Category::EcosystemTools
                    }
                    NavView::Category(cat) => tool.category == cat,
                    _ => true,
                };
                if !view_ok {
                    return false;
                }
                if let Some(sf) = self.source_filter
                    && !group.iter().any(|r| r.manager == sf)
                {
                    return false;
                }
                if query.is_empty() {
                    return true;
                }
                group.iter().any(|row| {
                    let search = format!(
                        "{} {} {} {} {} {} {} {}",
                        row.tool.id,
                        row.tool.name,
                        row.tool.name.replace('.', ""),
                        row.tool.description,
                        row.package,
                        row.manager.name(),
                        row.tool.plugin.as_deref().unwrap_or_default(),
                        row.version.as_deref().unwrap_or_default()
                    );
                    search.to_lowercase().contains(query)
                })
            })
            .collect();

        match self.sort_mode {
            SortMode::Default => {}
            SortMode::InstalledFirst => {
                groups.sort_by_key(|g| {
                    let has_outdated = g.iter().any(|r| r.outdated.is_some());
                    let installed = g.iter().any(|r| r.version.is_some());
                    (
                        !has_outdated,
                        !installed,
                        g[0].tool.name.to_ascii_lowercase(),
                    )
                });
            }
            SortMode::Name => {
                groups.sort_by(|a, b| {
                    a[0].tool
                        .name
                        .to_ascii_lowercase()
                        .cmp(&b[0].tool.name.to_ascii_lowercase())
                });
            }
        }

        let mut items = Vec::with_capacity(groups.len() + 16);
        for group in groups {
            for (idx, row) in group.iter().enumerate() {
                items.push(ListItem::Row {
                    row: row.clone(),
                    first: idx == 0,
                    last: idx + 1 == group.len(),
                    is_discover: false,
                });
            }
        }

        if !query.is_empty()
            && matches!(
                self.nav_view,
                NavView::All | NavView::OtherInstalled | NavView::EcosystemTools
            )
        {
            if !self.registry_search_cache.1.is_empty() {
                items.push(ListItem::SectionHeader("mise 注册表更多结果".into()));
                for r in &self.registry_search_cache.1 {
                    items.push(ListItem::Row {
                        row: r.clone(),
                        first: true,
                        last: true,
                        is_discover: true,
                    });
                }
            }

            let eco_quick: Vec<Manager> = [
                Manager::Npm,
                Manager::Pnpm,
                Manager::Bun,
                Manager::Cargo,
                Manager::UvTool,
                Manager::Pipx,
            ]
            .into_iter()
            .filter(|&m| self.inventory.manager_path(m).is_some())
            .collect();
            if !eco_quick.is_empty() {
                items.push(ListItem::EcoQuickInstall {
                    query: query.to_string(),
                    managers: eco_quick,
                });
            }

            if self.inventory.has_brew() {
                items.push(ListItem::BrewSearchBar {
                    query: query.to_string(),
                });
                if self.brew_search_loading {
                    items.push(ListItem::BrewSearchLoading);
                } else if self.brew_search_query == query && !self.brew_search_results.is_empty() {
                    let brew_rows = self.inventory.rows(&self.brew_search_results);
                    for r in brew_rows {
                        items.push(ListItem::Row {
                            row: r,
                            first: true,
                            last: true,
                            is_discover: true,
                        });
                    }
                }
            }
        }

        #[cfg(target_os = "macos")]
        if !query.is_empty()
            && "xcode apple app store command line tools 命令行工具 软件更新".contains(query)
        {
            items.push(ListItem::AppleXcodeCard);
        }

        let new_len = items.len();
        self.visible_items = items;
        self.visible_key = Some(key);
        if reset_scroll {
            self.list_state = ListState::new(new_len, ListAlignment::Top, px(240.));
        } else {
            self.list_state.reset(new_len);
        }
    }

    pub(crate) fn render_list_item(&self, index: usize, cx: &mut Context<Self>) -> gpui::AnyElement {
        let Some(item) = self.visible_items.get(index) else {
            return div().into_any_element();
        };
        let theme = self.theme(cx);
        let t = theme.tokens();
        match item {
            ListItem::Row {
                row,
                first,
                last,
                is_discover,
            } => self
                .row(row.clone(), *first, *last, *is_discover, cx)
                .into_any_element(),
            ListItem::StoreRow { entry, row } => self.render_store_row(entry, row, cx),
            ListItem::SectionHeader(title) => div()
                .w_full()
                .px_2p5()
                .pt_3()
                .pb_1()
                .text_size(px(11.))
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(rgb(t.text_muted))
                .child(title.clone())
                .into_any_element(),
            ListItem::EcoQuickInstall { query, managers } => {
                let mut quick_btns = div().flex().flex_wrap().gap_1p5();
                for &mgr in managers {
                    let pkg = query.clone();
                    let tool = Tool {
                        id: format!("{}:{}", mgr.short_name().to_lowercase(), pkg),
                        name: pkg.clone(),
                        description: format!("通过 {} 安装全局工具", mgr.name()),
                        category: Category::EcosystemTools,
                        homepage: None,
                        executable: None,
                        plugin: None,
                        winget: None,
                        brew: None,
                        is_cask: false,
                        is_extra: true,
                    };
                    let row = Row {
                        tool,
                        manager: mgr,
                        package: pkg,
                        version: None,
                        active_ver: None,
                        outdated: None,
                        old_versions: Vec::new(),
                        local_versions: Vec::new(),
                        available: true,
                        mise_slots: Vec::new(),
                        bin_path: None,
                    };
                    let op = Operation(row, Action::Install);
                    quick_btns = quick_btns.child(
                        Button::new(format!("{} 安装", mgr.short_name()))
                            .kind(ButtonKind::Tinted)
                            .size(ButtonSize::Mini)
                            .theme(self.theme(cx))
                            .render()
                            .id(gpui::ElementId::Name(
                                format!("apps-eco-quick-{:?}", mgr).into(),
                            ))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.pending = Some(op.clone());
                                cx.notify();
                            })),
                    );
                }
                div()
                    .w_full()
                    .px_2p5()
                    .pt_3()
                    .pb_2()
                    .border_t_1()
                    .border_color(rgb(t.border_subtle))
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(rgb(t.text_muted))
                            .child(format!("直接通过生态源安装 \"{query}\"：")),
                    )
                    .child(quick_btns)
                    .into_any_element()
            }
            ListItem::BrewSearchBar { query } => {
                let q = query.clone();
                div()
                    .w_full()
                    .px_2p5()
                    .pt_3()
                    .pb_1()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .text_size(px(11.))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(rgb(t.text_muted))
                            .child("Homebrew 在线搜索 (Formula & Cask)"),
                    )
                    .child(
                        Button::new(if self.brew_search_loading {
                            "搜索中…"
                        } else {
                            "搜索 Homebrew"
                        })
                        .icon(Icon::Search)
                        .kind(ButtonKind::Tinted)
                        .size(ButtonSize::Mini)
                        .theme(self.theme(cx))
                        .render()
                        .id("apps-brew-search")
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.run_brew_search(q.clone(), cx);
                        })),
                    )
                    .into_any_element()
            }
            ListItem::BrewSearchLoading => div()
                .w_full()
                .px_2p5()
                .py_2()
                .child(IndeterminateProgressBar::new("apps-brew-search-bar").theme(self.theme(cx)))
                .into_any_element(),
            #[cfg(target_os = "macos")]
            ListItem::AppleXcodeCard => {
                let [xcode, clt] = &self.inventory.apple_versions;
                div()
                    .w_full()
                    .p_2()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(div().font_weight(gpui::FontWeight::SEMIBOLD).child(format!(
                                "Xcode  {}",
                                xcode.as_deref().unwrap_or("未检测到")
                            )))
                            .child(
                                div()
                                    .text_size(px(11.))
                                    .text_color(rgb(t.text_muted))
                                    .child(format!(
                                        "Command Line Tools  {}",
                                        clt.as_deref().unwrap_or("未检测到")
                                    )),
                            ),
                    )
                    .child(self.apple_buttons(theme))
                    .into_any_element()
            }
        }
    }

    pub(crate) fn render_store_row(
        &self,
        entry: &StoreEntry,
        row: &Row,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let theme = self.theme(cx);
        let t = theme.tokens();
        let installed = row.version.is_some();
        let (mgr_bg, mgr_fg) = match row.manager {
            Manager::BrewCask => (t.surface_subtle, t.text_secondary),
            Manager::Brew => (t.warning_tint, t.warning),
            Manager::Scoop | Manager::Flatpak | Manager::Mas => (t.success_tint, t.success),
            _ => (t.accent_tint, t.accent),
        };
        let icon = if entry.cask.is_some() {
            Icon::Folders
        } else {
            Icon::Box
        };
        let mut meta = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_1p5()
            .text_size(px(11.))
            .text_color(rgb(t.text_muted))
            .when_some(entry.rank, |d, r| {
                d.child(
                    div()
                        .px_1p5()
                        .py(px(1.))
                        .rounded(px(4.))
                        .bg(rgb(t.accent_tint))
                        .text_color(rgb(t.accent))
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .child(format!("#{r}")),
                )
            })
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
        if installed {
            meta = meta.child(
                div()
                    .px_1p5()
                    .py(px(1.))
                    .rounded(px(4.))
                    .bg(rgb(if row.outdated.is_some() {
                        t.warning_tint
                    } else {
                        t.success_tint
                    }))
                    .text_color(rgb(if row.outdated.is_some() {
                        t.warning
                    } else {
                        t.success
                    }))
                    .child(if let Some(latest) = &row.outdated {
                        format!("{} → {latest}", row.active_version().unwrap_or(""))
                    } else {
                        format!("已安装 {}", row.active_version().unwrap_or(""))
                    }),
            );
        } else if let Some(v) = &entry.version {
            meta = meta.child(
                div()
                    .px_1()
                    .rounded(px(4.))
                    .bg(rgb(t.surface_subtle))
                    .text_color(rgb(t.text_muted))
                    .child(v.clone()),
            );
        }
        if let Some(cnt) = entry.install_count {
            meta = meta.child(
                div()
                    .text_color(rgb(t.text_muted))
                    .child(format!("30天安装 {cnt}")),
            );
        }

        let mut actions = div().flex_shrink_0().flex().items_center().gap_1p5();
        if let Some(url) = &entry.homepage {
            let url = url.clone();
            actions = actions.child(
                Button::new("")
                    .icon(Icon::External)
                    .kind(ButtonKind::Ghost)
                    .size(ButtonSize::Mini)
                    .theme(self.theme(cx))
                    .render()
                    .id(gpui::ElementId::Name(
                        format!("apps-store-url-{}", entry.id).into(),
                    ))
                    .on_click(move |_, _, cx| cx.open_url(&url)),
            );
        }
        if let Some(job) = self.active(row) {
            let id = job.id;
            actions = actions.child(
                Button::new(format!("{}中 · 日志", job.label_action()))
                    .size(ButtonSize::Small)
                    .theme(self.theme(cx))
                    .kind(ButtonKind::Tinted)
                    .render()
                    .id(("apps-store-job", id))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.selected = Some(id);
                        this.drawer_open = true;
                        cx.notify();
                    })),
            );
        } else if row.available {
            if installed {
                let up_op = Operation(row.clone(), Action::Update);
                let rm_op = Operation(row.clone(), Action::Remove);
                actions = actions
                    .child(
                        Button::new("更新")
                            .kind(if row.outdated.is_some() {
                                ButtonKind::Primary
                            } else {
                                ButtonKind::Tinted
                            })
                            .size(ButtonSize::Small)
                            .theme(self.theme(cx))
                            .render()
                            .id(gpui::ElementId::Name(
                                format!("apps-store-up-{}", entry.id).into(),
                            ))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.pending = Some(up_op.clone());
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new("卸载")
                            .kind(ButtonKind::DangerTinted)
                            .size(ButtonSize::Small)
                            .theme(self.theme(cx))
                            .render()
                            .id(gpui::ElementId::Name(
                                format!("apps-store-rm-{}", entry.id).into(),
                            ))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.pending = Some(rm_op.clone());
                                cx.notify();
                            })),
                    );
            } else {
                let inst_op = Operation(row.clone(), Action::Install);
                let eid = entry.id.clone();
                actions = actions.child(
                    Button::new("安装")
                        .kind(ButtonKind::Primary)
                        .size(ButtonSize::Small)
                        .theme(self.theme(cx))
                        .render()
                        .id(gpui::ElementId::Name(
                            format!("apps-store-inst-{eid}").into(),
                        ))
                        .debug_selector(move || format!("apps-store-inst-{eid}"))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.pending = Some(inst_op.clone());
                            cx.notify();
                        })),
                );
            }
        } else {
            actions = actions.child(
                div()
                    .text_size(px(11.))
                    .text_color(rgb(t.text_muted))
                    .child(format!("需要 {}", row.manager.short_name())),
            );
        }

        let card_id = format!("apps-store-row-{}", entry.id);
        let debug_id = card_id.clone();
        div()
            .w_full()
            .min_w_0()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .pt(px(2.))
            .child(
                div()
                    .id(gpui::ElementId::Name(card_id.into()))
                    .debug_selector(move || debug_id.clone())
                    .w_full()
                    .min_w_0()
                    .rounded(px(9.))
                    .px_2p5()
                    .py_2()
                    .flex()
                    .items_center()
                    .gap_2p5()
                    .hover(|s| s.bg(rgb(t.surface_hover)))
                    .child(
                        div()
                            .size(px(34.))
                            .flex_shrink_0()
                            .rounded(px(9.))
                            .bg(rgb(t.surface_subtle))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(icon.render(18.).text_color(rgb(t.accent))),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(3.))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .min_w_0()
                                    .child(
                                        div()
                                            .flex_shrink_0()
                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                            .child(entry.name.clone()),
                                    )
                                    .when(!entry.description.is_empty(), |d| {
                                        d.child(
                                            div()
                                                .min_w_0()
                                                .truncate()
                                                .text_size(px(11.5))
                                                .text_color(rgb(t.text_muted))
                                                .child(entry.description.clone()),
                                        )
                                    }),
                            )
                            .child(meta),
                    )
                    .child(actions),
            )
            .child(
                div()
                    .mx_2p5()
                    .mt(px(2.))
                    .h(px(1.))
                    .bg(rgb(t.border_subtle)),
            )
            .into_any_element()
    }

}
