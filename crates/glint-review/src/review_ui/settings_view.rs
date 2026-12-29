//! Standalone L2 Settings view and [`SettingsContributor`] for Code Review.

use crate::bridge::ReviewModelOption;
use crate::rule_store::{ReviewAiConfig, RuleStore};
use gpui::{
    AnyElement, App, AppContext, Context, Entity, EventEmitter, FontWeight, Render, SharedString,
    Subscription, Window, div, prelude::*, px, rgb,
};
use gpui_glint::components::{
    Icon, SegmentOption, SegmentedControl, Select, SelectEvent, SelectOption, SettingRow,
    SettingsContributor, SettingsSectionItem, settings_card, settings_page_container,
};
use std::collections::HashSet;
use std::rc::Rc;

pub const REVIEW_SETTINGS_ITEM_ID: &str = "review.ai";

const THINKING_LEVELS: [&str; 5] = ["off", "low", "medium", "high", "default"];

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReviewSettingsEvent {
    ConfigChanged(ReviewAiConfig),
}

pub struct ReviewSettingsView {
    store: RuleStore,
    config: ReviewAiConfig,
    model_options: Vec<ReviewModelOption>,
    model_select: Entity<Select>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<ReviewSettingsEvent> for ReviewSettingsView {}

impl ReviewSettingsView {
    pub fn new(store: RuleStore, cx: &mut Context<Self>) -> Self {
        let config = store.load_ai_config();
        let default_opt = ReviewModelOption {
            value: String::new(),
            label: "跟随当前对话模型".to_owned(),
            short_label: "默认模型".to_owned(),
        };
        let initial_selected = config.model.clone().unwrap_or_default();
        let model_select = cx.new(|cx| {
            Select::new([SelectOption::new("", "跟随当前对话模型")], cx)
                .selected(initial_selected)
                .placeholder("跟随当前对话模型")
                .searchable(true)
                .width(280.)
        });
        let select_sub = cx.subscribe(&model_select, |this, _, event: &SelectEvent, cx| {
            let SelectEvent::Changed(value) = event;
            let trimmed = value.trim();
            let mut next = this.config.clone();
            next.model = (!trimmed.is_empty()).then(|| trimmed.to_owned());
            this.update_config(next, cx);
        });
        Self {
            store,
            config,
            model_options: vec![default_opt],
            model_select,
            _subscriptions: vec![select_sub],
        }
    }

    pub fn config(&self) -> &ReviewAiConfig {
        &self.config
    }

    pub fn reload(&mut self, cx: &mut Context<Self>) {
        self.config = self.store.load_ai_config();
        self.sync_select(cx);
        cx.notify();
    }

    pub fn set_model_options(
        &mut self,
        options: Vec<ReviewModelOption>,
        cx: &mut Context<Self>,
    ) {
        let mut normalized = if options.iter().any(|o| o.value.is_empty()) {
            Vec::with_capacity(options.len())
        } else {
            vec![ReviewModelOption {
                value: String::new(),
                label: "跟随当前对话模型".to_owned(),
                short_label: "默认模型".to_owned(),
            }]
        };
        normalized.extend(options);
        self.model_options = normalized;
        self.sync_select(cx);
        cx.notify();
    }

    pub fn clear_model_if_provider_missing(
        &mut self,
        valid_provider_ids: &HashSet<String>,
        cx: &mut Context<Self>,
    ) {
        let missing = self
            .config
            .model
            .as_deref()
            .and_then(|val| val.split_once("::"))
            .is_some_and(|(prov_id, _)| !valid_provider_ids.contains(prov_id));
        if missing {
            let mut next = self.config.clone();
            next.model = None;
            self.update_config(next, cx);
        }
    }

    fn sync_select(&self, cx: &mut Context<Self>) {
        let mut select_opts: Vec<SelectOption> = self
            .model_options
            .iter()
            .map(|o| SelectOption::new(o.value.clone(), o.label.clone()))
            .collect();
        let selected = self.config.model.clone().unwrap_or_default();
        if !selected.is_empty()
            && !select_opts
                .iter()
                .any(|opt| opt.value.as_ref() == selected)
        {
            let short = selected
                .split_once("::")
                .map(|(_, m)| m)
                .unwrap_or(&selected);
            select_opts.push(SelectOption::new(
                selected.clone(),
                format!("{short}（当前不可用）"),
            ));
        }
        self.model_select.update(cx, |select, cx| {
            select.set_options(select_opts, cx);
            select.set_selected(Some(SharedString::from(selected)), cx);
        });
    }

    fn update_config(&mut self, next: ReviewAiConfig, cx: &mut Context<Self>) {
        self.config = next.clone();
        let _ = self.store.save_ai_config(&next);
        self.sync_select(cx);
        cx.emit(ReviewSettingsEvent::ConfigChanged(next));
        cx.notify();
    }
}

impl Render for ReviewSettingsView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = gpui_glint::theme::active_theme(cx);
        let p = theme.palette();
        let thinking_idx = THINKING_LEVELS
            .iter()
            .position(|v| *v == self.config.thinking.as_str())
            .unwrap_or(4);
        let weak = cx.entity().downgrade();

        let card = settings_card(theme)
            .child(
                div()
                    .py_4()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child("审查模型")
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .text_color(rgb(p.text_muted))
                                    .child("用于代码审查 AI 语义规则扫描与 AI 生成规则草稿的模型。默认跟随当前对话模型，也可单独指定模型。"),
                            ),
                    )
                    .child(
                        div()
                            .debug_selector(|| "review-ai-model-select".into())
                            .child(self.model_select.clone()),
                    ),
            )
            .child(div().border_t_1().border_color(rgb(p.border)))
            .child(
                div()
                    .py_4()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child("推理思考强度")
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .text_color(rgb(p.text_muted))
                                    .child("控制 AI 审查时的推理深度。修改模型或思考强度会自动使对应文件的 AI 缓存键失效。"),
                            ),
                    )
                    .child(
                        SegmentedControl::new([
                            SegmentOption::new("关闭").debug_selector("review-thinking-off"),
                            SegmentOption::new("低").debug_selector("review-thinking-low"),
                            SegmentOption::new("中").debug_selector("review-thinking-medium"),
                            SegmentOption::new("高").debug_selector("review-thinking-high"),
                            SegmentOption::new("默认").debug_selector("review-thinking-default"),
                        ])
                        .id("review-ai-thinking")
                        .selected(thinking_idx)
                        .theme(theme)
                        .on_change(move |index, _, cx| {
                            let level = *THINKING_LEVELS.get(index).unwrap_or(&"default");
                            let _ = weak.update(cx, |this, cx| {
                                let mut next = this.config.clone();
                                next.thinking = level.to_owned();
                                this.update_config(next, cx);
                            });
                        })
                        .render(),
                    ),
            )
            .child(div().border_t_1().border_color(rgb(p.border)))
            .child(
                SettingRow::new(
                    "配置文件",
                    div()
                        .max_w(px(280.))
                        .text_size(px(12.))
                        .text_color(rgb(p.text_muted))
                        .child(gpui_glint::paths::display_path(
                            self.store.ai_config_path(),
                        )),
                )
                .description("代码审查模型配置保存在本地，不会向目标业务仓库写入任何文件。")
                .theme(theme)
                .render()
                .py_4()
                .gap_5(),
            );

        let page = div()
            .w_full()
            .flex()
            .flex_col()
            .gap_6()
            .child(
                div()
                    .text_size(px(28.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("代码审查"),
            )
            .child(
                div()
                    .mt_4()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("AI 审查模型"),
            )
            .child(card);

        settings_page_container(page)
    }
}

/// Trait adapter exposing [`ReviewSettingsView`] to a host Settings shell.
pub struct ReviewSettingsContributor {
    view: Entity<ReviewSettingsView>,
    on_before_open: Option<Rc<dyn Fn(&mut App)>>,
}

impl ReviewSettingsContributor {
    pub fn new(
        view: Entity<ReviewSettingsView>,
        on_before_open: Option<Rc<dyn Fn(&mut App)>>,
    ) -> Self {
        Self {
            view,
            on_before_open,
        }
    }
}

impl SettingsContributor for ReviewSettingsContributor {
    fn contributor_id(&self) -> &'static str {
        "glint-review"
    }

    fn items(&self, _cx: &App) -> Vec<SettingsSectionItem> {
        vec![
            SettingsSectionItem::new(REVIEW_SETTINGS_ITEM_ID, "代码审查", Icon::Shield)
                .keywords("code review cr ai model thinking 代码审查 审查 模型 思考")
                .order(35)
                .debug_selector("settings-section-review-ai"),
        ]
    }

    fn on_select(&self, item_id: &str, _window: &mut Window, cx: &mut App) {
        if item_id == REVIEW_SETTINGS_ITEM_ID {
            if let Some(on_before_open) = &self.on_before_open {
                on_before_open(cx);
            }
            self.view.update(cx, |v, cx| v.reload(cx));
        }
    }

    fn render_page(
        &self,
        item_id: &str,
        _window: &mut Window,
        _cx: &mut App,
    ) -> Option<AnyElement> {
        (item_id == REVIEW_SETTINGS_ITEM_ID).then(|| self.view.clone().into_any_element())
    }

    fn observe(&self, on_change: Rc<dyn Fn(&mut App)>, cx: &mut App) -> Vec<Subscription> {
        vec![cx.observe(&self.view, move |_, cx| on_change(cx))]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::size;
    use std::cell::RefCell;

    struct Harness {
        view: Entity<ReviewSettingsView>,
        events: Rc<RefCell<Vec<ReviewAiConfig>>>,
        _sub: Subscription,
    }

    impl Render for Harness {
        fn render(
            &mut self,
            _window: &mut Window,
            _cx: &mut Context<Self>,
        ) -> impl IntoElement {
            self.view.clone()
        }
    }

    #[gpui::test]
    fn review_settings_view_persists_emits_and_clears_missing_provider(
        cx: &mut gpui::TestAppContext,
    ) {
        let dir = tempfile::tempdir().unwrap();
        let store = RuleStore::new(dir.path().to_path_buf());
        let events: Rc<RefCell<Vec<ReviewAiConfig>>> = Default::default();
        let sink = events.clone();
        let store_for_view = store.clone();

        let (host, window) = cx.add_window_view(|_, cx| {
            let view = cx.new(|cx| {
                let mut v = ReviewSettingsView::new(store_for_view, cx);
                v.set_model_options(
                    vec![
                        ReviewModelOption {
                            value: String::new(),
                            label: "跟随当前对话模型 (fast-model)".to_owned(),
                            short_label: "fast-model".to_owned(),
                        },
                        ReviewModelOption {
                            value: "prov-1::deep-model".to_owned(),
                            label: "deep-model · Provider 1".to_owned(),
                            short_label: "deep-model".to_owned(),
                        },
                    ],
                    cx,
                );
                v
            });
            let _sub = cx.subscribe(&view, move |_, _, ev: &ReviewSettingsEvent, _| {
                let ReviewSettingsEvent::ConfigChanged(cfg) = ev;
                sink.borrow_mut().push(cfg.clone());
            });
            Harness {
                view,
                events: events.clone(),
                _sub,
            }
        });
        window.simulate_resize(size(px(1200.), px(900.)));
        window.run_until_parked();

        assert!(window.debug_bounds("review-ai-model-select").is_some());
        let high = window.debug_bounds("review-thinking-high").unwrap();
        window.simulate_click(high.center(), gpui::Modifiers::default());
        window.run_until_parked();

        let view = host.read_with(window, |h, cx| {
            assert_eq!(h.view.read(cx).config().thinking, "high");
            assert_eq!(h.events.borrow().last().unwrap().thinking, "high");
            h.view.clone()
        });
        assert_eq!(store.load_ai_config().thinking, "high");

        let select = view.read_with(window, |v, _| v.model_select.clone());
        select.update(window, |_, cx| {
            cx.emit(SelectEvent::Changed("prov-1::deep-model".into()));
        });
        window.run_until_parked();

        view.read_with(window, |v, _| {
            assert_eq!(v.config().model.as_deref(), Some("prov-1::deep-model"));
        });
        assert_eq!(
            store.load_ai_config().model.as_deref(),
            Some("prov-1::deep-model")
        );
        assert_eq!(
            events.borrow().last().unwrap().model.as_deref(),
            Some("prov-1::deep-model")
        );

        let valid: HashSet<String> = ["prov-2".to_owned()].into_iter().collect();
        view.update(window, |v, cx| {
            v.clear_model_if_provider_missing(&valid, cx);
        });
        window.run_until_parked();

        view.read_with(window, |v, _| {
            assert_eq!(v.config().model, None);
        });
        assert_eq!(store.load_ai_config().model, None);
        assert_eq!(events.borrow().last().unwrap().model, None);
    }
}
