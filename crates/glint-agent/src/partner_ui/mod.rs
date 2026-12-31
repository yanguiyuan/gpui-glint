//! Native companion management, shared by Workbench and standalone Agent.
use super::*;

mod avatar;
mod host;
pub(super) use host::PartnerHost;
mod deletion;
mod memories;
mod overview;
mod settings;
#[cfg(test)]
mod tests;
mod transfer;
mod views;
mod wake;
use crate::partners;
use gpui::ColorExt;
use gpui_glint::components::{
    InputField, PromptEditor, Select, SelectEvent, SelectOption, Switch, TaskSlot,
};
use views::*;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Tab {
    #[default]
    Overview,
    Memories,
    Wake,
    Settings,
}
impl Tab {
    fn label(self) -> &'static str {
        match self {
            Self::Overview => "近况",
            Self::Memories => "记忆",
            Self::Wake => "唤醒计划",
            Self::Settings => "设定",
        }
    }
    fn key(self) -> &'static str {
        match self {
            Self::Overview => "overview",
            Self::Memories => "memories",
            Self::Wake => "wake",
            Self::Settings => "settings",
        }
    }
}
#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum MemoryFilter {
    #[default]
    All,
    Active,
    Dormant,
    Pinned,
}
impl MemoryFilter {
    fn matches(self, e: &partners::Entry) -> bool {
        match self {
            Self::All => true,
            Self::Active => e.activation(chrono::Utc::now().timestamp()) >= 0.2,
            Self::Dormant => e.activation(chrono::Utc::now().timestamp()) < 0.2,
            Self::Pinned => e.pinned,
        }
    }
}
#[derive(Default)]
struct CatalogSnapshot {
    items: std::sync::Arc<Vec<partners::Partner>>,
    avatar_paths: std::collections::HashMap<String, Option<PathBuf>>,
    loaded: Option<std::time::Instant>,
    task: TaskSlot,
}

pub(super) enum PartnerEvent {
    CatalogChanged,
    ModelChanged(Uuid, Option<partner_model::Selection>),
    Delete(Uuid),
    Chat(Uuid),
    OpenSession(Uuid),
    CalendarChanged,
    EditSchedule(Uuid),
    StartGoal(Uuid, Uuid),
    SetProactive(Uuid, bool),
}

impl gpui::EventEmitter<PartnerEvent> for PartnerView {}

pub(super) struct PartnerSidebar {
    view: Entity<PartnerView>,
    _observer: Subscription,
}

impl PartnerSidebar {
    pub(super) fn new(view: Entity<PartnerView>, cx: &mut Context<Self>) -> Self {
        let observer = cx.observe(&view, |_, _, cx| cx.notify());
        Self {
            view,
            _observer: observer,
        }
    }
}

impl Render for PartnerSidebar {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let compact = f32::from(window.viewport_size().width) < 740.;
        self.view.update(cx, |view, cx| {
            let items = view.catalog.borrow().items.clone();
            view.render_sidebar(&items, compact, cx)
        })
    }
}

impl Render for PartnerView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.render_page(window, cx)
    }
}

pub(super) struct PartnerView {
    path: PathBuf,
    schedules: std::sync::Arc<std::sync::Mutex<schedules::ScheduleStore>>,
    focus: gpui::FocusHandle,
    composer_focus: gpui::FocusHandle,
    project: Option<PathBuf>,
    project_sessions: std::collections::HashSet<Uuid>,
    model_options: Vec<SelectOption>,
    partner_models: std::collections::HashMap<Uuid, partner_model::Selection>,
    catalog: std::cell::RefCell<CatalogSnapshot>,
    model: Entity<Select>,
    thinking: Entity<Select>,
    selected: Option<Uuid>,
    name: Entity<TextEntry>,
    avatar: Entity<TextEntry>,
    description: Entity<PromptEditor>,
    partner_search: Entity<TextEntry>,
    tab: Tab,
    filter: MemoryFilter,
    scroll: ScrollHandle,
    search: Entity<TextEntry>,
    notice: Option<String>,
    confirming_delete: Option<Uuid>,
    confirming_partner: Option<Uuid>,
    cancel_focus: gpui::FocusHandle,
    confirm_focus: gpui::FocusHandle,
    avatar_task: Option<Task<()>>,
    transfer_task: Option<Task<()>>,
    expanded: Option<Uuid>,
}
impl PartnerView {
    pub(super) fn new(
        path: PathBuf,
        schedules: std::sync::Arc<std::sync::Mutex<schedules::ScheduleStore>>,
        focus: gpui::FocusHandle,
        composer_focus: gpui::FocusHandle,
        cx: &mut Context<Self>,
    ) -> Self {
        let search = cx.new(|cx| TextEntry::new(cx, "搜索历史，包括沉睡记忆…", ""));
        cx.observe(&search, |_, _, cx| cx.notify()).detach();
        let partner_search = cx.new(|cx| TextEntry::new(cx, "查找伙伴…", ""));
        cx.observe(&partner_search, |_, _, cx| cx.notify()).detach();
        let name = cx.new(|cx| TextEntry::new(cx, "名字可以以后再起", ""));
        let avatar = cx.new(|cx| TextEntry::new(cx, "头像符号，例如 ◌", "◌"));
        let description =
            cx.new(|cx| PromptEditor::new(cx, "可以留空，在合作中逐渐形成习惯").min_rows(4));
        for editor in [&name, &avatar] {
            cx.observe(editor, |_, _, cx| cx.notify()).detach();
        }
        cx.observe(&description, |_, _, cx| cx.notify()).detach();
        let model = cx.new(|cx| {
            Select::new([SelectOption::new("inherit", "跟随普通 Agent 模型")], cx)
                .selected("inherit")
                .searchable(true)
                .width(340.)
        });
        let thinking = cx.new(|cx| {
            Select::new(
                thinking_chip()
                    .options
                    .into_iter()
                    .map(|o| SelectOption::new(o.value, o.label)),
                cx,
            )
            .selected("default")
            .disabled(true)
            .width(200.)
        });
        for select in [&model, &thinking] {
            cx.subscribe(select, |this, select, event: &SelectEvent, cx| {
                let SelectEvent::Changed(value) = event;
                if select.entity_id() == this.model.entity_id() {
                    this.thinking.update(cx, |thinking, cx| {
                        thinking.set_disabled(value.as_ref() == "inherit", cx)
                    });
                }
                select.update(cx, |select, cx| {
                    select.set_selected(Some(value.clone()), cx)
                });
                cx.notify();
            })
            .detach();
        }
        Self {
            path,
            schedules,
            focus,
            composer_focus,
            project: None,
            project_sessions: Default::default(),
            model_options: Vec::new(),
            partner_models: Default::default(),
            catalog: Default::default(),
            model,
            thinking,
            partner_search,
            tab: Tab::Overview,
            filter: MemoryFilter::All,
            scroll: ScrollHandle::new(),
            selected: None,
            name,
            avatar,
            description,
            search,
            notice: None,
            confirming_delete: None,
            confirming_partner: None,
            cancel_focus: cx.focus_handle(),
            confirm_focus: cx.focus_handle(),
            avatar_task: None,
            transfer_task: None,
            expanded: None,
        }
    }
}
impl PartnerView {
    fn refresh_partner_snapshot(&self, cx: &mut Context<Self>) {
        {
            let mut catalog = self.catalog.borrow_mut();
            catalog.loaded = None;
            catalog.task.cancel();
            catalog.avatar_paths.clear();
        }
        self.cached_partners(cx);
    }
    pub(super) fn cached_partners(
        &self,
        cx: &mut Context<Self>,
    ) -> std::sync::Arc<Vec<partners::Partner>> {
        let mut catalog = self.catalog.borrow_mut();
        if !catalog.task.is_loading()
            && catalog
                .loaded
                .is_none_or(|time| time.elapsed() > std::time::Duration::from_secs(2))
        {
            let path = self.path.clone();
            let generation = catalog.task.begin();
            let task = cx.spawn(async move |this, cx| {
                let result = cx
                    .background_executor()
                    .spawn(async move {
                        let repo = partners::Repository::new(path);
                        let items = repo.list()?;
                        let mut avatar_paths = std::collections::HashMap::new();
                        for partner in &items {
                            if partners::is_avatar_reference(&partner.avatar) {
                                avatar_paths
                                    .entry(partner.avatar.clone())
                                    .or_insert_with(|| repo.avatar_path(&partner.avatar));
                            }
                        }
                        Ok::<_, String>((items, avatar_paths))
                    })
                    .await;
                let _ = this.update(cx, |this, cx| {
                    let changed = {
                        let mut catalog = this.catalog.borrow_mut();
                        if !catalog.task.finish(generation) {
                            return;
                        }
                        catalog.loaded = Some(std::time::Instant::now());
                        if let Ok((items, avatar_paths)) = result {
                            let changed = catalog.items.as_ref() != &items
                                || catalog.avatar_paths != avatar_paths;
                            if changed {
                                catalog.items = std::sync::Arc::new(items);
                                catalog.avatar_paths = avatar_paths;
                            }
                            changed
                        } else {
                            false
                        }
                    };
                    if changed {
                        cx.emit(PartnerEvent::CatalogChanged);
                        cx.notify();
                    }
                });
            });
            catalog.task.attach(generation, task);
        }
        catalog.items.clone()
    }

    fn cached_avatar_path(&self, reference: &str) -> Option<PathBuf> {
        if !partners::is_avatar_reference(reference) {
            return None;
        }
        if let Some(cached) = self.catalog.borrow().avatar_paths.get(reference) {
            return cached.clone();
        }
        let resolved = self.partner_repo().avatar_path(reference);
        self.catalog
            .borrow_mut()
            .avatar_paths
            .insert(reference.to_owned(), resolved.clone());
        resolved
    }

    fn theme(&self, cx: &App) -> ThemePreset {
        gpui_glint::theme::active_theme(cx)
    }

    fn reset_catalog(&mut self, items: Vec<partners::Partner>) {
        *self.catalog.get_mut() = CatalogSnapshot {
            items: std::sync::Arc::new(items),
            ..Default::default()
        };
    }

    fn set_notice(&mut self, notice: Option<String>, cx: &mut Context<Self>) {
        self.notice = notice;
        cx.notify();
    }
    fn partner_repo(&self) -> partners::Repository {
        partners::Repository::new(self.path.clone())
    }
    fn select_partner(&mut self, p: &partners::Partner, cx: &mut Context<Self>) {
        {
            let mut catalog = self.catalog.borrow_mut();
            // Selecting an existing row must not cancel a pending settings refresh.
            if !catalog.items.contains(p) {
                catalog.task.cancel();
                catalog.loaded = None;
                let items = std::sync::Arc::make_mut(&mut catalog.items);
                if let Some(item) = items.iter_mut().find(|item| item.id == p.id) {
                    *item = p.clone();
                } else {
                    items.push(p.clone());
                }
            }
        }
        let selection = self.partner_models.get(&p.id);
        let model = selection
            .map(|s| format!("{}:{}", s.provider_id, s.model))
            .unwrap_or_else(|| "inherit".into());
        let thinking = selection
            .map(|s| s.thinking.clone())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "default".into());
        let options = self.model_options.clone();
        self.model.update(cx, |select, cx| {
            select.set_options(options, cx);
            select.set_selected(Some(model.into()), cx);
        });
        self.thinking.update(cx, |select, cx| {
            select.set_selected(Some(thinking.into()), cx);
            select.set_disabled(selection.is_none(), cx);
        });
        self.avatar_task = None;
        self.selected = Some(p.id);
        self.confirming_delete = None;
        self.confirming_partner = None;
        self.tab = Tab::Overview;
        self.filter = MemoryFilter::All;
        self.expanded = None;
        self.scroll = ScrollHandle::new();
        self.name
            .update(cx, |e, cx| e.set_value(p.name.clone(), cx));
        self.avatar
            .update(cx, |e, cx| e.set_value(p.avatar.clone(), cx));
        self.description
            .update(cx, |e, cx| e.set_value(p.description.clone(), cx));
        self.search.update(cx, |e, cx| e.set_value("", cx));
        cx.notify();
    }
    fn partner_tab(&mut self, tab: Tab, cx: &mut Context<Self>) {
        self.tab = tab;
        self.scroll = ScrollHandle::new();
        cx.notify();
    }
    fn create_partner(&mut self, cx: &mut Context<Self>) {
        match self.partner_repo().create().and_then(|id| {
            self.partner_repo()
                .list()?
                .into_iter()
                .find(|p| p.id == id)
                .ok_or("伙伴创建后无法读取".into())
        }) {
            Ok(p) => {
                self.select_partner(&p, cx);
                cx.emit(PartnerEvent::CatalogChanged);
            }
            Err(e) => self.notice = Some(e),
        }
        cx.notify();
    }

    fn set_context(
        &mut self,
        project: Option<PathBuf>,
        project_sessions: std::collections::HashSet<Uuid>,
        model_options: Vec<SelectOption>,
        partner_models: &std::collections::HashMap<Uuid, partner_model::Selection>,
    ) {
        self.project = project;
        self.project_sessions = project_sessions;
        self.model_options = model_options;
        self.partner_models.clone_from(partner_models);
    }

    fn open(
        &mut self,
        settings: Option<Uuid>,
        preferred: Option<Uuid>,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let items = self.partner_repo().list()?;
        let target = settings.or(self.selected).or(preferred);
        let mut selected = target.and_then(|id| items.iter().find(|p| p.id == id));
        if settings.is_some() && selected.is_none() {
            return Err("伙伴已不可用".into());
        }
        selected = selected.or(items.first());
        let selected = selected.cloned();
        self.reset_catalog(items);
        if let Some(partner) = selected {
            self.select_partner(&partner, cx);
            if settings.is_some() {
                self.tab = Tab::Settings;
            }
        } else {
            self.selected = None;
        }
        cx.notify();
        Ok(())
    }
}
