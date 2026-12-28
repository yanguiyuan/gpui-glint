use super::*;
use gpui::EventEmitter;
use std::path::PathBuf;

pub(crate) enum UpdateEvent {
    SourceChanged(Option<updater::UpdateSource>),
    SequenceUpdated(u64),
    RequestDownload(updater::Update),
    RequestInstall,
}

pub(crate) enum UpdateState {
    Idle,
    Checking,
    Current,
    Available(updater::Update),
    Downloading {
        received: u64,
        total: u64,
    },
    Ready {
        update: updater::Update,
        installer: PathBuf,
    },
    Failed(String),
}

impl UpdateState {
    pub(crate) fn busy(&self) -> bool {
        matches!(self, Self::Checking | Self::Downloading { .. })
    }
}

pub(crate) struct UpdatePanel {
    theme: ThemePreset,
    hosted: bool,
    source: Option<updater::UpdateSource>,
    pub(super) state: UpdateState,
    pub(super) task: Option<Task<()>>,
    pub(super) show_details: bool,
    pub(super) error: Option<String>,
    pub(super) source_url: Entity<TextEntry>,
    pub(super) source_key: Entity<TextEntry>,
    pub(super) show_source_settings: bool,
}

impl EventEmitter<UpdateEvent> for UpdatePanel {}

impl Render for UpdatePanel {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.render_button(cx)
    }
}

fn entry(value: &str, placeholder: &str, cx: &mut Context<UpdatePanel>) -> Entity<TextEntry> {
    cx.new(|cx| TextEntry::new(cx, placeholder.to_owned(), value.to_owned()).font_size(12.))
}

impl UpdatePanel {
    pub(crate) fn new(
        source: Option<&updater::UpdateSource>,
        theme: ThemePreset,
        cx: &mut Context<Self>,
    ) -> Self {
        let source_url = entry(
            source.map(|s| s.url.as_str()).unwrap_or(""),
            "留空使用默认 GitHub 源",
            cx,
        );
        source_url.update(cx, |e, cx| e.set_theme(theme, cx));
        let source_key = entry(
            source.map(|s| s.public_key.as_str()).unwrap_or(""),
            "分发服务的可信公钥",
            cx,
        );
        source_key.update(cx, |e, cx| e.set_theme(theme, cx));
        Self {
            theme,
            hosted: false,
            source: source.cloned(),
            state: UpdateState::Idle,
            task: None,
            show_details: false,
            error: None,
            source_url,
            source_key,
            show_source_settings: false,
        }
    }

    pub(crate) fn set_theme(&mut self, theme: ThemePreset, cx: &mut Context<Self>) {
        self.theme = theme;
        self.source_url.update(cx, |e, cx| e.set_theme(theme, cx));
        self.source_key.update(cx, |e, cx| e.set_theme(theme, cx));
        cx.notify();
    }

    pub(crate) fn set_hosted(&mut self, hosted: bool, cx: &mut Context<Self>) {
        self.hosted = hosted;
        cx.notify();
    }

    pub(crate) fn set_error(&mut self, error: Option<String>, cx: &mut Context<Self>) {
        self.error = error;
        cx.notify();
    }

    pub(crate) fn reset_for_restore(
        &mut self,
        source: Option<updater::UpdateSource>,
        cx: &mut Context<Self>,
    ) {
        self.state = UpdateState::Idle;
        self.error = None;
        let url = source.as_ref().map(|s| s.url.clone()).unwrap_or_default();
        let key = source
            .as_ref()
            .map(|s| s.public_key.clone())
            .unwrap_or_default();
        self.source = source;
        self.source_url.update(cx, |e, cx| e.set_value(url, cx));
        self.source_key.update(cx, |e, cx| e.set_value(key, cx));
        cx.notify();
    }

    pub(crate) fn revert_source(
        &mut self,
        previous: Option<updater::UpdateSource>,
        error: String,
        cx: &mut Context<Self>,
    ) {
        self.source = previous;
        self.error = Some(error);
        cx.notify();
    }

    pub(crate) fn apply_startup_report(
        &mut self,
        report: updater::UpdateReport,
        cx: &mut Context<Self>,
    ) {
        self.show_details = true;
        self.state = if report.success && report.version == updater::VERSION {
            UpdateState::Current
        } else {
            UpdateState::Failed(if report.success {
                "安装后版本与目标版本不符".into()
            } else {
                report.message
            })
        };
        cx.notify();
    }

    pub(crate) fn dismiss_details(&mut self, cx: &mut Context<Self>) -> bool {
        if self.show_details {
            self.show_details = false;
            cx.notify();
            true
        } else {
            false
        }
    }

    pub(crate) fn is_busy_or_ready(&self) -> bool {
        self.state.busy() || matches!(self.state, UpdateState::Ready { .. })
    }

    pub(crate) fn available_update(&self) -> Option<updater::Update> {
        match &self.state {
            UpdateState::Available(update) => Some(update.clone()),
            _ => None,
        }
    }

    pub(crate) fn is_ready(&self) -> bool {
        matches!(self.state, UpdateState::Ready { .. })
    }

    pub(crate) fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    pub(crate) fn mcp_status_json(&self) -> serde_json::Value {
        use serde_json::json;
        let state = match &self.state {
            UpdateState::Idle => json!({"state":"idle"}),
            UpdateState::Checking => json!({"state":"checking"}),
            UpdateState::Current => json!({"state":"current"}),
            UpdateState::Available(update) => {
                json!({"state":"available","version":update.version.to_string(),"url":update.release_url()})
            }
            UpdateState::Downloading { received, total } => {
                json!({"state":"downloading","received":received,"total":total})
            }
            UpdateState::Ready { update, .. } => {
                json!({"state":"ready","version":update.version.to_string()})
            }
            UpdateState::Failed(error) => json!({"state":"failed","error":error}),
        };
        json!({"current_version":updater::VERSION,"update":state,"error":self.error})
    }

    pub(crate) fn apply_source(
        &mut self,
        mut source: Option<updater::UpdateSource>,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.is_busy_or_ready() {
            self.error = Some("请先完成或取消当前更新操作".into());
            cx.notify();
            return false;
        }
        if let Some(s) = &mut source {
            if let Err(error) = s.validate() {
                self.error = Some(format!("更新源无效：{error}"));
                cx.notify();
                return false;
            }
            if let Some(old) = self
                .source
                .as_ref()
                .filter(|old| old.url == s.url && old.public_key == s.public_key)
            {
                s.minimum_sequence = old.minimum_sequence;
            }
        }
        self.source = source.clone();
        self.error = None;
        self.state = UpdateState::Idle;
        cx.emit(UpdateEvent::SourceChanged(source));
        cx.notify();
        true
    }

    pub(crate) fn check_for_updates(&mut self, manual: bool, cx: &mut Context<Self>) {
        // An embedded module cannot install a release for the standalone application.
        if self.hosted {
            return;
        }
        if self.is_busy_or_ready() {
            return;
        }
        self.show_details |= manual;
        self.error = None;
        self.state = UpdateState::Checking;
        let source = self.source.clone();
        self.task = Some(cx.spawn(async move |this, cx| {
            let result = if let Some(source) = source {
                updater::check_custom(source, &semver::Version::parse(updater::VERSION).unwrap())
                    .await
                    .map(|(update, sequence)| (update, Some(sequence)))
            } else {
                updater::check().await.map(|update| (update, None))
            };
            let _ = this.update(cx, |this, cx| {
                this.state = match result {
                    Ok((Some(update), sequence)) => {
                        if let Some(sequence) = sequence {
                            if let Some(source) = &mut this.source {
                                source.minimum_sequence = sequence;
                            }
                            cx.emit(UpdateEvent::SequenceUpdated(sequence));
                        }
                        this.show_details = true;
                        UpdateState::Available(update)
                    }
                    Ok((None, sequence)) => {
                        if let Some(sequence) = sequence {
                            if let Some(source) = &mut this.source {
                                source.minimum_sequence = sequence;
                            }
                            cx.emit(UpdateEvent::SequenceUpdated(sequence));
                        }
                        UpdateState::Current
                    }
                    Err(error) => UpdateState::Failed(error),
                };
                this.task = None;
                cx.notify();
            });
        }));
        cx.notify();
    }

    pub(crate) fn start_download(&mut self, update: updater::Update, cx: &mut Context<Self>) {
        if !updater::can_install() {
            cx.open_url(&update.release_url());
            return;
        }
        self.state = UpdateState::Downloading {
            received: 0,
            total: update.size,
        };
        self.task = Some(cx.spawn(async move |this, cx| {
            let (sender, receiver) = async_channel::bounded(32);
            let task = match updater::start_download(update.clone(), sender) {
                Ok(task) => task,
                Err(error) => {
                    let _ = this.update(cx, |this, cx| {
                        this.state = UpdateState::Failed(error);
                        this.task = None;
                        cx.notify();
                    });
                    return;
                }
            };
            while let Ok(event) = receiver.recv().await {
                let finished = matches!(event, updater::DownloadEvent::Finished(_));
                if this
                    .update(cx, |this, cx| {
                        match event {
                            updater::DownloadEvent::Progress(received, total) => {
                                this.state = UpdateState::Downloading { received, total };
                            }
                            updater::DownloadEvent::Finished(result) => {
                                this.task = None;
                                match result {
                                    Ok(installer) => {
                                        this.state = UpdateState::Ready {
                                            update: update.clone(),
                                            installer,
                                        };
                                        cx.emit(UpdateEvent::RequestInstall);
                                    }
                                    Err(error) => this.state = UpdateState::Failed(error),
                                }
                            }
                        }
                        cx.notify();
                    })
                    .is_err()
                {
                    break;
                }
                if finished {
                    break;
                }
            }
            drop(task);
        }));
        cx.notify();
    }

    pub(crate) fn cancel_download(&mut self, hide_details: bool, cx: &mut Context<Self>) {
        self.task = None;
        self.state = UpdateState::Idle;
        if hide_details {
            self.show_details = false;
        }
        cx.notify();
    }

    pub(crate) fn launch_ready_installer(&mut self, cx: &mut Context<Self>) {
        let UpdateState::Ready { update, installer } = &self.state else {
            return;
        };
        match updater::launch_installer(update, installer) {
            Ok(()) => cx.quit(),
            Err(error) => {
                self.error = Some(error);
                cx.notify();
            }
        }
    }

    fn render_button(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let owner = cx.entity().downgrade();
        let trigger = IconButton::new(
            if matches!(
                self.state,
                UpdateState::Available(_) | UpdateState::Ready { .. }
            ) {
                Icon::Download
            } else {
                Icon::Refresh
            },
            format!("Glint API {} · 软件更新", updater::VERSION),
        )
        .theme(self.theme)
        .render()
        .id("app-update-trigger")
        .debug_selector(|| "app-update-trigger".into());
        Popover::new("app-update-popover", trigger, self.render_details(cx))
            .theme(self.theme)
            .width(if self.show_source_settings {
                420.
            } else {
                340.
            })
            .right_of_trigger(30.)
            .open(self.show_details)
            .on_open_change(move |open, _, cx| {
                let _ = owner.update(cx, |this, cx| {
                    this.show_details = open;
                    cx.notify();
                });
            })
            .render()
            .into_any_element()
    }

    fn render_details(&self, cx: &mut Context<Self>) -> gpui::Stateful<gpui::Div> {
        let p = self.theme.palette();
        let text = match &self.state {
            UpdateState::Idle => format!("Glint API {}", updater::VERSION),
            UpdateState::Checking => "正在检查更新…".into(),
            UpdateState::Current => {
                format!("Glint API {} · 当前已是最新稳定版本", updater::VERSION)
            }
            UpdateState::Available(update) => format!(
                "发现新版本 {} · 当前版本 {}",
                update.version,
                updater::VERSION
            ),
            UpdateState::Downloading { received, total } => format!(
                "正在下载更新 · {}%（{:.1} / {:.1} MB）",
                received * 100 / (*total).max(1),
                *received as f64 / 1048576.,
                *total as f64 / 1048576.
            ),
            UpdateState::Ready { update, .. } => {
                format!("版本 {} 已下载并通过校验", update.version)
            }
            UpdateState::Failed(error) => format!("更新失败：{error}"),
        };
        let mut panel = div()
            .id("app-update-details")
            .debug_selector(|| "app-update-details".into())
            .flex()
            .flex_col()
            .gap_3()
            .text_size(px(12.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .child(
                        div()
                            .flex_1()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("软件更新"),
                    )
                    .child(
                        IconButton::new(Icon::Close, "收起更新信息")
                            .plain()
                            .theme(self.theme)
                            .render()
                            .debug_selector(|| "dismiss-app-update".into())
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.show_details = false;
                                cx.notify();
                            })),
                    ),
            )
            .child(div().text_color(rgb(p.text_muted)).child(text))
            .when_some(self.error.clone(), |el, error| {
                el.child(div().text_color(rgb(p.text_muted)).child(error))
            });
        match &self.state {
            UpdateState::Available(update) => {
                let update = update.clone();
                panel = panel.child(
                    Button::new(if updater::can_install() {
                        "更新并重启"
                    } else {
                        "查看发布"
                    })
                    .kind(ButtonKind::Primary)
                    .size(ButtonSize::Mini)
                    .theme(self.theme)
                    .render()
                    .on_click(cx.listener(move |_, _, _, cx| {
                        if !updater::can_install() {
                            cx.open_url(&update.release_url());
                        } else {
                            cx.emit(UpdateEvent::RequestDownload(update.clone()));
                        }
                    })),
                );
            }
            UpdateState::Ready { .. } => {
                panel = panel.child(
                    Button::new("安装并重启")
                        .kind(ButtonKind::Primary)
                        .size(ButtonSize::Mini)
                        .theme(self.theme)
                        .render()
                        .on_click(cx.listener(|_, _, _, cx| {
                            cx.emit(UpdateEvent::RequestInstall);
                            cx.notify();
                        })),
                );
            }
            UpdateState::Failed(_) => {
                panel = panel.child(
                    Button::new("重试")
                        .size(ButtonSize::Mini)
                        .theme(self.theme)
                        .render()
                        .on_click(cx.listener(|this, _, _, cx| this.check_for_updates(true, cx))),
                );
            }
            UpdateState::Downloading { .. } => {
                panel = panel.child(
                    Button::new("取消下载")
                        .size(ButtonSize::Mini)
                        .theme(self.theme)
                        .render()
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.cancel_download(true, cx);
                        })),
                );
            }
            UpdateState::Idle | UpdateState::Current => {
                panel = panel.child(
                    Button::new("检查更新")
                        .size(ButtonSize::Mini)
                        .theme(self.theme)
                        .render()
                        .debug_selector(|| "check-app-update".into())
                        .on_click(cx.listener(|this, _, _, cx| this.check_for_updates(true, cx))),
                );
            }
            _ => {}
        }
        panel = panel.child(
            div()
                .border_t_1()
                .border_color(rgb(p.border))
                .pt_3()
                .flex()
                .flex_col()
                .gap_2()
                .child(
                    div()
                        .text_size(px(10.))
                        .text_color(rgb(p.text_muted))
                        .child(format!(
                            "当前更新源：{}",
                            self.source
                                .as_ref()
                                .map(|s| s.url.as_str())
                                .unwrap_or("GitHub（默认）")
                        )),
                )
                .child(
                    Button::new(if self.show_source_settings {
                        "收起更新源设置"
                    } else {
                        "更新源设置"
                    })
                    .kind(ButtonKind::Plain)
                    .size(ButtonSize::Mini)
                    .theme(self.theme)
                    .render()
                    .debug_selector(|| "update-source-settings".into())
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.show_source_settings = !this.show_source_settings;
                        cx.notify();
                    })),
                ),
        );
        if self.show_source_settings {
            panel = panel.child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child("分发源地址")
                    .child(self.source_url.clone())
                    .child("可信 Ed25519 公钥")
                    .child(self.source_key.clone())
                    .child(
                        div()
                            .text_size(px(10.))
                            .text_color(rgb(p.text_muted))
                            .child("自定义源覆盖 GitHub。请从可信渠道确认公钥；安装前仍会校验签名目录与文件摘要。"),
                    )
                    .child(
                        Button::new("填入 gateway 分发源")
                            .kind(ButtonKind::Plain)
                            .size(ButtonSize::Mini)
                            .theme(self.theme)
                            .render()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.source_url.update(cx, |e, cx| {
                                    e.set_value("https://gateway.yanguiyuan.cn/plugins", cx)
                                });
                                this.source_key.update(cx, |e, cx| {
                                    e.set_value(
                                        "x1+OcqKIYuboSgnxFik6ApNpjOU4HeJiD6nMgQSYIeQ=",
                                        cx,
                                    )
                                });
                            })),
                    )
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .child(
                                Button::new("保存并检查")
                                    .size(ButtonSize::Mini)
                                    .theme(self.theme)
                                    .render()
                                    .debug_selector(|| "save-update-source".into())
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        let url = this
                                            .source_url
                                            .read(cx)
                                            .value()
                                            .trim()
                                            .trim_end_matches('/')
                                            .to_owned();
                                        let key =
                                            this.source_key.read(cx).value().trim().to_owned();
                                        let source =
                                            (!url.is_empty()).then_some(updater::UpdateSource {
                                                url,
                                                public_key: key,
                                                minimum_sequence: 0,
                                            });
                                        if this.apply_source(source, cx) {
                                            this.show_source_settings = false;
                                            this.check_for_updates(true, cx);
                                        }
                                    })),
                            )
                            .child(
                                Button::new("恢复 GitHub")
                                    .kind(ButtonKind::Plain)
                                    .size(ButtonSize::Mini)
                                    .theme(self.theme)
                                    .render()
                                    .debug_selector(|| "reset-update-source".into())
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        if this.apply_source(None, cx) {
                                            this.source_url
                                                .update(cx, |e, cx| e.set_value("", cx));
                                            this.source_key
                                                .update(cx, |e, cx| e.set_value("", cx));
                                            cx.notify();
                                        }
                                    })),
                            ),
                    ),
            );
        }
        panel
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[gpui::test]
    fn custom_update_source_is_validated_persisted_and_reset(cx: &mut gpui::TestAppContext) {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("workspace.sqlite3");
        let host = cx.new(|cx| Workbench::with_store(storage::Store::open(&path).unwrap(), cx));
        let update = host.read_with(cx, |host, _| host.update.clone());
        let source = updater::UpdateSource {
            url: "https://gateway.yanguiyuan.cn/plugins".into(),
            public_key: "x1+OcqKIYuboSgnxFik6ApNpjOU4HeJiD6nMgQSYIeQ=".into(),
            minimum_sequence: 7,
        };
        update.update(cx, |panel, cx| {
            assert!(panel.apply_source(Some(source.clone()), cx));
        });
        let mut same = source.clone();
        same.minimum_sequence = 0;
        update.update(cx, |panel, cx| {
            assert!(panel.apply_source(Some(same), cx));
        });
        host.read_with(cx, |host, _| {
            assert_eq!(
                host.workspace
                    .update_source
                    .as_ref()
                    .unwrap()
                    .minimum_sequence,
                7
            );
        });
        let mut bad = source.clone();
        bad.url = "http://example.com".into();
        update.update(cx, |panel, cx| {
            assert!(!panel.apply_source(Some(bad), cx));
        });
        host.read_with(cx, |host, _| {
            assert_eq!(host.workspace.update_source.as_ref(), Some(&source));
        });
        update.update(cx, |panel, cx| {
            panel.state = UpdateState::Checking;
            assert!(!panel.apply_source(None, cx));
            panel.state = UpdateState::Idle;
        });
        let reopened = cx.new(|cx| Workbench::with_store(storage::Store::open(&path).unwrap(), cx));
        let reopened_update = reopened.read_with(cx, |host, cx| {
            assert_eq!(host.workspace.update_source.as_ref(), Some(&source));
            assert_eq!(
                host.update.read(cx).source_url.read(cx).value(),
                source.url
            );
            host.update.clone()
        });
        reopened_update.update(cx, |panel, cx| {
            assert!(panel.apply_source(None, cx));
        });
        let reset = cx.new(|cx| Workbench::with_store(storage::Store::open(&path).unwrap(), cx));
        reset.update(cx, |host, _| {
            assert!(host.workspace.update_source.is_none())
        });
    }

    #[gpui::test]
    fn restart_guard_checks_unsaved_environment_drafts_and_name_edits(
        cx: &mut gpui::TestAppContext,
    ) {
        let directory = tempfile::tempdir().unwrap();
        let host = cx.new(|cx| {
            Workbench::with_store(
                storage::Store::open(&directory.path().join("workspace.sqlite3")).unwrap(),
                cx,
            )
        });
        host.update(cx, |host, cx| {
            assert!(host.update_can_restart(cx));
            host.group_edit = Some(GroupEdit::CreateEnvironment);
            host.group_name
                .update(cx, |entry, cx| entry.set_value("Development", cx));
            host.save_group(cx);
            host.add_variable(cx);
            let row_name = host.variables.read(cx).rows[1][0].name.clone();
            row_name.update(cx, |entry, cx| entry.set_value("token", cx));
            host.variables
                .update(cx, |v, cx| v.select_editing_environment(0, false, cx));
            assert!(!host.update_can_restart(cx));
            assert!(
                host.update
                    .read(cx)
                    .error()
                    .unwrap()
                    .contains("未保存")
            );
            host.variables.update(cx, |v, cx| {
                v.rows[1].clear();
                cx.notify();
            });
            assert!(host.update_can_restart(cx));
            host.editing_request_name = true;
            assert!(!host.update_can_restart(cx));
            host.editing_request_name = false;
            host.sending = Some(cx.spawn(async move |_, _| std::future::pending::<()>().await));
            assert!(!host.update_can_restart(cx));
            host.sending = None;
            assert!(host.update_can_restart(cx));
        });
    }

    #[gpui::test]
    fn update_details_render_and_can_be_dismissed_without_a_network_request(
        cx: &mut gpui::TestAppContext,
    ) {
        let directory = tempfile::tempdir().unwrap();
        let (host, window) = cx.add_window_view(|_, cx| {
            let host = Workbench::with_store(
                storage::Store::open(&directory.path().join("workspace.sqlite3")).unwrap(),
                cx,
            );
            host.update.update(cx, |panel, cx| {
                panel.state = UpdateState::Failed("离线".into());
                panel.show_details = true;
                cx.notify();
            });
            host
        });
        let trigger = window.debug_bounds("app-update-trigger").unwrap();
        let details = window.debug_bounds("app-update-details").unwrap();
        assert!(trigger.left() < px(46.));
        assert!(trigger.top() > px(100.));
        assert!(
            details.left() > trigger.right(),
            "popover must open to the right of the rail"
        );
        assert!(
            details.top() < trigger.top(),
            "popover must extend above the bottom trigger"
        );
        host.read_with(window, |host, cx| {
            assert!(host.update.read(cx).task.is_none())
        });
        let dismiss = window.debug_bounds("dismiss-app-update").unwrap();
        window.simulate_click(dismiss.center(), gpui::Modifiers::default());
        host.read_with(window, |host, cx| {
            let panel = host.update.read(cx);
            assert!(!panel.show_details);
            assert!(panel.task.is_none());
        });
        let trigger = window.debug_bounds("app-update-trigger").unwrap();
        window.simulate_click(trigger.center(), gpui::Modifiers::default());
        host.read_with(window, |host, cx| {
            let panel = host.update.read(cx);
            assert!(panel.show_details);
            assert!(panel.task.is_none());
        });
        window.simulate_click(trigger.center(), gpui::Modifiers::default());
        host.read_with(window, |host, cx| {
            assert!(!host.update.read(cx).show_details)
        });
        window.simulate_click(trigger.center(), gpui::Modifiers::default());
        window.simulate_click(point(px(450.), px(100.)), gpui::Modifiers::default());
        host.read_with(window, |host, cx| {
            assert!(!host.update.read(cx).show_details)
        });
    }
}
