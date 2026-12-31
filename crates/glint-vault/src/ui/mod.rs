mod browser;
mod render;
mod settings;
#[cfg(test)]
mod tests;

pub use settings::{VAULT_SETTINGS_ITEM_ID, VaultSettingsContributor};

use crate::browser::{Bridge, Pending, Reply};
use crate::store::{Entry, Vault, VaultStore, generate_password};
use gpui::{
    App, ClipboardItem, Context, Entity, FocusHandle, FontWeight, Render, SharedString,
    Subscription, Task, Window, div, prelude::*, px, rgb,
};
use gpui_glint::{
    components::{
        Button, ButtonKind, ButtonSize, Dialog, Icon, IconButton, InputField, Popover, SearchInput,
        Switch, TextEntry, Toast, ToastHost, ToastKind,
    },
    theme::ThemePreset,
};
use sha2::{Digest, Sha256};
use std::{
    path::PathBuf,
    time::{Duration, Instant},
};
use zeroize::Zeroizing;

/// Navigation event with no credential data. Hosts should show this page to confirm.
pub enum VaultEvent {
    BrowserFillRequested,
}

/// Embeddable page. The host owns navigation; this entity owns all decrypted data.
/// Unlock lasts until explicit locking or application exit; hiding preserves it.
pub struct VaultPage {
    environment: crate::Environment,
    store: VaultStore,
    toasts: Entity<ToastHost>,
    vault: Option<Vault>,
    initialized: bool,
    storage_ok: bool,
    visible: bool,
    browser_focus: FocusHandle,
    master: Entity<TextEntry>,
    confirmation: Entity<TextEntry>,
    new_master: Entity<TextEntry>,
    new_master_confirm: Entity<TextEntry>,
    search: Entity<TextEntry>,
    fields: Vec<Entity<TextEntry>>,
    selected: Option<String>,
    editing: bool,
    revealed: bool,
    deleting: bool,
    enabling_master: bool,
    pending_disable_master: bool,
    no_master_password: bool,
    notice: Option<String>,
    clipboard: Option<([u8; 32], Instant)>,
    bridge: Option<Bridge>,
    browser_pending: Option<(Pending, Instant)>,
    browser_auto_approve: bool,
    browser_match_website: bool,
    last_refresh: Instant,
    unlock_task: Option<Task<()>>,
    _timer: Task<()>,
    _subscriptions: Vec<Subscription>,
}
impl gpui::EventEmitter<VaultEvent> for VaultPage {}

struct VaultPageAdapter(Entity<VaultPage>);

fn entry_to_secret(entry: &crate::store::Entry) -> glint_platform::vault::VaultEntrySecret {
    glint_platform::vault::VaultEntrySecret {
        id: entry.id.clone(),
        title: entry.title.clone(),
        username: entry.username.clone(),
        website: entry.website.clone(),
        env_identifier: entry.env_identifier.clone(),
        password: entry.password.clone(),
        notes: entry.notes.clone(),
        updated_at: entry.updated_at.clone(),
    }
}

impl glint_platform::vault::VaultViewAdapter for VaultPageAdapter {
    fn view(&self) -> gpui::AnyView {
        self.0.clone().into()
    }

    fn environment(&self, cx: &gpui::App) -> glint_platform::vault::VaultEnvironment {
        self.0.read(cx).environment()
    }

    fn status_bar(&self, cx: &gpui::App) -> gpui_glint::components::WorkspaceStatusBar {
        self.0.read(cx).status_bar()
    }

    fn is_unlocked(&self, cx: &gpui::App) -> bool {
        self.0.read(cx).is_unlocked()
    }

    fn is_initialized(&self, cx: &gpui::App) -> bool {
        self.0.read(cx).is_initialized()
    }

    fn no_master_password_enabled(&self, cx: &gpui::App) -> bool {
        self.0.read(cx).no_master_password_enabled()
    }

    fn unlocked_entries(
        &self,
        cx: &gpui::App,
    ) -> Option<Vec<glint_platform::vault::VaultEntrySecret>> {
        self.0
            .read(cx)
            .unlocked_entries()
            .map(|entries| entries.iter().map(entry_to_secret).collect())
    }

    fn set_visible(&self, visible: bool, cx: &mut gpui::App) {
        self.0.update(cx, |vault, cx| vault.set_visible(visible, cx));
    }

    fn lock(&self, cx: &mut gpui::App) {
        self.0.update(cx, |vault, cx| vault.lock(cx));
    }

    fn unlock_passwordless_now(&self, cx: &mut gpui::App) {
        self.0
            .update(cx, |vault, cx| vault.unlock_passwordless_now(cx));
    }

    fn request_navigation(&self, cx: &mut gpui::App) {
        self.0.update(cx, |vault, cx| vault.request_navigation(cx));
    }

    fn set_no_master_password(&self, enabled: bool, cx: &mut gpui::App) {
        self.0
            .update(cx, |vault, cx| vault.set_no_master_password(enabled, cx));
    }

    fn observe(
        &self,
        cx: &mut gpui::App,
        mut callback: Box<dyn FnMut(&mut gpui::App) + 'static>,
    ) -> Subscription {
        cx.observe(&self.0, move |_, cx| callback(cx))
    }

    fn subscribe_navigation(
        &self,
        cx: &mut gpui::App,
        mut callback: Box<dyn FnMut(&mut gpui::App) + 'static>,
    ) -> Option<Subscription> {
        Some(cx.subscribe(&self.0, move |_, _: &VaultEvent, cx| callback(cx)))
    }
}

impl VaultPage {
    pub fn handle(entity: Entity<Self>) -> glint_platform::vault::VaultHandle {
        glint_platform::vault::VaultHandle::new(VaultPageAdapter(entity))
    }

    pub fn environment(&self) -> crate::Environment {
        self.environment.clone()
    }

    /// Returns `None` when locked; otherwise returns cloned entries from the unlocked vault.
    pub fn unlocked_entries(&self) -> Option<Vec<crate::store::Entry>> {
        self.vault.as_ref().map(|vault| vault.entries().to_vec())
    }

    pub fn status_bar(&self) -> gpui_glint::components::WorkspaceStatusBar {
        let state = if !self.storage_ok {
            "存储不可用"
        } else if self.is_unlocked() {
            "已解锁"
        } else if self.is_initialized() {
            "已锁定"
        } else {
            "尚未创建"
        };
        gpui_glint::components::WorkspaceStatusBar::text("密码箱", state)
    }

    pub fn is_unlocked(&self) -> bool {
        self.vault.is_some()
    }

    pub fn is_initialized(&self) -> bool {
        self.initialized
    }

    pub fn no_master_password_enabled(&self) -> bool {
        self.no_master_password
    }

    pub fn request_navigation(&mut self, cx: &mut Context<Self>) {
        cx.emit(VaultEvent::BrowserFillRequested);
    }

    pub fn unlock_passwordless_now(&mut self, cx: &mut Context<Self>) {
        if self.vault.is_some() || !self.storage_ok {
            return;
        }
        let result = if !self.initialized {
            self.store.create_passwordless()
        } else {
            self.store.unlock_passwordless()
        };
        match result {
            Ok(vault) => {
                self.vault = Some(vault);
                self.initialized = true;
                self.no_master_password = true;
                self.pending_disable_master = false;
                self.sync_environment();
                self.notice = None;
            }
            Err(error) => {
                self.pending_disable_master = self.initialized;
                self.notice = Some(error);
            }
        }
        cx.notify();
    }

    pub fn set_no_master_password(&mut self, enabled: bool, cx: &mut Context<Self>) {
        if enabled {
            if let Some(vault) = self.vault.as_mut() {
                match vault.disable_master_password() {
                    Ok(()) => {
                        self.no_master_password = true;
                        self.pending_disable_master = false;
                        self.notice = None;
                        self.toasts.update(cx, |host, cx| {
                            host.push(
                                Toast::new("已开启无需主密码")
                                    .description("下次打开将自动解锁密码箱")
                                    .kind(ToastKind::Success)
                                    .duration(Some(Duration::from_secs(3))),
                                cx,
                            )
                        });
                    }
                    Err(error) => self.notice = Some(error),
                }
            } else if !self.initialized {
                match self.store.create_passwordless() {
                    Ok(vault) => {
                        self.vault = Some(vault);
                        self.initialized = true;
                        self.no_master_password = true;
                        self.pending_disable_master = false;
                        self.sync_environment();
                        self.notice = None;
                        self.toasts.update(cx, |host, cx| {
                            host.push(
                                Toast::new("已开启无需主密码")
                                    .description("已创建并自动解锁密码箱")
                                    .kind(ToastKind::Success)
                                    .duration(Some(Duration::from_secs(3))),
                                cx,
                            )
                        });
                    }
                    Err(error) => self.notice = Some(error),
                }
            } else {
                self.pending_disable_master = true;
                self.notice = Some("验证一次当前主密码后将关闭主密码保护。".into());
            }
        } else if self.vault.is_some() {
            self.enabling_master = true;
            self.new_master.update(cx, |entry, cx| entry.set_value("", cx));
            self.new_master_confirm
                .update(cx, |entry, cx| entry.set_value("", cx));
            self.notice = None;
        } else {
            if self.initialized {
                match self.store.set_no_master_password(false) {
                    Ok(()) => {
                        self.no_master_password = false;
                        self.pending_disable_master = false;
                        self.notice = None;
                    }
                    Err(error) => self.notice = Some(error),
                }
            } else {
                self.no_master_password = false;
                self.pending_disable_master = false;
                self.notice = None;
            }
        }
        cx.notify();
    }

    fn sync_environment(&self) {
        let secrets: Vec<glint_platform::vault::VaultEntrySecret> = self
            .vault
            .as_ref()
            .map(Vault::entries)
            .unwrap_or(&[])
            .iter()
            .map(entry_to_secret)
            .collect();
        self.environment.replace(&secrets);
    }

    pub fn new(path: PathBuf, cx: &mut Context<Self>) -> Self {
        let store = VaultStore::new(path);
        let initialized = store.initialized();
        let browser_auto_approve = store.browser_auto_approve().unwrap_or(false);
        let browser_match_website = store.browser_match_website().unwrap_or(true);
        let no_master_password = store.no_master_password().unwrap_or(false);
        let mut initial_vault = None;
        let mut initial_initialized = initialized.as_ref().copied().unwrap_or(false);
        let mut initial_notice = initialized.err();
        let mut pending_disable_master = false;
        if initial_notice.is_none() && no_master_password {
            let result = if initial_initialized {
                store.unlock_passwordless()
            } else {
                store.create_passwordless()
            };
            match result {
                Ok(vault) => {
                    initial_vault = Some(vault);
                    initial_initialized = true;
                }
                Err(error) => {
                    pending_disable_master = initial_initialized;
                    initial_notice = Some(error);
                }
            }
        }
        let master = cx.new(|cx| TextEntry::new(cx, "主密码", "").masked(true));
        let confirmation = cx.new(|cx| TextEntry::new(cx, "再次输入主密码", "").masked(true));
        let new_master = cx.new(|cx| TextEntry::new(cx, "设置新主密码", "").masked(true));
        let new_master_confirm =
            cx.new(|cx| TextEntry::new(cx, "再次输入新主密码", "").masked(true));
        let search = cx.new(|cx| TextEntry::new(cx, "搜索名称、账号或网站", ""));
        let fields: Vec<_> = [
            "例如：工作邮箱",
            "账号或邮箱",
            "密码",
            "https://example.com",
            "备注",
            "例如：WORK_MAIL（留空不注入）",
        ]
        .into_iter()
        .enumerate()
        .map(|(index, placeholder)| {
            cx.new(|cx| TextEntry::new(cx, placeholder, "").masked(index == 2))
        })
        .collect();
        let mut subscriptions = Vec::new();
        for field in fields.iter().chain([
            &master,
            &confirmation,
            &new_master,
            &new_master_confirm,
            &search,
        ]) {
            subscriptions.push(cx.observe(field, |_, _, cx| cx.notify()));
        }
        subscriptions.push(cx.on_release(|this, cx| {
            this.clear_clipboard(cx);
            this.vault = None;
            this.environment.clear();
            this.bridge = None;
            this.browser_pending = None;
        }));
        subscriptions.push(cx.on_app_quit(|this, cx| {
            this.lock(cx);
            async {}
        }));
        let timer = cx.spawn(async move |weak, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                if weak
                    .update(cx, |this, cx| {
                        this.browser_tick(cx);
                        this.refresh_shared(cx);
                        if this
                            .clipboard
                            .as_ref()
                            .is_some_and(|(_, at)| at.elapsed() >= Duration::from_secs(30))
                        {
                            this.clear_clipboard(cx);
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        });
        let page = Self {
            environment: crate::Environment::default(),
            toasts: cx.new(|_| ToastHost::new()),
            store,
            vault: initial_vault,
            initialized: initial_initialized,
            storage_ok: initial_notice.is_none() || initial_initialized,
            visible: true,
            browser_focus: cx.focus_handle(),
            master,
            confirmation,
            new_master,
            new_master_confirm,
            search,
            fields,
            selected: None,
            editing: false,
            revealed: false,
            deleting: false,
            enabling_master: false,
            pending_disable_master,
            no_master_password,
            notice: initial_notice,
            clipboard: None,
            bridge: None,
            browser_pending: None,
            browser_auto_approve,
            browser_match_website,
            last_refresh: Instant::now(),
            unlock_task: None,
            _timer: timer,
            _subscriptions: subscriptions,
        };
        page.sync_environment();
        page
    }
    pub(super) fn theme(&self, cx: &gpui::App) -> ThemePreset {
        gpui_glint::theme::active_theme(cx)
    }
    /// Call when host navigation changes; navigation preserves this unlock session.
    pub fn set_visible(&mut self, visible: bool, cx: &mut Context<Self>) {
        if self.visible != visible {
            self.visible = visible;
            if !visible {
                self.reply_browser(false, cx);
                self.revealed = false;
                self.fields[2].update(cx, |field, cx| field.set_masked(true, cx));
            } else {
                match self.store.initialized() {
                    Ok(initialized) => self.initialized = initialized,
                    Err(error) => {
                        self.storage_ok = false;
                        self.notice = Some(error);
                    }
                }
                if self.vault.is_some() {
                    self.connect_browser(cx);
                }
                cx.notify();
            }
        }
    }
    fn clear_clipboard(&mut self, cx: &mut App) {
        if let Some((hash, _)) = self.clipboard.take()
            && cx
                .read_from_clipboard()
                .and_then(|item| item.text())
                .is_some_and(|text| <[u8; 32]>::from(Sha256::digest(text.as_bytes())) == hash)
        {
            cx.write_to_clipboard(ClipboardItem::new_string(String::new()));
        }
    }
    pub fn lock(&mut self, cx: &mut Context<Self>) {
        self.environment.clear();
        self.unlock_task = None;
        self.reply_browser(false, cx);
        self.bridge = None;
        self.vault = None;
        self.clear_clipboard(cx);
        self.toasts.update(cx, |host, cx| host.clear(cx));
        self.selected = None;
        self.editing = false;
        self.revealed = false;
        self.deleting = false;
        self.enabling_master = false;
        self.pending_disable_master = false;
        self.notice = None;
        for field in self.fields.iter().chain([
            &self.master,
            &self.confirmation,
            &self.new_master,
            &self.new_master_confirm,
            &self.search,
        ]) {
            field.update(cx, |field, cx| field.set_value("", cx));
        }
        self.fields[2].update(cx, |field, cx| field.set_masked(true, cx));
        cx.notify();
    }
    fn unlock(&mut self, cx: &mut Context<Self>) {
        if self.unlock_task.is_some() || !self.storage_ok {
            return;
        }
        let password = Zeroizing::new(self.master.read(cx).value().to_string());
        let create = !self.initialized;
        let create_passwordless = create && self.no_master_password;
        let disable_after_unlock = self.initialized && self.pending_disable_master;
        if create && !create_passwordless && password.as_str() != self.confirmation.read(cx).value()
        {
            self.notice = Some("两次输入的主密码不一致".into());
            cx.notify();
            return;
        }
        let store = self.store.clone();
        self.master.update(cx, |entry, cx| entry.set_value("", cx));
        self.confirmation
            .update(cx, |entry, cx| entry.set_value("", cx));
        let work = cx.background_executor().spawn(async move {
            if create_passwordless {
                store.create_passwordless()
            } else if create {
                store.create(&password)
            } else {
                store.unlock(&password).and_then(|mut vault| {
                    if disable_after_unlock {
                        vault.disable_master_password()?;
                    }
                    Ok(vault)
                })
            }
        });
        self.unlock_task = Some(cx.spawn(async move |weak, cx| {
            let result = work.await;
            let _ = weak.update(cx, |this, cx| {
                if let Some(task) = this.unlock_task.take() {
                    task.detach();
                }
                match result {
                    Ok(vault) => {
                        this.vault = Some(vault);
                        this.sync_environment();
                        this.notice = None;
                        if create_passwordless || disable_after_unlock {
                            this.no_master_password = true;
                            this.pending_disable_master = false;
                        }
                        match Bridge::start(this.store.path()) {
                            Ok(bridge) => this.bridge = Some(bridge),
                            Err(error) => this.notice = Some(error),
                        }
                        this.initialized = true;
                    }
                    Err(error) => {
                        this.notice = Some(error);
                        if let Ok(exists) = this.store.initialized() {
                            this.initialized = exists;
                        }
                    }
                }
                cx.notify();
            });
        }));
        self.notice = None;
        cx.notify();
    }
    fn draft(&self, cx: &App) -> Entry {
        Entry {
            id: self.selected.clone().unwrap_or_default(),
            title: self.fields[0].read(cx).value().to_string(),
            username: self.fields[1].read(cx).value().to_string(),
            password: self.fields[2].read(cx).value().to_string(),
            website: self.fields[3].read(cx).value().to_string(),
            notes: self.fields[4].read(cx).value().to_string(),
            env_identifier: self.fields[5].read(cx).value().to_string(),
            updated_at: String::new(),
        }
    }
    fn dirty(&self, cx: &App) -> bool {
        if !self.editing {
            return false;
        }
        let draft = self.draft(cx);
        let previous = self.vault.as_ref().and_then(|vault| {
            vault
                .entries()
                .iter()
                .find(|entry| Some(&entry.id) == self.selected.as_ref())
        });
        if let Some(previous) = previous {
            draft.title != previous.title
                || draft.username != previous.username
                || draft.password != previous.password
                || draft.website != previous.website
                || draft.notes != previous.notes
                || draft.env_identifier != previous.env_identifier
        } else {
            !draft.title.is_empty()
                || !draft.username.is_empty()
                || !draft.password.is_empty()
                || !draft.website.is_empty()
                || !draft.notes.is_empty()
                || !draft.env_identifier.is_empty()
        }
    }
    fn select(&mut self, id: Option<String>, discard: bool, cx: &mut Context<Self>) {
        if !discard && self.dirty(cx) {
            self.notice = Some("请先保存或取消当前修改".into());
            cx.notify();
            return;
        }
        let entry = id
            .as_ref()
            .and_then(|id| {
                self.vault
                    .as_ref()?
                    .entries()
                    .iter()
                    .find(|entry| &entry.id == id)
            })
            .cloned()
            .unwrap_or_default();
        for (field, value) in self.fields.iter().zip([
            &entry.title,
            &entry.username,
            &entry.password,
            &entry.website,
            &entry.notes,
            &entry.env_identifier,
        ]) {
            field.update(cx, |field, cx| field.set_value(value.clone(), cx));
        }
        self.selected = id;
        self.editing = true;

        self.revealed = false;
        self.deleting = false;
        self.notice = None;
        self.fields[2].update(cx, |field, cx| field.set_masked(true, cx));
        cx.notify();
    }
    fn save(&mut self, cx: &mut Context<Self>) {
        let draft = self.draft(cx);
        if let Some(vault) = self.vault.as_mut() {
            match vault.upsert(draft) {
                Ok(id) => {
                    self.sync_environment();
                    self.fields[5].update(cx, |field, cx| {
                        field.set_value(field.value().trim().to_ascii_uppercase(), cx);
                    });
                    self.selected = Some(id);
                    self.notice = None;
                    self.toasts.update(cx, |host, cx| {
                        host.push(
                            Toast::new("已保存")
                                .kind(ToastKind::Success)
                                .duration(Some(Duration::from_secs(3))),
                            cx,
                        )
                    });
                }
                Err(error) => self.notice = Some(error),
            }
        }

        cx.notify();
    }
    fn copy_password(&mut self, cx: &mut Context<Self>) {
        let password = Zeroizing::new(self.fields[2].read(cx).value().to_string());
        if !password.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(password.to_string()));
            self.clipboard = Some((Sha256::digest(password.as_bytes()).into(), Instant::now()));
            self.toasts.update(cx, |host, cx| {
                host.push(
                    Toast::new("已复制密码")
                        .description("30 秒后清除剪贴板")
                        .kind(ToastKind::Success)
                        .duration(Some(Duration::from_secs(3))),
                    cx,
                )
            });

            cx.notify();
        }
    }
    fn refresh_shared(&mut self, cx: &mut Context<Self>) {
        if self.last_refresh.elapsed() < Duration::from_secs(2)
            || self.dirty(cx)
            || self.browser_pending.is_some()
        {
            return;
        }
        self.last_refresh = Instant::now();
        let browser_match_website = self.store.browser_match_website().unwrap_or(true);
        if self.browser_match_website != browser_match_website {
            self.browser_match_website = browser_match_website;
            cx.notify();
        }
        let browser_auto_approve = self.store.browser_auto_approve().unwrap_or(false);
        if self.browser_auto_approve != browser_auto_approve {
            self.browser_auto_approve = browser_auto_approve;
            cx.notify();
        }
        let no_master_password = self.store.no_master_password().unwrap_or(false);
        if self.no_master_password != no_master_password {
            self.no_master_password = no_master_password;
            cx.notify();
        }
        let result = self.vault.as_mut().map(Vault::refresh);
        match result {
            Some(Ok(true)) => {
                self.sync_environment();
                let selected = self.selected.clone();
                if selected.as_ref().is_some_and(|id| {
                    self.vault
                        .as_ref()
                        .unwrap()
                        .entries()
                        .iter()
                        .any(|entry| &entry.id == id)
                }) {
                    self.select(selected, true, cx);
                } else if selected.is_some() {
                    self.select(None, true, cx);
                    self.editing = false;
                }

                cx.notify();
            }
            Some(Err(error)) => {
                self.lock(cx);
                if no_master_password {
                    self.unlock_passwordless_now(cx);
                } else {
                    self.notice = Some(error);
                    cx.notify();
                }
            }
            _ => {}
        }
    }
}
