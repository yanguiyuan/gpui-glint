use super::*;
use crate::components::Icon;
use gpui::{
    App, AppContext, Context, Entity, Modifiers, MouseButton, Render, SharedString, Window, div,
    point, prelude::*, px, size,
};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

#[derive(Clone, Debug, PartialEq, gpui::Action)]
#[action(no_json, no_register)]
struct OpenRecordAction {
    id: i64,
}

#[derive(Clone, Debug, PartialEq, gpui::Action)]
#[action(no_json, no_register)]
struct RecordLoadedAction {
    summary: SharedString,
}

struct MockNetwork {
    responses: Mutex<HashMap<String, NetworkResponse>>,
}

impl MockNetwork {
    fn new() -> Self {
        Self {
            responses: Mutex::new(HashMap::new()),
        }
    }

    fn insert(&self, url: &str, status: u16, body: &str) {
        self.responses.lock().unwrap().insert(
            url.to_owned(),
            NetworkResponse {
                status,
                headers: vec![("content-type".into(), "application/json".into())],
                body: body.as_bytes().to_vec(),
            },
        );
    }
}

impl NetworkService for MockNetwork {
    fn fetch(&self, call: NetworkFetch) -> ServiceFuture<NetworkResponse> {
        let resp = self
            .responses
            .lock()
            .unwrap()
            .get(&call.url)
            .cloned()
            .ok_or_else(|| ServiceError::NotFound(call.url));
        Box::pin(async move { resp })
    }
}

struct MockDatabase {
    records: Mutex<Vec<(i64, String)>>,
}

impl MockDatabase {
    fn new(records: Vec<(i64, &str)>) -> Self {
        Self {
            records: Mutex::new(records.into_iter().map(|(i, s)| (i, s.to_owned())).collect()),
        }
    }
}

impl DatabaseService for MockDatabase {
    fn query(&self, _sql: String, params: Vec<DbValue>) -> ServiceFuture<DbQueryResult> {
        let filter_id = params.first().and_then(|v| match v {
            DbValue::Integer(id) => Some(*id),
            _ => None,
        });
        let rows: Vec<DbRow> = self
            .records
            .lock()
            .unwrap()
            .iter()
            .filter(|(id, _)| filter_id.is_none_or(|target| *id == target))
            .map(|(id, title)| {
                DbRow::new(
                    vec!["id".into(), "title".into()],
                    vec![DbValue::Integer(*id), DbValue::Text(title.clone())],
                )
            })
            .collect();
        let result = DbQueryResult {
            columns: vec!["id".into(), "title".into()],
            rows,
            affected_rows: 0,
        };
        Box::pin(async move { Ok(result) })
    }

    fn execute(&self, _sql: String, params: Vec<DbValue>) -> ServiceFuture<u64> {
        if let (Some(DbValue::Integer(id)), Some(DbValue::Text(title))) =
            (params.first(), params.get(1))
        {
            self.records.lock().unwrap().push((*id, title.clone()));
            return Box::pin(async move { Ok(1) });
        }
        Box::pin(async move { Ok(0) })
    }
}

struct MockKv(Mutex<HashMap<String, String>>);

impl KeyValueService for MockKv {
    fn get(&self, key: &str) -> ServiceFuture<Option<String>> {
        let val = self.0.lock().unwrap().get(key).cloned();
        Box::pin(async move { Ok(val) })
    }

    fn set(&self, key: String, value: String) -> ServiceFuture<()> {
        self.0.lock().unwrap().insert(key, value);
        Box::pin(async move { Ok(()) })
    }

    fn delete(&self, key: &str) -> ServiceFuture<()> {
        self.0.lock().unwrap().remove(key);
        Box::pin(async move { Ok(()) })
    }
}

trait CustomGreetingService: Send + Sync + 'static {
    fn greet(&self, name: &str) -> String;
}

struct DefaultGreetingService;

impl CustomGreetingService for DefaultGreetingService {
    fn greet(&self, name: &str) -> String {
        format!("hello, {name}")
    }
}

struct LabelPanel {
    text: SharedString,
    selector: &'static str,
}

impl Render for LabelPanel {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .debug_selector({
                let s = self.selector;
                move || s.into()
            })
            .child(self.text.clone())
    }
}

struct FullDemoContributor;

impl IslandViewContributor for FullDemoContributor {
    fn contributor_id(&self) -> &'static str {
        "full-demo"
    }

    fn register(
        &self,
        registrar: &mut IslandRegistrar<'_>,
        _ctx: &IslandViewContext,
        cx: &mut App,
    ) {
        let left = cx.new(|_| LabelPanel {
            text: "Left".into(),
            selector: "demo-left-body",
        });
        let center = cx.new(|_| LabelPanel {
            text: "Center".into(),
            selector: "demo-center-body",
        });
        let bottom = cx.new(|_| LabelPanel {
            text: "Bottom".into(),
            selector: "demo-bottom-body",
        });
        let right = cx.new(|_| LabelPanel {
            text: "Right".into(),
            selector: "demo-right-body",
        });
        registrar.register_main_left(MainLeftPanel::new("left-1", "Explorer", left).icon(Icon::Folders));
        registrar.register_main_center(MainCenterPanel::new("center-1", "Editor", center));
        registrar.register_main_bottom(
            MainBottomPanel::new("bottom-1", "Console", bottom).icon(Icon::Shell),
        );
        registrar.register_main_right(
            MainRightPanel::new("right-1", "Inspector", right).icon(Icon::Sidebar),
        );
        registrar.register_topbar(TopBarItem::custom("top-title", TopBarAlign::Left, |_, _, _| {
            div()
                .debug_selector(|| "demo-topbar-left".into())
                .child("Demo")
                .into_any_element()
        }));
        registrar.register_statusbar(StatusBarItem::custom(
            "status-left",
            StatusBarAlign::Left,
            |_, _, _| {
                div()
                    .debug_selector(|| "demo-status-left".into())
                    .child("Ready")
                    .into_any_element()
            },
        ));
        registrar.register_icon_sidebar(
            IconSidebarItem::new("rail-editor", "Editor", Icon::Code)
                .group(IconSidebarGroup::primary())
                .target_panel("center-1"),
        );
        registrar.register_icon_sidebar(
            IconSidebarItem::new("rail-bottom", "Console", Icon::Shell)
                .group(IconSidebarGroup::tools())
                .toggle_slot(PanelSlot::MainBottom),
        );
        registrar.register_icon_sidebar(
            IconSidebarItem::new("rail-right", "Inspector", Icon::Sidebar)
                .group(IconSidebarGroup::footer())
                .toggle_slot(PanelSlot::MainRight),
        );
    }
}

#[test]
fn service_registry_supports_builtin_and_custom_traits() {
    let registry = ServiceRegistry::new();
    assert!(matches!(
        registry.require_network(),
        Err(ServiceError::NotFound(_))
    ));
    assert!(!registry.contains::<dyn DatabaseService>());

    let net = Arc::new(MockNetwork::new());
    net.insert("https://example.test/item", 200, r#"{"ok":true}"#);
    registry.register_network(net);

    let db = Arc::new(MockDatabase::new(vec![(1, "Alpha")]));
    registry.register_database(db);

    let kv = Arc::new(MockKv(Mutex::new(HashMap::new())));
    registry.register_kv(kv);

    let greet: Arc<dyn CustomGreetingService> = Arc::new(DefaultGreetingService);
    registry.register::<dyn CustomGreetingService>(greet);

    assert!(registry.contains::<dyn NetworkService>());
    assert!(registry.contains::<dyn DatabaseService>());
    assert!(registry.contains::<dyn KeyValueService>());
    assert_eq!(
        registry
            .require::<dyn CustomGreetingService>()
            .unwrap()
            .greet("glint"),
        "hello, glint"
    );

    futures::executor::block_on(async {
        let resp = registry
            .require_network()
            .unwrap()
            .fetch(NetworkFetch::get("https://example.test/item"))
            .await
            .unwrap();
        assert!(resp.is_success());
        let val: serde_json::Value = resp.json().unwrap();
        assert_eq!(val["ok"], true);

        let inserted = registry
            .require_database()
            .unwrap()
            .execute(
                "INSERT".into(),
                vec![DbValue::Integer(2), DbValue::Text("Beta".into())],
            )
            .await
            .unwrap();
        assert_eq!(inserted, 1);

        let queried = registry
            .require_database()
            .unwrap()
            .query("SELECT".into(), vec![DbValue::Integer(2)])
            .await
            .unwrap();
        assert_eq!(queried.rows.len(), 1);
        assert_eq!(queried.rows[0].get_str("title"), Some("Beta"));

        let kv = registry.require_kv().unwrap();
        kv.set("theme".into(), "dark".into()).await.unwrap();
        assert_eq!(kv.get("theme").await.unwrap().as_deref(), Some("dark"));
        kv.delete("theme").await.unwrap();
        assert_eq!(kv.get("theme").await.unwrap(), None);
    });
}

#[gpui::test]
fn contributor_registration_places_all_regions_correctly(cx: &mut gpui::TestAppContext) {
    for theme in [ThemePreset::JetBrainsDark, ThemePreset::Moonstone] {
        let (layout, window) = cx.add_window_view(|_, cx| {
            let mut config = IslandLayoutConfig::default();
            config.theme = Some(theme);
            let mut view = IslandLayout::with_config(config, ServiceRegistry::new(), cx);
            view.register_view(FullDemoContributor, cx);
            view
        });
        window.simulate_resize(size(px(1280.), px(800.)));
        window.run_until_parked();

        let topbar = window.debug_bounds("island-topbar").unwrap();
        let statusbar = window.debug_bounds("island-statusbar").unwrap();
        let rail = window.debug_bounds("island-icon-sidebar").unwrap();
        let left = window.debug_bounds("island-main-left").unwrap();
        let center = window.debug_bounds("island-main-center").unwrap();
        let bottom = window.debug_bounds("island-main-bottom").unwrap();
        let right = window.debug_bounds("island-main-right").unwrap();
        let left_div = window.debug_bounds("island-left-divider").unwrap();
        let right_div = window.debug_bounds("island-right-divider").unwrap();
        let bottom_div = window.debug_bounds("island-bottom-divider").unwrap();

        assert_eq!(topbar.top(), px(0.));
        assert_eq!(statusbar.bottom(), px(800.));
        assert_eq!(rail.left(), px(0.));
        assert!(left.left() >= rail.right());
        assert!(left_div.left() >= left.right() - px(1.));
        assert!(center.left() >= left_div.right() - px(1.));
        assert!(right_div.left() >= center.right() - px(1.));
        assert!(right.left() >= right_div.right() - px(1.));
        assert!(bottom_div.top() >= center.bottom() - px(1.));
        assert!(bottom.top() >= bottom_div.bottom() - px(1.));
        assert!(bottom.bottom() <= statusbar.top());
        assert!(left_div.size.width > px(0.));
        assert!(right_div.size.width > px(0.));
        assert!(bottom_div.size.height > px(0.));
        assert!(window.debug_bounds("demo-topbar-left").is_some());
        assert!(window.debug_bounds("demo-status-left").is_some());

        layout.read_with(window, |view, _| {
            assert!(view.is_slot_visible(PanelSlot::MainLeft));
            assert!(view.is_slot_visible(PanelSlot::MainBottom));
            assert!(view.is_slot_visible(PanelSlot::MainRight));
        });
    }
}

#[gpui::test]
fn drag_resizing_updates_clamps_and_double_click_resets(cx: &mut gpui::TestAppContext) {
    let (layout, window) = cx.add_window_view(|_, cx| {
        let mut config = IslandLayoutConfig::default();
        config.theme = Some(ThemePreset::JetBrainsDark);
        let mut view = IslandLayout::with_config(config, ServiceRegistry::new(), cx);
        view.register_view(FullDemoContributor, cx);
        view
    });
    window.simulate_resize(size(px(1280.), px(800.)));
    window.run_until_parked();

    // Drag left divider right by +80px.
    let left_div = window.debug_bounds("island-left-divider").unwrap();
    let start_l = left_div.center();
    window.simulate_mouse_down(start_l, MouseButton::Left, Modifiers::default());
    window.simulate_mouse_move(
        point(start_l.x + px(80.), start_l.y),
        MouseButton::Left,
        Modifiers::default(),
    );
    window.simulate_mouse_up(
        point(start_l.x + px(80.), start_l.y),
        MouseButton::Left,
        Modifiers::default(),
    );
    window.run_until_parked();
    layout.read_with(window, |view, _| {
        assert!((view.effective_left_width() - 340.0).abs() < 1.0);
    });

    // Drag right divider left by -60px (widens right panel).
    let right_div = window.debug_bounds("island-right-divider").unwrap();
    let start_r = right_div.center();
    window.simulate_mouse_down(start_r, MouseButton::Left, Modifiers::default());
    window.simulate_mouse_move(
        point(start_r.x - px(60.), start_r.y),
        MouseButton::Left,
        Modifiers::default(),
    );
    window.simulate_mouse_up(
        point(start_r.x - px(60.), start_r.y),
        MouseButton::Left,
        Modifiers::default(),
    );
    window.run_until_parked();
    layout.read_with(window, |view, _| {
        assert!((view.effective_right_width() - 380.0).abs() < 1.0);
    });

    // Drag bottom divider up by -50px (grows bottom panel).
    let bottom_div = window.debug_bounds("island-bottom-divider").unwrap();
    let start_b = bottom_div.center();
    window.simulate_mouse_down(start_b, MouseButton::Left, Modifiers::default());
    window.simulate_mouse_move(
        point(start_b.x, start_b.y - px(50.)),
        MouseButton::Left,
        Modifiers::default(),
    );
    window.simulate_mouse_up(
        point(start_b.x, start_b.y - px(50.)),
        MouseButton::Left,
        Modifiers::default(),
    );
    window.run_until_parked();
    layout.read_with(window, |view, _| {
        assert!((view.effective_bottom_height() - 270.0).abs() < 1.0);
    });

    // Clamping respects min/max bounds.
    layout.update(window, |view, cx| {
        view.set_slot_size(PanelSlot::MainLeft, 9999.0, cx);
        assert!(view.effective_left_width() <= view.config().left_max_width);
        view.set_slot_size(PanelSlot::MainLeft, 10.0, cx);
        assert_eq!(view.effective_left_width(), view.config().left_min_width);
    });

    // Double-click left divider resets to default width.
    window.run_until_parked();
    let left_div = window.debug_bounds("island-left-divider").unwrap();
    let center = left_div.center();
    window.simulate_event(gpui::MouseDownEvent {
        position: center,
        modifiers: Modifiers::default(),
        button: MouseButton::Left,
        click_count: 2,
        first_mouse: false,
    });
    window.simulate_event(gpui::MouseUpEvent {
        position: center,
        modifiers: Modifiers::default(),
        button: MouseButton::Left,
        click_count: 2,
    });
    window.run_until_parked();
    layout.read_with(window, |view, _| {
        assert!((view.effective_left_width() - view.config().left_default_width).abs() < 1.0);
    });
}

#[gpui::test]
fn cross_panel_actions_and_native_dispatch_flow(cx: &mut gpui::TestAppContext) {
    struct CenterReceiver {
        db: Arc<dyn DatabaseService>,
        net: Arc<dyn NetworkService>,
        actions: ActionDispatcher,
        loaded: SharedString,
    }

    impl Render for CenterReceiver {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().child(self.loaded.clone())
        }
    }

    struct StatusReceiver {
        summary: SharedString,
    }

    impl Render for StatusReceiver {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().child(self.summary.clone())
        }
    }

    let db = Arc::new(MockDatabase::new(vec![(42, "Island Spec")]));
    let net = Arc::new(MockNetwork::new());
    net.insert("https://example.test/42", 200, r#"{"badge":"synced"}"#);
    let services = ServiceRegistry::new();
    services.register_database(db);
    services.register_network(net);

    let center_holder: Arc<Mutex<Option<Entity<CenterReceiver>>>> = Arc::new(Mutex::new(None));
    let status_holder: Arc<Mutex<Option<Entity<StatusReceiver>>>> = Arc::new(Mutex::new(None));

    struct WiredContributor {
        center_holder: Arc<Mutex<Option<Entity<CenterReceiver>>>>,
        status_holder: Arc<Mutex<Option<Entity<StatusReceiver>>>>,
    }

    impl IslandViewContributor for WiredContributor {
        fn contributor_id(&self) -> &'static str {
            "wired"
        }

        fn register(
            &self,
            registrar: &mut IslandRegistrar<'_>,
            ctx: &IslandViewContext,
            cx: &mut App,
        ) {
            let db = ctx.services.require_database().unwrap();
            let net = ctx.services.require_network().unwrap();
            let actions = ctx.actions.clone();
            let center = cx.new(|_| CenterReceiver {
                db,
                net,
                actions,
                loaded: "empty".into(),
            });
            let status = cx.new(|_| StatusReceiver {
                summary: "idle".into(),
            });
            registrar.on_entity_action(&center, |view, action: &OpenRecordAction, window, cx| {
                let id = action.id;
                let row = futures::executor::block_on(
                    view.db.query("SELECT".into(), vec![DbValue::Integer(id)]),
                )
                .unwrap();
                let resp = futures::executor::block_on(
                    view.net.fetch(NetworkFetch::get(format!("https://example.test/{id}"))),
                )
                .unwrap();
                let title = row.rows[0].get_str("title").unwrap_or("unknown");
                let badge = resp.json::<serde_json::Value>().unwrap()["badge"]
                    .as_str()
                    .unwrap_or("")
                    .to_owned();
                let summary: SharedString = format!("{title} ({badge})").into();
                view.loaded = summary.clone();
                view.actions.dispatch(RecordLoadedAction { summary }, window, cx);
                cx.notify();
            });
            registrar.on_entity_action(&status, |view, action: &RecordLoadedAction, _, cx| {
                view.summary = action.summary.clone();
                cx.notify();
            });
            registrar.register_main_center(MainCenterPanel::new("center", "Detail", center.clone()));
            registrar.register_main_right(
                MainRightPanel::new("right", "Inspector", status.clone()).icon(Icon::Sidebar),
            );
            registrar.register_statusbar(StatusBarItem::view(
                "status-summary",
                StatusBarAlign::Right,
                status.clone(),
            ));
            registrar.register_icon_sidebar(
                IconSidebarItem::new("rail-right", "Inspector", Icon::Sidebar)
                    .toggle_slot(PanelSlot::MainRight),
            );
            *self.center_holder.lock().unwrap() = Some(center);
            *self.status_holder.lock().unwrap() = Some(status);
        }
    }

    let (layout, window) = cx.add_window_view(|_, cx| {
        let mut view = IslandLayout::new(services, cx);
        view.register_view(
            WiredContributor {
                center_holder: center_holder.clone(),
                status_holder: status_holder.clone(),
            },
            cx,
        );
        view
    });
    window.simulate_resize(size(px(1200.), px(760.)));
    window.run_until_parked();

    // Dispatch custom action through ActionDispatcher -> Center -> chained Action -> StatusBar/Right.
    let dispatcher = layout.read_with(window, |view, _| view.actions().clone());
    window.update(|window, cx| {
        assert!(dispatcher.dispatch(OpenRecordAction { id: 42 }, window, cx));
    });
    window.run_until_parked();

    let center = center_holder.lock().unwrap().clone().unwrap();
    let status = status_holder.lock().unwrap().clone().unwrap();
    center.read_with(window, |c, _| {
        assert_eq!(c.loaded.as_ref(), "Island Spec (synced)");
    });
    status.read_with(window, |s, _| {
        assert_eq!(s.summary.as_ref(), "Island Spec (synced)");
    });

    // Focus root and dispatch built-in GPUI action natively via window.dispatch_action.
    window.update(|window, cx| {
        let handle = layout.read(cx).focus_handle(cx);
        window.focus(&handle, cx);
        window.dispatch_action(
            Box::new(TogglePanelSlot {
                slot: PanelSlot::MainRight,
            }),
            cx,
        );
    });
    window.run_until_parked();
    layout.read_with(window, |view, _| {
        assert!(!view.is_slot_visible(PanelSlot::MainRight));
    });

    // Clicking the icon sidebar button toggles it back open.
    let rail_btn = window.debug_bounds("rail-right").unwrap();
    window.simulate_click(rail_btn.center(), Modifiers::default());
    window.run_until_parked();
    layout.read_with(window, |view, _| {
        assert!(view.is_slot_visible(PanelSlot::MainRight));
    });
}

#[gpui::test]
fn snapshot_roundtrip_and_panel_unregistration(cx: &mut gpui::TestAppContext) {
    let (layout, window) = cx.add_window_view(|_, cx| {
        let mut view = IslandLayout::new(ServiceRegistry::new(), cx);
        view.register_view(FullDemoContributor, cx);
        let extra = cx.new(|_| LabelPanel {
            text: "Extra".into(),
            selector: "demo-extra-body",
        });
        view.register_main_right(
            MainRightPanel::new("right-2", "Outline", extra)
                .closable(true)
                .order(10),
            cx,
        );
        view
    });
    window.simulate_resize(size(px(1280.), px(800.)));
    window.run_until_parked();

    let json = layout.update(window, |view, cx| {
        view.set_slot_size(PanelSlot::MainLeft, 310.0, cx);
        view.set_slot_size(PanelSlot::MainRight, 350.0, cx);
        view.set_slot_size(PanelSlot::MainBottom, 250.0, cx);
        view.set_slot_visible(PanelSlot::MainBottom, false, cx);
        view.activate_panel("right-2", cx);
        serde_json::to_string(&view.snapshot_state()).unwrap()
    });

    let decoded: IslandLayoutSnapshot = serde_json::from_str(&json).unwrap();
    layout.update(window, |view, cx| {
        view.reset_sizes(cx);
        view.set_slot_visible(PanelSlot::MainBottom, true, cx);
        view.restore_state(&decoded, cx);
        assert!((view.effective_left_width() - 310.0).abs() < 1.0);
        assert!((view.effective_right_width() - 350.0).abs() < 1.0);
        assert!((view.effective_bottom_height() - 250.0).abs() < 1.0);
        assert!(!view.is_slot_visible(PanelSlot::MainBottom));
        assert_eq!(
            view.active_panel_id(PanelSlot::MainRight).map(|s| s.as_ref()),
            Some("right-2")
        );

        view.close_panel("right-2", cx);
        assert_eq!(
            view.active_panel_id(PanelSlot::MainRight).map(|s| s.as_ref()),
            Some("right-1")
        );
    });
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, gpui::Action)]
#[action(no_json, no_register)]
struct ReentrantThemeAction;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, gpui::Action)]
#[action(no_json, no_register)]
struct ReentrantAltThemeAction;

#[gpui::test]
fn icon_sidebar_custom_action_can_update_layout_without_reentrant_panic(
    cx: &mut gpui::TestAppContext,
) {
    let (layout, window) = cx.add_window_view(|_, cx| {
        let mut config = IslandLayoutConfig::default();
        config.theme = Some(ThemePreset::JetBrainsDark);
        let mut view = IslandLayout::with_config(config, ServiceRegistry::new(), cx);
        view.register_icon_sidebar(
            IconSidebarItem::new("rail-reentrant", "Theme", Icon::HalfCircle)
                .group(IconSidebarGroup::footer())
                .on_select_action(ReentrantThemeAction)
                .on_alt_action(ReentrantAltThemeAction),
            cx,
        );
        view
    });

    let weak_layout = layout.downgrade();
    let weak_alt = layout.downgrade();
    let dispatcher = layout.read_with(window, |view, _| view.actions().clone());
    dispatcher.on_action::<ReentrantThemeAction>(move |_, _, cx| {
        let _ = weak_layout.update(cx, |view, cx| {
            let next = if view.config().theme == Some(ThemePreset::JetBrainsDark) {
                ThemePreset::JetBrainsLight
            } else {
                ThemePreset::JetBrainsDark
            };
            view.set_theme(Some(next), cx);
        });
    });
    dispatcher.on_action::<ReentrantAltThemeAction>(move |_, _, cx| {
        let _ = weak_alt.update(cx, |view, cx| {
            view.set_theme(Some(ThemePreset::Moonstone), cx);
        });
    });

    window.simulate_resize(size(px(1000.), px(700.)));
    window.run_until_parked();

    let btn = window.debug_bounds("rail-reentrant").unwrap();
    window.simulate_click(btn.center(), Modifiers::default());
    window.run_until_parked();
    layout.read_with(window, |view, _| {
        assert_eq!(view.config().theme, Some(ThemePreset::JetBrainsLight));
    });

    window.simulate_click(
        btn.center(),
        Modifiers {
            alt: true,
            ..Default::default()
        },
    );
    window.run_until_parked();
    layout.read_with(window, |view, _| {
        assert_eq!(view.config().theme, Some(ThemePreset::Moonstone));
    });

    window.update(|window, cx| {
        assert!(dispatcher.dispatch(
            SelectSidebarItem {
                item_id: "rail-reentrant".into(),
            },
            window,
            cx,
        ));
    });
    window.run_until_parked();
    layout.read_with(window, |view, _| {
        assert_eq!(view.config().theme, Some(ThemePreset::JetBrainsDark));
    });
}

#[gpui::test]
fn overlays_support_modal_anchored_popover_escape_and_backdrop_dismiss(
    cx: &mut gpui::TestAppContext,
) {
    struct OverlayContributor;

    impl IslandViewContributor for OverlayContributor {
        fn contributor_id(&self) -> &'static str {
            "overlays"
        }

        fn register(
            &self,
            registrar: &mut IslandRegistrar<'_>,
            _ctx: &IslandViewContext,
            cx: &mut App,
        ) {
            let dialog = cx.new(|_| LabelPanel {
                text: "Modal body".into(),
                selector: "overlay-modal-body",
            });
            let popover = cx.new(|_| LabelPanel {
                text: "Dropdown body".into(),
                selector: "overlay-popover-body",
            });
            let locked = cx.new(|_| LabelPanel {
                text: "Locked dialog".into(),
                selector: "overlay-locked-body",
            });
            registrar.register_overlay(OverlayPanel::modal("confirm-modal", dialog).width(400.0));
            registrar.register_overlay(
                OverlayPanel::popover("status-menu", popover)
                    .width(240.0)
                    .max_height(200.0)
                    .placement(OverlayPlacement::AboveLeft),
            );
            registrar.register_overlay(
                OverlayPanel::modal("locked-modal", locked)
                    .width(360.0)
                    .dismiss_on_escape(false)
                    .dismiss_on_backdrop(false),
            );
        }
    }

    let (layout, window) = cx.add_window_view(|_, cx| {
        let mut view = IslandLayout::new(ServiceRegistry::new(), cx);
        view.register_view(FullDemoContributor, cx);
        view.register_view(OverlayContributor, cx);
        view
    });
    window.simulate_resize(size(px(1200.), px(760.)));
    window.run_until_parked();

    let dispatcher = layout.read_with(window, |view, _| {
        assert!(!view.has_active_overlay());
        view.actions().clone()
    });

    // Open modal dialog via action and verify centered bounds.
    window.update(|window, cx| {
        assert!(dispatcher.dispatch(OpenOverlay::modal("confirm-modal"), window, cx));
    });
    window.run_until_parked();
    layout.read_with(window, |view, _| {
        assert!(view.has_active_overlay());
        assert!(view.is_overlay_open("confirm-modal"));
    });
    let modal_bounds = window.debug_bounds("island-overlay-confirm-modal").unwrap();
    assert!(modal_bounds.left() > px(100.));
    assert!(modal_bounds.right() < px(1100.));
    assert!(modal_bounds.top() > px(50.));
    assert!(modal_bounds.bottom() < px(710.));

    // Clicking backdrop dismisses modal.
    window.simulate_click(point(px(10.), px(10.)), Modifiers::default());
    window.run_until_parked();
    layout.read_with(window, |view, _| {
        assert!(!view.is_overlay_open("confirm-modal"));
        assert!(!view.has_active_overlay());
    });

    // Open upward popover anchored near bottom status bar.
    let anchor = point(px(180.), px(742.));
    window.update(|window, cx| {
        assert!(dispatcher.dispatch(ToggleOverlay::anchored("status-menu", anchor), window, cx));
    });
    window.run_until_parked();
    let popover_bounds = window.debug_bounds("island-overlay-status-menu").unwrap();
    assert!(popover_bounds.bottom() <= anchor.y);
    assert!(popover_bounds.left() >= px(8.));
    assert!(popover_bounds.right() <= px(1192.));

    // Pressing Escape closes the topmost dismissible overlay.
    window.update(|window, cx| {
        let handle = layout.read(cx).focus_handle(cx);
        window.focus(&handle, cx);
    });
    window.simulate_keystrokes("escape");
    window.run_until_parked();
    layout.read_with(window, |view, _| {
        assert!(!view.has_active_overlay());
    });

    // Non-dismissible modal ignores Escape and backdrop click, closes only via CloseOverlay.
    window.update(|window, cx| {
        assert!(dispatcher.dispatch(OpenOverlay::modal("locked-modal"), window, cx));
    });
    window.run_until_parked();
    window.simulate_click(point(px(10.), px(10.)), Modifiers::default());
    window.simulate_keystrokes("escape");
    window.run_until_parked();
    layout.read_with(window, |view, _| {
        assert!(view.is_overlay_open("locked-modal"));
    });
    window.update(|window, cx| {
        assert!(dispatcher.dispatch(CloseOverlay::new("locked-modal"), window, cx));
    });
    window.run_until_parked();
    layout.read_with(window, |view, _| {
        assert!(!view.has_active_overlay());
    });
}

#[test]
fn animation_config_and_midflight_reversal_metrics() {
    use super::animation::{dock_frame_metrics, scaled_transition_duration};
    use std::time::Duration;

    let default = IslandAnimationConfig::default();
    assert!(default.is_active(false));
    assert!(!default.is_active(true));

    let disabled = IslandAnimationConfig::disabled();
    assert!(!disabled.is_active(false));
    assert!(!disabled.is_active(true));

    let snappy = IslandAnimationConfig::snappy();
    let gentle = IslandAnimationConfig::gentle();
    assert!(snappy.dock_open_duration < default.dock_open_duration);
    assert!(gentle.dock_open_duration > default.dock_open_duration);

    assert_eq!(PanelEasing::Linear.eval(0.5), 0.5);
    assert!(PanelEasing::EaseOutCubic.eval(0.5) > 0.5);
    assert!(PanelEasing::EaseOutQuint.eval(0.5) > PanelEasing::EaseOutCubic.eval(0.5));

    assert_eq!(dock_frame_metrics(200.0, 0.0), (0.0, 0.0));
    assert_eq!(dock_frame_metrics(200.0, 1.0), (200.0, 1.0));
    let (mid_size, mid_opacity) = dock_frame_metrics(200.0, 0.5);
    assert!((mid_size - 100.0).abs() < 0.01);
    assert!(mid_opacity > 0.5 && mid_opacity < 1.0);

    let full = scaled_transition_duration(Duration::from_millis(200), 0.0, 1.0);
    let half = scaled_transition_duration(Duration::from_millis(200), 0.5, 1.0);
    let tiny = scaled_transition_duration(Duration::from_millis(200), 0.99, 1.0);
    assert_eq!(full, Duration::from_millis(200));
    assert_eq!(half, Duration::from_millis(100));
    assert_eq!(tiny, Duration::from_millis(40));
    assert_eq!(
        scaled_transition_duration(Duration::from_millis(200), 1.0, 1.0),
        Duration::ZERO
    );
}

#[gpui::test]
fn dock_and_overlay_show_hide_animations_and_reduce_motion(cx: &mut gpui::TestAppContext) {
    use std::time::Duration;

    struct AnimOverlayContributor;
    impl IslandViewContributor for AnimOverlayContributor {
        fn contributor_id(&self) -> &'static str {
            "anim-overlay"
        }

        fn register(
            &self,
            registrar: &mut IslandRegistrar<'_>,
            _ctx: &IslandViewContext,
            cx: &mut App,
        ) {
            let modal = cx.new(|_| LabelPanel {
                text: "Animated modal".into(),
                selector: "anim-modal-body",
            });
            registrar.register_overlay(OverlayPanel::modal("anim-modal", modal));
        }
    }

    let (layout, window) = cx.add_window_view(|_, cx| {
        let mut view = IslandLayout::new(ServiceRegistry::new(), cx);
        view.register_view(FullDemoContributor, cx);
        view.register_view(AnimOverlayContributor, cx);
        view
    });
    window.simulate_resize(size(px(1200.), px(760.)));
    window.run_until_parked();

    // Initial mount should not be animating.
    layout.read_with(window, |view, _| {
        assert!(!view.is_slot_animating(PanelSlot::MainLeft));
        assert!(!view.is_slot_animating(PanelSlot::MainRight));
        assert!(!view.is_slot_animating(PanelSlot::MainBottom));
    });

    // Hiding MainLeft starts closing animation while logical visibility flips immediately.
    layout.update(window, |view, cx| {
        view.set_slot_visible(PanelSlot::MainLeft, false, cx);
        assert!(!view.is_slot_visible(PanelSlot::MainLeft));
        assert!(view.is_slot_animating(PanelSlot::MainLeft));
    });
    window
        .executor()
        .advance_clock(Duration::from_millis(250));
    window.run_until_parked();
    layout.read_with(window, |view, _| {
        assert!(!view.is_slot_animating(PanelSlot::MainLeft));
    });

    // Rapid close -> reopen reverses mid-flight and settles visible.
    layout.update(window, |view, cx| {
        view.set_slot_visible(PanelSlot::MainRight, false, cx);
        assert!(view.is_slot_animating(PanelSlot::MainRight));
        view.set_slot_visible(PanelSlot::MainRight, true, cx);
        assert!(view.is_slot_visible(PanelSlot::MainRight));
        assert!(view.is_slot_animating(PanelSlot::MainRight));
    });
    window
        .executor()
        .advance_clock(Duration::from_millis(250));
    window.run_until_parked();
    layout.read_with(window, |view, _| {
        assert!(view.is_slot_visible(PanelSlot::MainRight));
        assert!(!view.is_slot_animating(PanelSlot::MainRight));
    });

    // Bottom panel hide/show animates and settles.
    layout.update(window, |view, cx| {
        view.set_slot_visible(PanelSlot::MainBottom, false, cx);
        assert!(view.is_slot_animating(PanelSlot::MainBottom));
    });
    window
        .executor()
        .advance_clock(Duration::from_millis(250));
    window.run_until_parked();
    layout.read_with(window, |view, _| {
        assert!(!view.is_slot_animating(PanelSlot::MainBottom));
    });

    // Overlay enter and exit animations settle while logical state updates immediately.
    layout.update(window, |view, cx| {
        view.open_overlay("anim-modal", None, None, cx);
        assert!(view.has_active_overlay());
        assert!(view.is_overlay_animating("anim-modal"));
    });
    window
        .executor()
        .advance_clock(Duration::from_millis(250));
    window.run_until_parked();
    layout.read_with(window, |view, _| {
        assert!(!view.is_overlay_animating("anim-modal"));
    });
    layout.update(window, |view, cx| {
        view.close_overlay("anim-modal", cx);
        assert!(!view.has_active_overlay());
        assert!(view.is_overlay_animating("anim-modal"));
    });
    window
        .executor()
        .advance_clock(Duration::from_millis(250));
    window.run_until_parked();
    layout.read_with(window, |view, _| {
        assert!(!view.is_overlay_animating("anim-modal"));
    });

    // reduce_motion disables animations immediately.
    window.update(|_, cx| cx.set_reduce_motion(true));
    layout.update(window, |view, cx| {
        view.set_slot_visible(PanelSlot::MainLeft, true, cx);
        assert!(!view.is_slot_animating(PanelSlot::MainLeft));
        view.open_overlay("anim-modal", None, None, cx);
        assert!(!view.is_overlay_animating("anim-modal"));
        view.close_overlay("anim-modal", cx);
        assert!(!view.is_overlay_animating("anim-modal"));
    });

    // SetAnimationsEnabled { enabled: false } also disables animations even without reduce_motion.
    window.update(|_, cx| cx.set_reduce_motion(false));
    let dispatcher = layout.read_with(window, |view, _| view.actions().clone());
    window.update(|window, cx| {
        assert!(dispatcher.dispatch(SetAnimationsEnabled { enabled: false }, window, cx));
    });
    layout.update(window, |view, cx| {
        view.set_slot_visible(PanelSlot::MainLeft, false, cx);
        assert!(!view.is_slot_animating(PanelSlot::MainLeft));
        view.open_overlay("anim-modal", None, None, cx);
        assert!(!view.is_overlay_animating("anim-modal"));
    });
}

#[test]
fn window_options_hides_native_titlebar_and_aligns_traffic_lights() {
    let default_cfg = IslandLayoutConfig::default();
    let bounds = gpui::WindowBounds::Windowed(gpui::Bounds::new(
        point(px(0.), px(0.)),
        size(px(1200.), px(800.)),
    ));
    let opts = IslandLayout::window_options(&default_cfg, "Test", bounds);
    let titlebar = opts.titlebar.expect("titlebar options must be set");
    assert!(titlebar.appears_transparent);
    assert_eq!(titlebar.title.as_deref(), Some("Test"));
    assert_eq!(titlebar.traffic_light_position, Some(point(px(16.), px(14.))));

    let mut compact_cfg = IslandLayoutConfig::default();
    compact_cfg.topbar_height = 36.0;
    let compact_tb = compact_cfg.titlebar_options("Compact");
    assert!(compact_tb.appears_transparent);
    assert_eq!(compact_tb.traffic_light_position, Some(point(px(16.), px(11.))));
}

#[test]
fn shortcut_validation_normalization_and_formatting() {
    let normalized = Shortcut::new("primary-b");
    assert_eq!(normalized.keystrokes.as_ref(), "secondary-b");
    assert!(normalized.validate().is_ok());

    let chord = Shortcut::new("primary-k primary-s");
    assert_eq!(chord.keystrokes.as_ref(), "secondary-k secondary-s");
    assert!(chord.validate().is_ok());

    let invalid = Shortcut::new("   ");
    assert!(invalid.validate().is_err());

    let label = Shortcut::primary_shift("p").formatted_label();
    if cfg!(target_os = "macos") {
        assert_eq!(label.as_ref(), "⇧⌘P");
    } else {
        assert_eq!(label.as_ref(), "Ctrl+Shift+P");
    }

    let custom_label = Shortcut::primary("k").label("Custom").formatted_label();
    assert_eq!(custom_label.as_ref(), "Custom");
}

#[gpui::test]
fn commands_bind_shortcuts_execute_rebind_and_open_palette(cx: &mut gpui::TestAppContext) {
    use std::sync::atomic::{AtomicUsize, Ordering};

    let counter = Arc::new(AtomicUsize::new(0));
    let disabled_counter = Arc::new(AtomicUsize::new(0));

    struct CmdContributor {
        counter: Arc<AtomicUsize>,
        disabled_counter: Arc<AtomicUsize>,
    }

    impl IslandViewContributor for CmdContributor {
        fn contributor_id(&self) -> &'static str {
            "commands"
        }

        fn register(
            &self,
            registrar: &mut IslandRegistrar<'_>,
            _ctx: &IslandViewContext,
            _cx: &mut App,
        ) {
            let c = self.counter.clone();
            let dc = self.disabled_counter.clone();
            registrar.register_command(
                LayoutCommand::new("toggle-left", "Toggle Left")
                    .shortcut(Shortcut::primary("b"))
                    .action(TogglePanelSlot {
                        slot: PanelSlot::MainLeft,
                    }),
            );
            registrar.register_command(
                LayoutCommand::new("custom-bump", "Bump Counter")
                    .shortcut(Shortcut::primary_shift("x"))
                    .on_run(move |_, _| {
                        c.fetch_add(1, Ordering::SeqCst);
                    }),
            );
            registrar.register_command(
                LayoutCommand::new("disabled-cmd", "Disabled")
                    .enabled_fn(|_| false)
                    .on_run(move |_, _| {
                        dc.fetch_add(1, Ordering::SeqCst);
                    }),
            );
        }
    }

    let (layout, window) = cx.add_window_view(|_, cx| {
        crate::components::bind_text_entry_keys(cx);
        let mut config = IslandLayoutConfig::default();
        config.animations = IslandAnimationConfig::disabled();
        let mut view = IslandLayout::with_config(config, ServiceRegistry::new(), cx);
        view.register_view(FullDemoContributor, cx);
        view.register_view(
            CmdContributor {
                counter: counter.clone(),
                disabled_counter: disabled_counter.clone(),
            },
            cx,
        );
        view
    });
    window.simulate_resize(size(px(1200.), px(760.)));
    window.run_until_parked();
    window.update(|window, cx| {
        let handle = layout.read(cx).focus_handle(cx);
        window.focus(&handle, cx);
    });

    // Trigger toggle-left via bound shortcut.
    window.simulate_keystrokes("secondary-b");
    window.run_until_parked();
    layout.read_with(window, |view, _| {
        assert!(!view.is_slot_visible(PanelSlot::MainLeft));
    });
    window.simulate_keystrokes("secondary-b");
    window.run_until_parked();
    layout.read_with(window, |view, _| {
        assert!(view.is_slot_visible(PanelSlot::MainLeft));
    });

    // Trigger custom callback command via bound shortcut.
    window.simulate_keystrokes("secondary-shift-x");
    window.run_until_parked();
    assert_eq!(counter.load(Ordering::SeqCst), 1);

    // Disabled command must not run.
    let dispatcher = layout.read_with(window, |view, _| view.actions().clone());
    window.update(|window, cx| {
        assert!(dispatcher.dispatch(RunCommand::new("disabled-cmd"), window, cx));
    });
    window.run_until_parked();
    assert_eq!(disabled_counter.load(Ordering::SeqCst), 0);

    // Rebind toggle-left from secondary-b to secondary-l.
    layout.update(window, |view, cx| {
        assert!(
            view.rebind_command_shortcuts("toggle-left", vec![Shortcut::primary("l")], cx)
                .is_ok()
        );
        assert!(
            view.rebind_command_shortcuts("toggle-left", vec![Shortcut::new("   ")], cx)
                .is_err()
        );
    });
    window.simulate_keystrokes("secondary-b");
    window.run_until_parked();
    layout.read_with(window, |view, _| {
        assert!(view.is_slot_visible(PanelSlot::MainLeft));
    });
    window.simulate_keystrokes("secondary-l");
    window.run_until_parked();
    layout.read_with(window, |view, _| {
        assert!(!view.is_slot_visible(PanelSlot::MainLeft));
    });

    // Built-in CommandPalette opens via shortcut and lists registered commands.
    window.simulate_keystrokes("secondary-shift-p");
    window.run_until_parked();
    layout.read_with(window, |view, cx| {
        assert!(view.is_command_palette_open(cx));
        assert!(view.has_active_overlay());
        let ids: Vec<String> = view
            .command_items(cx)
            .into_iter()
            .map(|i| i.id.to_string())
            .collect();
        assert!(ids.contains(&"toggle-left".to_owned()));
        assert!(ids.contains(&"custom-bump".to_owned()));
    });

    window.update(|window, cx| {
        assert!(dispatcher.dispatch(CloseCommandPalette, window, cx));
    });
    window.run_until_parked();
    layout.read_with(window, |view, cx| {
        assert!(!view.is_command_palette_open(cx));
        assert!(!view.has_active_overlay());
    });
}
