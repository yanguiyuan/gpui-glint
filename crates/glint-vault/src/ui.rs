use crate::browser::{self, Bridge, Pending, Reply};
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
    theme: ThemePreset,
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
impl VaultPage {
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
        self.environment
            .replace(self.vault.as_ref().map(Vault::entries).unwrap_or(&[]));
    }

    pub fn new(path: PathBuf, theme: ThemePreset, cx: &mut Context<Self>) -> Self {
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
        let mut page = Self {
            environment: crate::Environment::default(),
            toasts: cx.new(|_| ToastHost::new().theme(theme)),
            store,
            vault: initial_vault,
            initialized: initial_initialized,
            storage_ok: initial_notice.is_none() || initial_initialized,
            visible: true,
            browser_focus: cx.focus_handle(),
            theme,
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
        page.apply_theme(cx);
        page
    }
    /// Call when host navigation/theme changes; navigation preserves this unlock session.
    pub fn set_host_state(&mut self, visible: bool, theme: ThemePreset, cx: &mut Context<Self>) {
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
        if self.theme != theme {
            self.theme = theme;
            self.apply_theme(cx);
            cx.notify();
        }
    }
    fn apply_theme(&mut self, cx: &mut Context<Self>) {
        self.toasts
            .update(cx, |host, cx| host.set_theme(self.theme, cx));
        for field in self.fields.iter().chain([
            &self.master,
            &self.confirmation,
            &self.new_master,
            &self.new_master_confirm,
            &self.search,
        ]) {
            field.update(cx, |field, cx| field.set_theme(self.theme, cx));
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
    fn connect_browser(&mut self, cx: &mut Context<Self>) {
        if self.vault.is_none() {
            return;
        }
        match Bridge::start(self.store.path()) {
            Ok(bridge) => {
                self.bridge = Some(bridge);
            }
            Err(error) => self.notice = Some(error),
        }
        cx.notify();
    }
    fn browser_tick(&mut self, cx: &mut Context<Self>) {
        if self
            .browser_pending
            .as_ref()
            .is_some_and(|(_, at)| at.elapsed() >= Duration::from_secs(55))
        {
            self.reply_browser(false, cx);
        }
        let requests: Vec<_> = self
            .bridge
            .as_ref()
            .map(|bridge| bridge.pending.try_iter().take(8).collect())
            .unwrap_or_default();
        for pending in requests {
            self.handle_browser_request(pending, cx);
        }
    }
    fn handle_browser_request(&mut self, pending: Pending, cx: &mut Context<Self>) {
        let Some(vault) = self.vault.as_ref() else {
            let _ = pending.respond.send(Reply::error("密码箱已锁定"));
            return;
        };
        let match_website = self.store.browser_match_website().unwrap_or(true);
        if pending.request.op == "list" {
            let offset = pending.request.offset.unwrap_or(0).min(10000);
            let entries: Vec<_> = vault
                .entries()
                .iter()
                .filter(|entry| {
                    !match_website || browser::matches(&entry.website, &pending.request.origin)
                })
                .skip(offset)
                .take(51)
                .collect();
            let next_offset = (entries.len() > 50).then_some(offset + 50);
            let matches: Vec<_> = entries.iter().take(50).map(|entry| serde_json::json!({"id":entry.id,"title":entry.title,"username":entry.username})).collect();
            let _ = pending
                .respond
                .send(Reply(serde_json::json!({"ok":true,"entries":matches,"next_offset":next_offset,"match_website":match_website})));
        } else if self.browser_pending.is_some() {
            let _ = pending.respond.send(Reply::error("请先处理当前填充请求"));
        } else if vault.entries().iter().any(|entry| {
            Some(&entry.id) == pending.request.entry_id.as_ref()
                && (!match_website || browser::matches(&entry.website, &pending.request.origin))
        }) {
            self.browser_pending = Some((pending, Instant::now()));
            // Read the shared preference for every request so disabling it
            // in another host takes effect without relying on the UI cache.
            if self.store.browser_auto_approve().unwrap_or(false) {
                self.reply_browser(true, cx);
                return;
            }
            cx.emit(VaultEvent::BrowserFillRequested);
            cx.activate(true);
            cx.notify();
        } else {
            let _ = pending.respond.send(Reply::error("该条目不属于当前网站"));
        }
    }
    fn set_browser_auto_approve(&mut self, enabled: bool, cx: &mut Context<Self>) {
        match self.store.set_browser_auto_approve(enabled) {
            Ok(()) => self.browser_auto_approve = enabled,
            Err(error) => self.notice = Some(error),
        }
        cx.notify();
    }
    fn browser_settings(&self, cx: &mut Context<Self>) -> gpui::Div {
        let weak = cx.entity().downgrade();
        let match_owner = weak.clone();
        let master_owner = weak.clone();
        div()
            .flex()
            .flex_shrink_0()
            .items_center()
            .gap_3()
            .child(
                Switch::new("无需主密码")
                    .checked(self.no_master_password)
                    .theme(self.theme)
                    .on_change(move |enabled, _, cx| {
                        let _ = master_owner.update(cx, |this, cx| {
                            this.set_no_master_password(enabled, cx);
                        });
                    })
                    .render()
                    .debug_selector(|| "vault-no-master-password".into()),
            )
            .child(
                Switch::new("浏览器操作免二次确认")
                    .checked(self.browser_auto_approve)
                    .theme(self.theme)
                    .on_change(move |enabled, _, cx| {
                        let _ =
                            weak.update(cx, |this, cx| this.set_browser_auto_approve(enabled, cx));
                    })
                    .render()
                    .debug_selector(|| "vault-browser-auto-approve".into()),
            )
            .child(
                Switch::new("按当前网址匹配账号")
                    .checked(self.browser_match_website)
                    .theme(self.theme)
                    .on_change(move |enabled, _, cx| {
                        let _ = match_owner.update(cx, |this, cx| {
                            match this.store.set_browser_match_website(enabled) {
                                Ok(()) => this.browser_match_website = enabled,
                                Err(error) => this.notice = Some(error),
                            }
                            cx.notify();
                        });
                    })
                    .render()
                    .debug_selector(|| "vault-browser-match-website".into()),
            )
    }
    fn reply_browser(&mut self, approved: bool, cx: &mut Context<Self>) {
        let Some((pending, _)) = self.browser_pending.take() else {
            return;
        };
        let reply = if approved {
            let match_website = self.store.browser_match_website().unwrap_or(true);
            match self.vault.as_ref().and_then(|vault| {
                vault.entries().iter().find(|entry| {
                    Some(&entry.id) == pending.request.entry_id.as_ref()
                        && (!match_website
                            || browser::matches(&entry.website, &pending.request.origin))
                })
            }) {
                Some(entry) if pending.request.op == "copy" => {
                    cx.write_to_clipboard(ClipboardItem::new_string(entry.password.clone()));
                    self.clipboard = Some((
                        Sha256::digest(entry.password.as_bytes()).into(),
                        Instant::now(),
                    ));
                    Reply(serde_json::json!({"ok":true,"copied":true}))
                }
                Some(entry) => Reply(
                    serde_json::json!({"ok":true,"origin":pending.request.origin,"username":entry.username,"password":entry.password}),
                ),
                None => Reply::error("密码箱已锁定或条目已改变"),
            }
        } else {
            Reply::error("已取消操作")
        };
        let _ = pending.respond.send(reply);

        cx.notify();
    }
    fn browser_dialog(&self, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        let (pending, _) = self.browser_pending.as_ref()?;
        let copying = pending.request.op == "copy";
        let title = self
            .vault
            .as_ref()?
            .entries()
            .iter()
            .find(|entry| Some(&entry.id) == pending.request.entry_id.as_ref())?
            .title
            .clone();
        let weak = cx.entity().downgrade();
        Some(
            Dialog::new(
                "vault-browser-confirm",
                div()
                    .flex()
                    .flex_col()
                    .gap_4()
                    .child(
                        div()
                            .text_size(px(18.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(if copying {
                                "允许复制密码？"
                            } else {
                                "允许浏览器填充密码？"
                            }),
                    )
                    .child(pending.request.origin.clone())
                    .child(title)
                    .child(
                        div()
                            .text_color(rgb(self.theme.palette().text_muted))
                            .child(if copying {
                                "将所选账号的密码复制到系统剪贴板，随后可手动粘贴。"
                            } else {
                                "仅将所选账号交给这个网站，不会自动提交登录。"
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .gap_3()
                            .child(
                                Button::new(if copying {
                                    "允许本次复制"
                                } else {
                                    "允许本次填充"
                                })
                                .theme(self.theme)
                                .render()
                                .on_click(
                                    cx.listener(|this, _, _, cx| this.reply_browser(true, cx)),
                                ),
                            )
                            .child(
                                Button::new("取消")
                                    .kind(ButtonKind::Gray)
                                    .theme(self.theme)
                                    .render()
                                    .on_click(
                                        cx.listener(|this, _, _, cx| this.reply_browser(false, cx)),
                                    ),
                            ),
                    ),
            )
            .theme(self.theme)
            .on_close(move |_, _, cx| {
                let _ = weak.update(cx, |this, cx| this.reply_browser(false, cx));
            })
            .render(),
        )
    }

    fn enable_master_dialog(&self, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        if !self.enabling_master {
            return None;
        }
        let weak = cx.entity().downgrade();
        Some(
            Dialog::new(
                "vault-enable-master-dialog",
                div()
                    .flex()
                    .flex_col()
                    .gap_4()
                    .child(
                        div()
                            .text_size(px(18.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("开启主密码保护"),
                    )
                    .child(
                        div()
                            .text_color(rgb(self.theme.palette().text_muted))
                            .child("开启后下次启动应用需输入主密码解锁。请妥善保管主密码，遗忘后无法恢复。"),
                    )
                    .child(
                        InputField::new("")
                            .label("新主密码 · 至少 12 个字符")
                            .control(self.new_master.clone())
                            .theme(self.theme)
                            .render()
                            .w_full(),
                    )
                    .child(
                        InputField::new("")
                            .label("确认新主密码")
                            .control(self.new_master_confirm.clone())
                            .theme(self.theme)
                            .render()
                            .w_full(),
                    )
                    .when_some(self.notice.clone(), |dialog, notice| {
                        dialog.child(
                            div()
                                .text_color(rgb(self.theme.color(0xd9342b)))
                                .child(notice),
                        )
                    })
                    .child(
                        div()
                            .flex()
                            .gap_3()
                            .child(
                                Button::new("确认开启")
                                    .theme(self.theme)
                                    .render()
                                    .debug_selector(|| "vault-confirm-enable-master".into())
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        let pwd = Zeroizing::new(
                                            this.new_master.read(cx).value().to_string(),
                                        );
                                        if pwd.as_str()
                                            != this.new_master_confirm.read(cx).value()
                                        {
                                            this.notice = Some("两次输入的主密码不一致".into());
                                            cx.notify();
                                            return;
                                        }
                                        if let Some(vault) = this.vault.as_mut() {
                                            match vault.enable_master_password(&pwd) {
                                                Ok(()) => {
                                                    this.no_master_password = false;
                                                    this.enabling_master = false;
                                                    this.notice = None;
                                                    this.new_master.update(cx, |e, cx| {
                                                        e.set_value("", cx)
                                                    });
                                                    this.new_master_confirm.update(cx, |e, cx| {
                                                        e.set_value("", cx)
                                                    });
                                                    this.toasts.update(cx, |host, cx| {
                                                        host.push(
                                                            Toast::new("已开启主密码保护")
                                                                .kind(ToastKind::Success)
                                                                .duration(Some(
                                                                    Duration::from_secs(3),
                                                                )),
                                                            cx,
                                                        )
                                                    });
                                                }
                                                Err(error) => this.notice = Some(error),
                                            }
                                        }
                                        cx.notify();
                                    })),
                            )
                            .child(
                                Button::new("取消")
                                    .kind(ButtonKind::Gray)
                                    .theme(self.theme)
                                    .render()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.enabling_master = false;
                                        this.notice = None;
                                        this.new_master
                                            .update(cx, |e, cx| e.set_value("", cx));
                                        this.new_master_confirm
                                            .update(cx, |e, cx| e.set_value("", cx));
                                        cx.notify();
                                    })),
                            ),
                    ),
            )
            .theme(self.theme)
            .on_close(move |_, _, cx| {
                let _ = weak.update(cx, |this, cx| {
                    this.enabling_master = false;
                    this.notice = None;
                    cx.notify();
                });
            })
            .render(),
        )
    }

    fn field(&self, index: usize, label: &str) -> gpui::Div {
        InputField::new("")
            .label(SharedString::from(label.to_owned()))
            .control(self.fields[index].clone())
            .theme(self.theme)
            .render()
            .w_full()
    }
    fn locked_page(&self, cx: &mut Context<Self>) -> gpui::Div {
        let p = self.theme.palette();
        let busy = self.unlock_task.is_some();
        let passwordless_create = !self.initialized && self.no_master_password;
        let weak = cx.entity().downgrade();
        div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .p_6()
            .child(
                div()
                    .w_full()
                    .max_w(px(390.))
                    .flex()
                    .flex_col()
                    .gap_4()
                    .child(Icon::Key.render(32.).text_color(rgb(p.accent)))
                    .child(
                        div()
                            .text_size(px(25.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(if self.initialized {
                                "解锁密码箱"
                            } else {
                                "创建你的密码箱"
                            }),
                    )
                    .child(
                        div()
                            .text_color(rgb(p.text_muted))
                            .child(if passwordless_create {
                                "无需设置主密码，直接创建并在打开应用时自动解锁。"
                            } else if self.initialized && self.pending_disable_master {
                                "验证一次当前主密码以关闭主密码保护，之后打开将自动解锁。"
                            } else if self.initialized {
                                "输入主密码，查看保存在本机的账号。"
                            } else {
                                "请妥善保管主密码，遗忘后无法恢复。"
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .py_1()
                            .child(
                                Switch::new("无需主密码")
                                    .checked(
                                        self.no_master_password || self.pending_disable_master,
                                    )
                                    .theme(self.theme)
                                    .on_change(move |enabled, _, cx| {
                                        let _ = weak.update(cx, |this, cx| {
                                            if this.initialized {
                                                this.pending_disable_master = enabled;
                                                if !enabled && this.no_master_password {
                                                    let _ = this.store.set_no_master_password(false);
                                                    this.no_master_password = false;
                                                }
                                                this.notice = enabled.then(|| {
                                                    "验证一次当前主密码后将关闭主密码保护。"
                                                        .into()
                                                });
                                            } else {
                                                this.no_master_password = enabled;
                                                this.notice = None;
                                            }
                                            cx.notify();
                                        });
                                    })
                                    .render()
                                    .debug_selector(|| "vault-no-master-password-locked".into()),
                            ),
                    )
                    .when(!passwordless_create, |page| {
                        page.child(
                            InputField::new("")
                                .label(if self.initialized {
                                    "主密码"
                                } else {
                                    "主密码 · 至少 12 个字符"
                                })
                                .control(self.master.clone())
                                .theme(self.theme)
                                .render()
                                .w_full(),
                        )
                        .when(!self.initialized, |page| {
                            page.child(
                                InputField::new("")
                                    .label("确认主密码")
                                    .control(self.confirmation.clone())
                                    .theme(self.theme)
                                    .render()
                                    .w_full(),
                            )
                        })
                    })
                    .when_some(self.notice.clone(), |page, notice| {
                        page.child(div().text_color(rgb(p.text_muted)).child(notice))
                    })
                    .child(
                        Button::new(if busy {
                            "正在解锁…"
                        } else if passwordless_create {
                            "创建并进入密码箱"
                        } else if self.initialized && self.pending_disable_master {
                            "解锁并关闭主密码"
                        } else if self.initialized {
                            "解锁"
                        } else {
                            "创建密码箱"
                        })
                        .theme(self.theme)
                        .when(busy || !self.storage_ok, |button| button.disabled())
                        .render()
                        .debug_selector(|| "vault-unlock".into())
                        .on_click(cx.listener(|this, _, _, cx| this.unlock(cx))),
                    ),
            )
    }
}
impl Render for VaultPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.browser_pending.is_some() && !self.browser_focus.is_focused(window) {
            window.focus(&self.browser_focus, cx);
        }
        let p = self.theme.palette();
        let content = match self.vault.as_ref() {
            None => self.locked_page(cx),
            Some(vault) => {
                let query = self.search.read(cx).value().to_lowercase();
                let entries: Vec<_> = vault
                    .entries()
                    .iter()
                    .filter(|entry| {
                        query.is_empty()
                            || entry.title.to_lowercase().contains(&query)
                            || entry.username.to_lowercase().contains(&query)
                            || entry.website.to_lowercase().contains(&query)
                    })
                    .map(|entry| {
                        (
                            entry.id.clone(),
                            entry.title.clone(),
                            entry.username.clone(),
                        )
                    })
                    .collect();
                let mut list = div()
                    .id("vault-entries")
                    .w(px(250.))
                    .flex_shrink_0()
                    .h_full()
                    .overflow_y_scroll()
                    .border_r_1()
                    .border_color(rgb(p.border))
                    .p_3()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(rgb(p.text_muted))
                            .child(format!("全部条目 · {}", entries.len())),
                    )
                    .child(
                        SearchInput::new("搜索密码箱")
                            .control(self.search.clone())
                            .width(224.)
                            .theme(self.theme)
                            .render(),
                    );
                for (id, title, username) in entries {
                    let active = self.selected.as_ref() == Some(&id);
                    let selected = id.clone();
                    list = list.child(
                        div()
                            .id(SharedString::from(format!("vault-entry:{id}")))
                            .p_3()
                            .rounded(px(8.))
                            .cursor_pointer()
                            .when(active, |row| row.bg(rgb(p.accent_tint)))
                            .hover(|style| style.bg(rgb(p.surface_subtle)))
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(div().font_weight(FontWeight::MEDIUM).child(title))
                            .child(
                                div()
                                    .text_size(px(11.))
                                    .text_color(rgb(p.text_muted))
                                    .child(username),
                            )
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.select(Some(selected.clone()), false, cx)
                            })),
                    );
                }
                let details = if !self.editing {
                    div()
                        .id("vault-empty")
                        .size_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap_3()
                                .items_center()
                                .child(Icon::Key.render(28.).text_color(rgb(p.text_muted)))
                                .child("选择一个条目，或添加第一个密码")
                                .child(
                                    Button::new("添加密码")
                                        .theme(self.theme)
                                        .render()
                                        .debug_selector(|| "vault-add-empty".into())
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.select(None, false, cx)
                                        })),
                                ),
                        )
                        .into_any_element()
                } else {
                    let weak = cx.entity().downgrade();
                    let delete_confirmation = div()
                        .flex()
                        .flex_col()
                        .gap_3()
                        .child("确定删除这个密码条目？")
                        .child(
                            Button::new("删除条目")
                                .kind(ButtonKind::Danger)
                                .theme(self.theme)
                                .render()
                                .on_click(cx.listener(|this, _, _, cx| {
                                    if let (Some(vault), Some(id)) =
                                        (this.vault.as_mut(), this.selected.clone())
                                    {
                                        match vault.delete(&id) {
                                            Ok(()) => {
                                                this.sync_environment();
                                                this.select(None, true, cx);
                                                this.editing = false;
                                            }
                                            Err(error) => this.notice = Some(error),
                                        }
                                    }
                                    this.deleting = false;
                                    cx.notify();
                                })),
                        );
                    div()
                    .id("vault-details")
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .overflow_y_scroll()
                    .p_6()
                    .child(
                        div()
                            .w_full()
                            .max_w(px(650.))
                            .mx_auto()
                            .flex()
                            .flex_col()
                            .gap_4()
                            .child(
                                div()
                                    .text_size(px(20.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(if self.selected.is_some() {
                                        "账号详情"
                                    } else {
                                        "添加密码"
                                    }),
                            )
                            .child(self.field(0, "名称"))
                            .child(self.field(1, "账号"))
                            .child(self.field(2, "密码"))
                            .child(
                                div()
                                    .flex()
                                    .flex_wrap()
                                    .gap_2()
                                    .child(
                                        Button::new(if self.revealed {
                                            "隐藏密码"
                                        } else {
                                            "显示密码"
                                        })
                                        .kind(ButtonKind::Gray)
                                        .size(ButtonSize::Small)
                                        .theme(self.theme)
                                        .render()
                                        .on_click(
                                            cx.listener(|this, _, _, cx| {
                                                this.revealed = !this.revealed;
                                                this.fields[2].update(cx, |field, cx| {
                                                    field.set_masked(!this.revealed, cx)
                                                });
                                                cx.notify();
                                            }),
                                        ),
                                    )
                                    .child(
                                        Button::new("复制密码")
                                            .kind(ButtonKind::Gray)
                                            .size(ButtonSize::Small)
                                            .theme(self.theme)
                                            .render()
                                            .on_click(
                                                cx.listener(|this, _, _, cx| {
                                                    this.copy_password(cx)
                                                }),
                                            ),
                                    )
                                    .child(
                                        Button::new("生成密码 · 24 位")
                                            .kind(ButtonKind::Plain)
                                            .size(ButtonSize::Small)
                                            .theme(self.theme)
                                            .render()
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                match generate_password(24) {
                                                    Ok(password) => {
                                                        this.fields[2].update(cx, |field, cx| {
                                                            field.set_value(
                                                                password.as_str().to_owned(),
                                                                cx,
                                                            )
                                                        })
                                                    }
                                                    Err(error) => this.notice = Some(error),
                                                }
                                                cx.notify();
                                            })),
                                    ),
                            )
                            .child(self.field(3, "网站"))
                            .child(self.field(5, "环境变量标识（可选，自动转大写）"))
                            .child(div().text_size(px(12.)).child("解锁后注入新启动的本地 Agent 终端 / 命令：GLINT_标识_PWD。修改或锁定后，已启动的进程需重启。"))
                            .child(self.field(4, "备注"))
                            .child(
                                div()
                                    .flex()
                                    .flex_wrap()
                                    .gap_3()
                                    .child(
                                        Button::new("保存条目")
                                            .theme(self.theme)
                                            .render()
                                            .debug_selector(|| "vault-save".into())
                                            .on_click(cx.listener(|this, _, _, cx| this.save(cx))),
                                    )
                                    .child(
                                        Button::new("取消修改")
                                            .kind(ButtonKind::Gray)
                                            .theme(self.theme)
                                            .render()
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.select(this.selected.clone(), true, cx)
                                            })),
                                    )
                                    .when(self.selected.is_some(), |row| {
                                        row.child(
                                            Popover::new(
                                                "vault-delete",
                                                Button::new("删除")
                                                    .kind(ButtonKind::Plain)
                                                    .theme(self.theme)
                                                    .render(),
                                                delete_confirmation,
                                            )
                                            .open(self.deleting)
                                            .theme(self.theme)
                                            .on_open_change(move |open, _, cx| {
                                                let _ = weak.update(cx, |this, cx| {
                                                    this.deleting = open;
                                                    cx.notify();
                                                });
                                            }),
                                        )
                                    }),
                            ),
                    )
                    .into_any_element()
                };
                div()
                    .size_full()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .id("vault-toolbar")
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap_3()
                            .p_4()
                            .border_b_1()
                            .border_color(rgb(p.border))
                            .child(Icon::Key.render(20.).text_color(rgb(p.accent)))
                            .child(div().font_weight(FontWeight::SEMIBOLD).child("密码箱"))
                            .child(
                                div()
                                    .text_size(px(11.))
                                    .text_color(rgb(p.text_muted))
                                    .child("本机加密 · 本次运行已解锁"),
                            )
                            .child(div().flex_1())
                            .child(self.browser_settings(cx))
                            .child(
                                Button::new("添加密码")
                                    .kind(ButtonKind::Gray)
                                    .theme(self.theme)
                                    .render()
                                    .debug_selector(|| "vault-add-toolbar".into())
                                    .on_click(
                                        cx.listener(|this, _, _, cx| this.select(None, false, cx)),
                                    ),
                            )
                            .child(
                                IconButton::new(Icon::Refresh, "让浏览器连接这个窗口")
                                    .theme(self.theme)
                                    .render()
                                    .on_click(
                                        cx.listener(|this, _, _, cx| this.connect_browser(cx)),
                                    ),
                            )
                            .child(
                                IconButton::new(Icon::Shield, "立即锁定")
                                    .theme(self.theme)
                                    .render()
                                    .on_click(cx.listener(|this, _, _, cx| this.lock(cx))),
                            ),
                    )
                    .when_some(self.notice.clone(), |page, notice| {
                        page.child(div().px_4().py_2().bg(rgb(p.surface_subtle)).child(notice))
                    })
                    .child(
                        div()
                            .flex()
                            .flex_1()
                            .min_h_0()
                            .child(list)
                            .child(div().flex_1().min_w_0().child(details)),
                    )
            }
        };
        div()
            .relative()
            .track_focus(&self.browser_focus)
            .size_full()
            .bg(rgb(p.panel))
            .text_color(rgb(p.text))
            .text_size(px(13.))
            .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, _, cx| {
                if this.browser_pending.is_some() && event.keystroke.key == "escape" {
                    this.reply_browser(false, cx);
                    cx.stop_propagation();
                }
            }))
            .child(content)
            .child(self.toasts.clone())
            .children(self.browser_dialog(cx))
            .children(self.enable_master_dialog(cx))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[gpui::test]
    fn environment_tracks_saved_edits_and_lock(cx: &mut gpui::TestAppContext) {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("vault.sqlite3");
        let store = VaultStore::new(path.clone());
        let vault = store.create("a safe test master password").unwrap();
        let (page, window) =
            cx.add_window_view(|_, cx| VaultPage::new(path, ThemePreset::Moonstone, cx));
        page.update(window, |this, cx| {
            this.vault = Some(vault);
            let environment = this.environment();
            this.select(None, true, cx);
            for (index, value) in [(0, "Work"), (2, "first-secret"), (5, " work_mail ")] {
                this.fields[index].update(cx, |field, cx| field.set_value(value, cx));
            }
            assert!(this.dirty(cx));
            assert!(environment.snapshot().is_empty());
            this.save(cx);
            assert!(!this.dirty(cx));
            assert_eq!(environment.snapshot()[0].0, "GLINT_WORK_MAIL_PWD");
            assert_eq!(environment.snapshot()[0].1, "first-secret");
            this.fields[2].update(cx, |field, cx| field.set_value("updated-secret", cx));
            this.save(cx);
            assert_eq!(environment.snapshot()[0].1, "updated-secret");
            this.fields[5].update(cx, |field, cx| field.set_value("", cx));
            this.save(cx);
            assert!(environment.snapshot().is_empty());
            this.fields[5].update(cx, |field, cx| field.set_value("WORK", cx));
            this.save(cx);
            assert!(!environment.snapshot().is_empty());
            this.lock(cx);
            assert!(environment.snapshot().is_empty());
        });
    }

    #[gpui::test]
    fn browser_lists_all_entries_by_default_and_matching_is_optional(
        cx: &mut gpui::TestAppContext,
    ) {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("vault.sqlite3");
        let store = VaultStore::new(path.clone());
        let mut vault = store.create("a safe test master password").unwrap();
        assert!(!store.browser_match_website().unwrap());
        let mut first = String::new();
        for index in 0..52 {
            let mut entry = Entry::default();
            entry.title = format!("Entry {index}");
            entry.website = "https://example.com/login".into();
            entry.password = "test-password".into();
            let id = vault.upsert(entry).unwrap();
            if index == 0 {
                first = id;
            }
        }
        store.set_browser_auto_approve(true).unwrap();
        let (page, window) =
            cx.add_window_view(|_, cx| VaultPage::new(path.clone(), ThemePreset::Moonstone, cx));
        page.update(window, |this, cx| {
            this.vault = Some(vault);
            let request = |op: &str, offset: Option<usize>| {
                let (respond, response) = std::sync::mpsc::sync_channel(1);
                (
                    Pending {
                        request: browser::Request {
                            op: op.into(),
                            origin: "https://other.test".into(),
                            entry_id: Some(first.clone()),
                            offset,
                        },
                        respond,
                    },
                    response,
                )
            };
            for (offset, count) in [(None, 50), (Some(50), 2)] {
                let (pending, response) = request("list", offset);
                this.handle_browser_request(pending, cx);
                let reply = response.try_recv().unwrap();
                assert_eq!(reply.0["entries"].as_array().unwrap().len(), count);
                assert_eq!(reply.0["match_website"], false);
                if offset.is_none() {
                    assert_eq!(reply.0["next_offset"], 50);
                } else {
                    assert!(reply.0["next_offset"].is_null());
                }
                assert!(!reply.0.to_string().contains("test-password"));
            }
            for op in ["fill", "copy"] {
                let (pending, response) = request(op, None);
                this.handle_browser_request(pending, cx);
                assert_eq!(response.try_recv().unwrap().0["ok"], true);
            }
            cx.notify();
        });
        let toggle = window.debug_bounds("vault-browser-match-website").unwrap();
        window.simulate_click(toggle.center(), gpui::Modifiers::default());
        assert!(VaultStore::new(path).browser_match_website().unwrap());
        page.update(window, |this, cx| {
            for op in ["list", "fill", "copy"] {
                let (respond, response) = std::sync::mpsc::sync_channel(1);
                this.handle_browser_request(
                    Pending {
                        request: browser::Request {
                            op: op.into(),
                            origin: "https://other.test".into(),
                            entry_id: Some(first.clone()),
                            offset: None,
                        },
                        respond,
                    },
                    cx,
                );
                let reply = response.try_recv().unwrap();
                if op == "list" {
                    assert!(reply.0["entries"].as_array().unwrap().is_empty());
                } else {
                    assert_eq!(reply.0["ok"], false);
                }
            }
        });
    }
    #[gpui::test]
    fn browser_auto_approval_is_persistent_and_respects_lock_origin_and_opt_out(
        cx: &mut gpui::TestAppContext,
    ) {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("vault.sqlite3");
        let store = VaultStore::new(path.clone());
        let mut vault = store.create("a safe test master password").unwrap();
        store.set_browser_match_website(true).unwrap();
        let mut entry = Entry::default();
        entry.title = "Example".into();
        entry.website = "https://example.com/login".into();
        entry.username = "test-user".into();
        entry.password = "test-password".into();
        let id = vault.upsert(entry).unwrap();
        let (page, window) =
            cx.add_window_view(|_, cx| VaultPage::new(path.clone(), ThemePreset::Moonstone, cx));
        page.update(window, |this, cx| {
            this.vault = Some(vault);
            cx.notify();
        });
        assert!(!store.browser_auto_approve().unwrap());
        let toggle = window.debug_bounds("vault-browser-auto-approve").unwrap();
        window.simulate_click(toggle.center(), gpui::Modifiers::default());
        assert!(VaultStore::new(path).browser_auto_approve().unwrap());
        page.update(window, |this, cx| {
            let request = |op: &str, origin: &str| {
                let (respond, response) = std::sync::mpsc::sync_channel(1);
                (
                    Pending {
                        request: browser::Request {
                            op: op.into(),
                            origin: origin.into(),
                            entry_id: Some(id.clone()),
                            offset: None,
                        },
                        respond,
                    },
                    response,
                )
            };
            for op in ["fill", "copy"] {
                let (pending, response) = request(op, "https://example.com");
                this.handle_browser_request(pending, cx);
                let reply = response.try_recv().unwrap();
                assert_eq!(reply.0["ok"], true);
                assert!(this.browser_pending.is_none());
                if op == "fill" {
                    assert_eq!(reply.0["password"], "test-password");
                } else {
                    assert_eq!(reply.0["copied"], true);
                    assert!(reply.0.get("password").is_none());
                    assert_eq!(
                        cx.read_from_clipboard().unwrap().text().unwrap(),
                        "test-password"
                    );
                }
                let (pending, response) = request(op, "https://other.test");
                this.handle_browser_request(pending, cx);
                assert_eq!(response.try_recv().unwrap().0["ok"], false);
            }
            // Another host disables the preference while this view still shows it on.
            assert!(this.browser_auto_approve);
            store.set_browser_auto_approve(false).unwrap();
            for op in ["fill", "copy"] {
                let (pending, response) = request(op, "https://example.com");
                this.handle_browser_request(pending, cx);
                assert!(response.try_recv().is_err());
                assert!(this.browser_pending.is_some());
                this.reply_browser(false, cx);
                assert_eq!(response.try_recv().unwrap().0["ok"], false);
            }
            this.set_browser_auto_approve(true, cx);
            this.lock(cx);
            for op in ["fill", "copy"] {
                let (pending, response) = request(op, "https://example.com");
                this.handle_browser_request(pending, cx);
                assert_eq!(response.try_recv().unwrap().0["ok"], false);
                assert!(this.browser_pending.is_none());
            }
        });
    }
    #[gpui::test]
    fn navigation_retains_unlock_explicit_lock_clears_secrets_and_browser_requires_approval(
        cx: &mut gpui::TestAppContext,
    ) {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("vault.sqlite3");
        let store = VaultStore::new(path.clone());
        let mut vault = store.create("a safe test master password").unwrap();
        store.set_browser_match_website(true).unwrap();
        let mut entry = Entry::default();
        entry.title = "Example".into();
        entry.username = "alice".into();
        entry.password = "test-password".into();
        entry.website = "https://example.com/login".into();
        let id = vault.upsert(entry).unwrap();
        let (page, window) =
            cx.add_window_view(|_, cx| VaultPage::new(path, ThemePreset::Moonstone, cx));
        page.update(window, |this, cx| {
            this.vault = Some(vault);
            cx.notify();
        });
        let add = window.debug_bounds("vault-add-empty").unwrap();
        window.simulate_click(add.center(), gpui::Modifiers::default());
        page.read_with(window, |this, _| {
            assert!(this.editing, "empty state add must open the form")
        });
        assert!(window.debug_bounds("vault-save").is_some());
        page.update(window, |this, cx| {
            this.editing = false;
            cx.notify();
        });
        let add = window.debug_bounds("vault-add-toolbar").unwrap();
        window.simulate_click(add.center(), gpui::Modifiers::default());
        page.read_with(window, |this, _| {
            assert!(this.editing, "toolbar add must open the form")
        });
        page.update(window, |this, cx| {
            this.select(Some(id.clone()), true, cx);
            this.save(cx);
            assert!(
                this.notice.is_none(),
                "successful save must not add an inline banner"
            );
            assert!(this.toasts.read(cx).toasts().any(
                |toast| toast.message.as_ref() == "已保存" && toast.kind == ToastKind::Success
            ));
            let (respond, response) = std::sync::mpsc::sync_channel(1);
            this.browser_pending = Some((
                Pending {
                    request: browser::Request {
                        op: "fill".into(),
                        origin: "https://example.com".into(),
                        entry_id: Some(id.clone()),
                        offset: None,
                    },
                    respond,
                },
                Instant::now(),
            ));
            this.reply_browser(false, cx);
            assert_eq!(response.recv().unwrap().0["ok"], false);
            let (respond, response) = std::sync::mpsc::sync_channel(1);
            this.browser_pending = Some((
                Pending {
                    request: browser::Request {
                        op: "fill".into(),
                        origin: "https://example.com".into(),
                        entry_id: Some(id.clone()),
                        offset: None,
                    },
                    respond,
                },
                Instant::now(),
            ));
            assert!(response.try_recv().is_err());
            this.reply_browser(true, cx);
            let reply = response.recv().unwrap();
            assert_eq!(reply.0["password"], "test-password");
            // Browser copy is approved locally, and only returns a status to
            // the extension. It uses the existing clipboard expiry/lock cleanup.
            cx.write_to_clipboard(ClipboardItem::new_string("unchanged".into()));
            for approved in [false, true] {
                let (respond, response) = std::sync::mpsc::sync_channel(1);
                this.browser_pending = Some((
                    Pending {
                        request: browser::Request {
                            op: "copy".into(),
                            origin: "https://example.com".into(),
                            entry_id: Some(id.clone()),
                            offset: None,
                        },
                        respond,
                    },
                    Instant::now(),
                ));
                assert!(response.try_recv().is_err());
                this.reply_browser(approved, cx);
                let reply = response.recv().unwrap();
                assert_eq!(reply.0["ok"], approved);
                assert!(reply.0.get("password").is_none());
                assert_eq!(
                    cx.read_from_clipboard().unwrap().text().unwrap(),
                    if approved {
                        "test-password"
                    } else {
                        "unchanged"
                    }
                );
                if approved {
                    assert_eq!(reply.0["copied"], true);
                    assert!(this.clipboard.is_some());
                }
            }
            let (respond, response) = std::sync::mpsc::sync_channel(1);
            this.browser_pending = Some((
                Pending {
                    request: browser::Request {
                        op: "fill".into(),
                        origin: "https://example.com.evil.test".into(),
                        entry_id: Some(id),
                        offset: None,
                    },
                    respond,
                },
                Instant::now(),
            ));
            this.reply_browser(true, cx);
            assert_eq!(response.recv().unwrap().0["ok"], false);
            this.copy_password(cx);
            assert_eq!(
                cx.read_from_clipboard().unwrap().text().unwrap(),
                "test-password"
            );
            this.set_host_state(false, ThemePreset::Moonstone, cx);
            assert!(
                this.vault.is_some(),
                "navigation must preserve the unlock session"
            );
            assert_eq!(this.fields[2].read(cx).value(), "test-password");
            this.set_host_state(true, ThemePreset::Moonstone, cx);
            assert!(this.vault.is_some());
            assert_eq!(this.fields[2].read(cx).value(), "test-password");
            this.lock(cx);
            assert!(this.vault.is_none());
            assert!(this.bridge.is_none());
            assert!(this.selected.is_none());
            for field in &this.fields {
                assert!(field.read(cx).value().is_empty());
            }
            assert_eq!(
                cx.read_from_clipboard()
                    .and_then(|item| item.text())
                    .unwrap_or_default(),
                ""
            );
        });
    }

    #[gpui::test]
    fn passwordless_vault_auto_unlocks_on_startup_and_toggles_master_password(
        cx: &mut gpui::TestAppContext,
    ) {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("vault.sqlite3");
        let store = VaultStore::new(path.clone());
        let mut vault = store.create("a safe test master password").unwrap();
        let mut item = Entry::default();
        item.title = "Prod API".into();
        item.password = "prod-secret".into();
        item.env_identifier = "PROD_API".into();
        vault.upsert(item).unwrap();
        drop(vault);

        let (page, window) =
            cx.add_window_view(|_, cx| VaultPage::new(path.clone(), ThemePreset::Moonstone, cx));
        page.update(window, |this, cx| {
            assert!(!this.is_unlocked());
            assert!(!this.no_master_password_enabled());
            // Request disabling master password while locked -> requires verifying current password once.
            this.set_no_master_password(true, cx);
            assert!(this.pending_disable_master);
            this.master
                .update(cx, |e, cx| e.set_value("a safe test master password", cx));
            this.unlock(cx);
        });
        window.run_until_parked();
        page.update(window, |this, _| {
            assert!(this.is_unlocked());
            assert!(this.no_master_password_enabled());
            assert_eq!(this.environment().snapshot()[0].0, "GLINT_PROD_API_PWD");
            assert_eq!(this.environment().snapshot()[0].1, "prod-secret");
        });

        // Reopening a new VaultPage automatically unlocks without prompting for a master password.
        let (reopened, reopened_window) =
            cx.add_window_view(|_, cx| VaultPage::new(path, ThemePreset::Moonstone, cx));
        reopened.update(reopened_window, |this, cx| {
            assert!(this.is_unlocked());
            assert!(this.no_master_password_enabled());
            assert_eq!(this.environment().snapshot()[0].1, "prod-secret");

            // Turning off no_master_password opens the set-master-password dialog.
            this.set_no_master_password(false, cx);
            assert!(this.enabling_master);
        });
    }
}
