//! Dock contributions owned by the API feature. The host decides how to display
//! a history summary. Collection rows always resolve the live request editor.

use crate::{ApiHistorySummary, ApiView};
use glint_platform::{dock::ToolWindowHandle, snapshot::DockSide};
use gpui::{
    AnyView, App, AppContext, Context, Entity, InteractiveElement, IntoElement, MouseButton,
    ParentElement, Render, SharedString, StatefulInteractiveElement, Styled, Window, div, px, rgb,
};
use std::rc::Rc;

pub const TOOL_API_COLLECTIONS: &str = "api.collections";
pub const TOOL_API_HISTORY: &str = "api.history";

type OpenHistory = Rc<dyn Fn(&ApiHistorySummary, &mut Window, &mut App)>;

enum Source {
    Collections,
    History(OpenHistory),
}

struct ApiToolView {
    api: Entity<ApiView>,
    source: Source,
    _subscription: gpui::Subscription,
}

struct ApiToolWindow {
    id: &'static str,
    title: &'static str,
    view: Entity<ApiToolView>,
}

impl ToolWindowHandle for ApiToolWindow {
    fn id(&self) -> &'static str {
        self.id
    }

    fn title(&self, _: &App) -> SharedString {
        self.title.into()
    }

    fn view(&self) -> AnyView {
        self.view.clone().into()
    }
}

pub fn register_tool_windows(
    api: Entity<ApiView>,
    cx: &mut App,
    open_history: impl Fn(&ApiHistorySummary, &mut Window, &mut App) + 'static,
    mut register: impl FnMut(DockSide, Box<dyn ToolWindowHandle>),
) {
    for (id, title, source) in [
        (TOOL_API_COLLECTIONS, "集合", Source::Collections),
        (
            TOOL_API_HISTORY,
            "历史",
            Source::History(Rc::new(open_history)),
        ),
    ] {
        let view = cx.new(|cx| ApiToolView {
            api: api.clone(),
            source,
            _subscription: cx.observe(&api, |_, _, cx| cx.notify()),
        });
        register(DockSide::Left, Box::new(ApiToolWindow { id, title, view }));
    }
}

impl Render for ApiToolView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = gpui_glint::theme::active_theme(cx).palette();
        let api = self.api.read(cx);
        let (id, empty, rows) = match &self.source {
            Source::Collections => {
                let rows = api
                    .collection_request_summaries()
                    .into_iter()
                    .enumerate()
                    .map(|(idx, item)| {
                        let api = self.api.clone();
                        let subtitle = if item.collection.is_empty() {
                            item.url
                        } else {
                            format!("{} · {}", item.collection, item.url)
                        };
                        request_row(
                            ("dock-api-collection-row", idx),
                            item.method,
                            item.name,
                            subtitle,
                            &p,
                            move |window, cx| {
                                api.update(cx, |api, cx| {
                                    api.open_collection_request_editor(
                                        &item.workspace,
                                        &item.request_id,
                                        window,
                                        cx,
                                    );
                                });
                            },
                        )
                    })
                    .collect::<Vec<_>>();
                ("dock-api-collections-list", "暂无已保存的 API 请求", rows)
            }
            Source::History(open) => {
                let rows = api
                    .recent_history_summaries(40)
                    .into_iter()
                    .enumerate()
                    .map(|(idx, item)| {
                        let open = open.clone();
                        let meta = format!("{} · {}", item.status_label, item.time);
                        request_row(
                            ("dock-api-history-row", idx),
                            item.method.clone(),
                            item.name.clone(),
                            meta,
                            &p,
                            move |window, cx| open(&item, window, cx),
                        )
                    })
                    .collect::<Vec<_>>();
                ("dock-api-history-list", "暂无请求执行历史", rows)
            }
        };

        let list = div().id(id).size_full();
        if rows.is_empty() {
            return list
                .p(px(12.))
                .text_size(px(11.5))
                .text_color(rgb(p.text_muted))
                .child(empty);
        }
        list.p(px(8.))
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap(px(4.))
            .children(rows)
    }
}

fn request_row(
    id: (&'static str, usize),
    method: String,
    name: String,
    subtitle: String,
    p: &gpui_glint::theme::ThemePalette,
    open: impl Fn(&mut Window, &mut App) + 'static,
) -> gpui::AnyElement {
    let hover_color = p.surface_subtle;
    div()
        .id(id)
        .w_full()
        .px(px(8.))
        .py(px(6.))
        .rounded(px(6.))
        .cursor_pointer()
        .hover(move |s| s.bg(rgb(hover_color)))
        .flex()
        .flex_col()
        .gap(px(2.))
        .on_mouse_down(MouseButton::Left, move |event, window, cx| {
            if event.click_count == 2 {
                open(window, cx);
            }
        })
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .child(
                    div()
                        .text_size(px(10.5))
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(rgb(p.accent))
                        .child(method),
                )
                .child(
                    div()
                        .flex_1()
                        .truncate()
                        .text_size(px(12.))
                        .text_color(rgb(p.text))
                        .child(name),
                ),
        )
        .child(
            div()
                .text_size(px(10.5))
                .text_color(rgb(p.text_muted))
                .truncate()
                .child(subtitle),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[gpui::test]
    fn contributes_distinct_views_with_stable_dock_ids(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            let api =
                cx.new(|cx| ApiView::with_store(crate::storage::Store::memory().unwrap(), cx));
            let mut tools = Vec::new();
            register_tool_windows(
                api,
                cx,
                |_, _, _| panic!("unexpected history action"),
                |side, tool| {
                    assert_eq!(side, DockSide::Left);
                    tools.push(tool);
                },
            );
            assert_eq!(
                tools.iter().map(|tool| tool.id()).collect::<Vec<_>>(),
                ["api.collections", "api.history"]
            );
            assert_ne!(tools[0].view().entity_id(), tools[1].view().entity_id());
        });
    }
}
