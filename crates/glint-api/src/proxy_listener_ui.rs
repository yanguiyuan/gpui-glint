use super::*;
use std::{path::PathBuf, sync::Arc};
pub(super) type OAuthBrowserOpener =
    std::rc::Rc<dyn Fn(usize, &str, &mut App) -> Result<(), String>>;

#[derive(Clone, Copy)]
enum CertificateAction {
    Generate,
    Import,
    Export,
    Install,
}
pub(super) fn certificate_status(store: &storage::Store) -> String {
    let directory = store
        .connection
        .path()
        .map(PathBuf::from)
        .and_then(|path| path.parent().map(|p| p.to_path_buf()))
        .unwrap_or_else(std::env::temp_dir)
        .join("proxy-service/ca");
    proxy_service::ca::Authority::load(&directory)
        .map(|ca| {
            format!(
                "{} · 有效期至 {}\nSHA-256 {}",
                ca.name, ca.expires, ca.fingerprint
            )
        })
        .unwrap_or_default()
}
impl Workbench {
    fn proxy_directory(&self) -> PathBuf {
        self.workspace
            .storage
            .connection
            .path()
            .map(PathBuf::from)
            .and_then(|path| path.parent().map(|p| p.to_path_buf()))
            .unwrap_or_else(std::env::temp_dir)
            .join("proxy-service")
    }
    fn proxy_ca_directory(&self) -> PathBuf {
        self.proxy_directory().join("ca")
    }
    fn start_proxy_service(&mut self, cx: &mut Context<Self>) -> Result<(), String> {
        if self.proxy.certificate_task.is_some() {
            return Err("请等待证书操作完成".into());
        }
        let index = self.proxy.editing;
        let id = self.workspace.proxies[index].id.clone();
        if self.proxy.services.contains_key(&id) {
            return Ok(());
        }
        let settings = self.profile_draft(index, cx)?;
        self.start_proxy_service_with(id, settings, cx)
    }
    fn start_proxy_service_with(
        &mut self,
        id: String,
        settings: environment::ProxySettings,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        if self.proxy.certificate_task.is_some() {
            return Err("请等待证书操作完成".into());
        }
        let authority = Arc::new(proxy_service::ca::Authority::generate(
            &self.proxy_ca_directory(),
        )?);
        self.proxy.certificate_status = format!(
            "{} · 有效期至 {}\nSHA-256 {}",
            authority.name, authority.expires, authority.fingerprint
        );
        let captures = self.proxy.captures.entry(id.clone()).or_default().clone();
        let service = proxy_service::RunningProxy::start(settings, Some(authority), captures)?;
        self.notice = format!(
            "代理服务已启动：{}；修改代理配置后需停止并重新启动服务",
            service.endpoint()
        );
        self.proxy.services.insert(id, service);
        cx.notify();
        Ok(())
    }
    fn proxy_browser_directory() -> Result<PathBuf, String> {
        Ok(storage::Store::default_path()?
            .parent()
            .ok_or("无法确定应用数据目录")?
            .join("proxy-service"))
    }
    pub(super) fn prepare_oauth_proxy(
        &mut self,
        environment: usize,
        directory: &std::path::Path,
        cx: &mut Context<Self>,
    ) -> Result<u16, String> {
        let settings = self.effective_proxy(environment);
        settings.validate()?;
        if !settings.enabled {
            return Err("当前环境未启用代理".into());
        }
        let id = self.workspace.environments[environment]
            .variables
            .proxy_id
            .clone()
            .unwrap_or_else(|| format!("oauth-environment-{environment}"));
        if let Some(service) = self.proxy.services.get(&id) {
            if service.settings() != &settings {
                return Err("代理配置已变更，请先在代理页重新启动服务".into());
            }
        } else {
            self.start_proxy_service_with(id.clone(), settings, cx)?;
        }
        self.proxy.services[&id].route_browser(directory)
    }
    pub(super) fn open_oauth_browser(
        &mut self,
        url: &str,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let environment = self.selected_environment(cx);
        if !self.effective_proxy(environment).enabled {
            cx.open_url(url);
            return Ok(());
        }
        if let Some(open) = self.oauth_browser_opener.clone() {
            return open(environment, url, cx);
        }
        self.open_oauth_proxy_browser(environment, url, cx)
    }
    pub(super) fn open_oauth_proxy_browser(
        &mut self,
        environment: usize,
        url: &str,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let browser = self
            .proxy
            .browsers
            .iter()
            .find(|b| b.name == "Google Chrome")
            .cloned()
            .or_else(|| {
                proxy_service::browser::discover()
                    .into_iter()
                    .find(|b| b.name == "Google Chrome")
            })
            .ok_or("当前环境已启用代理，但未找到 Google Chrome，请安装后重试")?;
        let directory = Self::proxy_browser_directory()?;
        let port = self.prepare_oauth_proxy(environment, &directory, cx)?;
        proxy_service::browser::launch_oauth(&browser, &directory, port, url)
    }
    fn launch_proxy_browser(
        &mut self,
        browser: proxy_service::browser::Browser,
        cx: &mut Context<Self>,
    ) {
        self.proxy.app_menu = false;
        let result = self.start_proxy_service(cx).and_then(|_| {
            let directory = Self::proxy_browser_directory()?;
            let service = &self.proxy.services[&self.workspace.proxies[self.proxy.editing].id];
            let port = service.route_browser(&directory)?;
            proxy_service::browser::launch(&browser, &directory, port)
        });
        match result {
            Ok(()) => {
                self.variables.error = None;
                self.notice = format!(
                    "已打开 {} 的 Glint 代理窗口，现有代理浏览器窗口也会切换到此代理",
                    browser.name
                );
            }
            Err(error) => self.variables.error = Some(error),
        }
        cx.notify();
    }
    fn proxy_browser_menu(&self, cx: &mut Context<Self>) -> gpui::Stateful<gpui::Div> {
        let mut content = div().flex().flex_col();
        for (index, browser) in self.proxy.browsers.iter().enumerate() {
            let browser = browser.clone();
            content = content.child(
                MenuItem::new(("proxy-browser", index), browser.name.clone())
                    .theme(self.theme)
                    .render()
                    .debug_selector(move || format!("proxy-browser-{index}"))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.launch_proxy_browser(browser.clone(), cx)
                    })),
            );
        }
        if self.proxy.browsers.is_empty() {
            content = content.child(div().p_2().child("未检测到 Chrome、Edge、Firefox 或 Brave"));
        }
        let owner = cx.entity().downgrade();
        DropdownMenu::new(
            "proxy-open-application-menu",
            Button::new("打开应用")
                .disclosure(self.proxy.app_menu)
                .kind(ButtonKind::Gray)
                .size(ButtonSize::Small)
                .theme(self.theme)
                .render()
                .debug_selector(|| "proxy-open-application".into()),
            content,
        )
        .width(240.)
        .theme(self.theme)
        .open(self.proxy.app_menu)
        .on_open_change(move |open, _, cx| {
            let _ = owner.update(cx, |this, cx| {
                this.proxy.app_menu = open;
                if open {
                    this.proxy.browsers = proxy_service::browser::discover();
                }
                cx.notify();
            });
        })
        .render()
    }
    fn toggle_proxy_service(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.proxy.services.remove(id).is_some() {
            self.notice = "代理服务已停止，现有连接已关闭".into();
            self.variables.error = None;
        } else if let Err(error) = self.start_proxy_service(cx) {
            self.variables.error = Some(error);
        }
        cx.notify();
    }
    pub(super) fn proxy_workspace(&self, cx: &mut Context<Self>) -> gpui::Div {
        if self.workspace.proxies.is_empty() {
            return self.proxy_settings_workspace(cx);
        }
        let profile = &self.workspace.proxies[self.proxy.editing];
        let profile_id = profile.id.clone();
        self.proxy.capture_panel.update(cx, |panel, cx| {
            panel.bind_profile(
                &profile.id,
                self.proxy.captures.get(&profile.id).cloned(),
                cx,
            );
            panel.set_theme(self.theme, cx);
        });
        let owner = cx.entity().downgrade();
        let p = self.theme.palette();
        let active_service = self.proxy.services.get(&profile.id);
        let running = active_service.is_some();
        div()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .flex()
            .flex_col()
            .child(
                div()
                    .h(px(44.))
                    .px_5()
                    .border_b_1()
                    .border_color(rgb(p.border))
                    .flex()
                    .items_center()
                    .gap_3()
                    .flex_shrink_0()
                    .child(
                        SegmentedControl::new([
                            SegmentOption::new("代理设置"),
                            SegmentOption::new("代理抓包"),
                        ])
                        .id("proxy-workspace-tabs")
                        .compact()
                        .selected(self.proxy.tab)
                        .theme(self.theme)
                        .on_change(move |tab, _, cx| {
                            let _ = owner.update(cx, |this, cx| {
                                this.proxy.tab = tab;
                                this.proxy.app_menu = false;
                                cx.notify();
                            });
                        })
                        .render()
                        .debug_selector(|| "proxy-workspace-tabs".into()),
                    )
                    .child(div().flex_1())
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .text_size(px(11.5))
                            .text_color(rgb(if running {
                                self.theme.color(0x16833a)
                            } else {
                                p.text_muted
                            }))
                            .child(
                                div()
                                    .size(px(6.))
                                    .rounded_full()
                                    .bg(rgb(if running {
                                        0x22c55e
                                    } else {
                                        p.text_muted
                                    }))
                                    .when(!running, |dot| dot.opacity(0.4)),
                            )
                            .child(active_service.map_or("本地监听未启动".into(), |s| {
                                format!("监听 {}", s.address)
                            })),
                    )
                    .child(
                        Button::new(if running { "停止服务" } else { "启动服务" })
                            .kind(if running {
                                ButtonKind::DangerTinted
                            } else {
                                ButtonKind::Tinted
                            })
                            .icon(if running { Icon::Close } else { Icon::Play })
                            .size(ButtonSize::Mini)
                            .theme(self.theme)
                            .render()
                            .debug_selector(|| "proxy-topbar-listener-toggle".into())
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.toggle_proxy_service(&profile_id, cx);
                            })),
                    )
                    .child(self.proxy_browser_menu(cx)),
            )
            .when(self.proxy.tab == 1, |root| {
                root.when_some(self.variables.error.clone(), |root, error| {
                    root.child(
                        div()
                            .px_6()
                            .pb_2()
                            .flex_shrink_0()
                            .text_color(rgb(self.theme.color(0xd9342b)))
                            .child(error),
                    )
                })
            })
            .child(if self.proxy.tab == 0 {
                self.proxy_settings_workspace(cx).into_any_element()
            } else {
                div()
                    .flex_1()
                    .min_h_0()
                    .p_6()
                    .child(self.proxy.capture_panel.clone())
                    .into_any_element()
            })
    }
    pub(super) fn proxy_listener_settings(&self, cx: &mut Context<Self>) -> gpui::Div {
        let index = self.proxy.editing;
        let input = &self.proxy.profile_inputs[index];
        let id = self.workspace.proxies[index].id.clone();
        let running = self.proxy.services.get(&id);
        let p = self.theme.palette();
        let owner = cx.entity().downgrade();
        let mut actions = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_color(rgb(p.text_muted))
                            .child("端口"),
                    )
                    .child(
                        gpui_glint::components::InputField::new("自动分配")
                            .control(input.listener_port.clone())
                            .width(120.)
                            .theme(self.theme)
                            .render(),
                    ),
            )
            .child(
                Button::new(if running.is_some() {
                    "停止代理服务"
                } else {
                    "启动代理服务"
                })
                .kind(if running.is_some() {
                    ButtonKind::DangerTinted
                } else {
                    ButtonKind::Tinted
                })
                .icon(if running.is_some() {
                    Icon::Close
                } else {
                    Icon::Play
                })
                .size(ButtonSize::Small)
                .theme(self.theme)
                .render()
                .debug_selector(|| "proxy-listener-toggle".into())
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.toggle_proxy_service(&id, cx);
                })),
            );
        if let Some(service) = running {
            let endpoint = service.endpoint();
            actions = actions.child(
                Button::new("复制代理地址")
                    .kind(ButtonKind::Gray)
                    .size(ButtonSize::Small)
                    .theme(self.theme)
                    .render()
                    .on_click(move |_, _, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(endpoint.clone()))
                    }),
            );
        }
        let mut certificate_actions = div().flex().flex_wrap().items_center().gap_2();
        for (label, selector, action) in [
            ("生成证书", "proxy-ca-generate", CertificateAction::Generate),
            (
                "导入证书和私钥",
                "proxy-ca-import",
                CertificateAction::Import,
            ),
            ("导出 CA 证书", "proxy-ca-export", CertificateAction::Export),
            (
                "安装到当前用户",
                "proxy-ca-install",
                CertificateAction::Install,
            ),
        ] {
            certificate_actions =
                certificate_actions.child(
                    Button::new(label)
                        .kind(ButtonKind::Glass)
                        .size(ButtonSize::Small)
                        .theme(self.theme)
                        .when(self.proxy.certificate_task.is_some(), |b| b.disabled())
                        .render()
                        .debug_selector(move || selector.into())
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.proxy_certificate_action(action, cx)
                        })),
                );
        }
        let listener_card = div()
            .flex_1()
            .min_w(px(360.))
            .rounded(px(10.))
            .border_1()
            .border_color(rgb(p.border))
            .bg(rgb(p.surface))
            .p_4()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(div().font_weight(FontWeight::SEMIBOLD).child("端口代理"))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .px_2()
                            .py(px(2.))
                            .rounded(px(999.))
                            .bg(rgb(if running.is_some() {
                                p.green_tint
                            } else {
                                p.surface_subtle
                            }))
                            .text_size(px(11.))
                            .text_color(rgb(if running.is_some() {
                                self.theme.color(0x16833a)
                            } else {
                                p.text_muted
                            }))
                            .child(
                                div()
                                    .size(px(6.))
                                    .rounded_full()
                                    .bg(rgb(if running.is_some() {
                                        0x22c55e
                                    } else {
                                        p.text_muted
                                    }))
                                    .when(running.is_none(), |dot| dot.opacity(0.45)),
                            )
                            .child(
                                running.map_or_else(|| "未启动".to_owned(), |s| s.address.to_string()),
                            ),
                    ),
            )
            .child(actions)
            .child(
                div()
                    .pt_1()
                    .border_t_1()
                    .border_color(rgb(p.border))
                    .flex()
                    .flex_col()
                    .gap_1p5()
                    .child(
                        Switch::new("允许局域网访问")
                            .checked(input.allow_lan)
                            .theme(self.theme)
                            .on_change(move |allow, _, cx| {
                                let _ = owner.update(cx, |this, cx| {
                                    this.proxy.profile_inputs[index].allow_lan = allow;
                                    cx.notify();
                                });
                            })
                            .render(),
                    )
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(rgb(p.text_muted))
                            .child("默认仅本机 127.0.0.1；开启后监听 0.0.0.0 供局域网设备免账号直连（修改配置后需重启服务）。"),
                    ),
            );
        let cert_card = div()
            .flex_1()
            .min_w(px(360.))
            .rounded(px(10.))
            .border_1()
            .border_color(rgb(p.border))
            .bg(rgb(p.surface))
            .p_4()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("HTTPS 抓包证书"),
                    )
                    .child(
                        div()
                            .px_2()
                            .py(px(1.))
                            .rounded(px(4.))
                            .bg(rgb(p.surface_subtle))
                            .text_size(px(10.))
                            .text_color(rgb(p.text_muted))
                            .child("全局共用"),
                    ),
            )
            .child(certificate_actions)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .text_size(px(11.))
                    .text_color(rgb(p.text_muted))
                    .child(if self.proxy.certificate_status.is_empty() {
                        "首次启动自动生成本地 CA，已有证书可导入 PEM 证书和未加密私钥。".into()
                    } else {
                        self.proxy.certificate_status.clone()
                    })
                    .child("解密 HTTPS 需信任此 CA：本机可一键安装，局域网设备导出公钥证书后安装；独立浏览器关闭后不改系统日常代理。"),
            );
        div()
            .debug_selector(|| "proxy-listener-settings".into())
            .flex()
            .flex_wrap()
            .items_stretch()
            .gap_4()
            .child(listener_card)
            .child(cert_card)
    }
    fn proxy_certificate_action(&mut self, action: CertificateAction, cx: &mut Context<Self>) {
        if self.proxy.certificate_task.is_some() {
            return;
        }
        if matches!(action, CertificateAction::Import) && !self.proxy.services.is_empty() {
            self.variables.error = Some("请先停止所有代理服务，再导入替换 CA 证书".into());
            cx.notify();
            return;
        }
        let directory = self.proxy_ca_directory();
        let picker = match action {
            CertificateAction::Import => Some(cx.prompt_for_paths(gpui::PathPromptOptions {
                files: true,
                directories: false,
                multiple: true,
                prompt: Some("选择 CA PEM 证书和私钥（可为一个合并文件）".into()),
            })),
            _ => None,
        };
        let destination = matches!(action, CertificateAction::Export)
            .then(|| cx.prompt_for_new_path(&self.proxy_directory(), Some("glint-proxy-ca.cer")));
        self.proxy.certificate_task = Some(cx.spawn(async move |this, cx| {
            let result = async {
                let import = if let Some(picker) = picker {
                    let paths = picker
                        .await
                        .map_err(|e| e.to_string())?
                        .map_err(|e| e.to_string())?;
                    let Some(paths) = paths else {
                        return Ok(None);
                    };
                    if paths.is_empty() || paths.len() > 2 {
                        return Err("请选择一个合并 PEM 文件，或证书和私钥两个文件".into());
                    }
                    Some(paths)
                } else {
                    None
                };
                let export = if let Some(destination) = destination {
                    let path = destination
                        .await
                        .map_err(|e| e.to_string())?
                        .map_err(|e| e.to_string())?;
                    let Some(path) = path else {
                        return Ok(None);
                    };
                    Some(path)
                } else {
                    None
                };
                cx.background_executor()
                    .spawn(async move {
                        match action {
                            CertificateAction::Generate => {
                                proxy_service::ca::Authority::generate(&directory)?;
                            }
                            CertificateAction::Import => {
                                let paths = import.unwrap();
                                let pem = paths
                                    .iter()
                                    .map(std::fs::read_to_string)
                                    .collect::<Result<Vec<_>, _>>()
                                    .map_err(|e| e.to_string())?
                                    .join("\n");
                                proxy_service::ca::Authority::import(&directory, &pem, &pem)?;
                            }
                            CertificateAction::Export => {
                                proxy_service::ca::Authority::load(&directory)?
                                    .export(&export.unwrap())?
                            }
                            CertificateAction::Install => {
                                proxy_service::ca::install(&directory)?;
                            }
                        }
                        let ca = proxy_service::ca::Authority::load(&directory)?;
                        Ok(Some(format!(
                            "{} · 有效期至 {}\nSHA-256 {}",
                            ca.name, ca.expires, ca.fingerprint
                        )))
                    })
                    .await
            }
            .await;
            let _ = this.update(cx, |this, cx| {
                this.proxy.certificate_task = None;
                match result {
                    Ok(Some(status)) => {
                        this.proxy.certificate_status = status;
                        this.variables.error = None;
                        this.notice = match action {
                            CertificateAction::Install => "已安装代理 CA，请重启代理浏览器",
                            CertificateAction::Export => "已导出公开 CA 证书",
                            CertificateAction::Import => "代理 CA 已导入",
                            CertificateAction::Generate => "代理 CA 已就绪",
                        }
                        .into();
                    }
                    Ok(None) => {}
                    Err(error) => this.variables.error = Some(error),
                }
                cx.notify();
            });
        }));
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn oauth_proxy_workspace(
        directory: &std::path::Path,
        cx: &mut Context<Workbench>,
    ) -> Workbench {
        let profile = environment::ProxyProfile {
            id: model::new_id(),
            name: "环境代理".into(),
            settings: environment::ProxySettings {
                enabled: true,
                built_in: true,
                ..Default::default()
            },
        };
        let other = environment::ProxyProfile {
            id: model::new_id(),
            name: "另一个代理".into(),
            settings: profile.settings.clone(),
        };
        let mut data = storage::Workspace::default();
        data.environments.push("Dev".into());
        let mut variables = EnvironmentVariables::default();
        variables.proxy_id = Some(profile.id.clone());
        data.variables.push(variables);
        data.proxies = vec![profile, other];
        data.selected_environment = 1;
        Workbench::with_workspace(
            storage::Store::open(&directory.join("proxy-oauth.sqlite3")).unwrap(),
            data,
            cx,
        )
    }
    #[gpui::test]
    fn oauth_proxy_uses_environment_binding_and_reuses_running_listener(
        cx: &mut gpui::TestAppContext,
    ) {
        let directory = tempfile::tempdir().unwrap();
        let host = cx.new(|cx| oauth_proxy_workspace(directory.path(), cx));
        host.update(cx, |host, cx| {
            host.proxy.editing = 1;
            let port = host.prepare_oauth_proxy(1, directory.path(), cx).unwrap();
            assert_eq!(
                host.prepare_oauth_proxy(1, directory.path(), cx).unwrap(),
                port
            );
            assert_eq!(host.proxy.editing, 1);
            assert_eq!(host.proxy.services.len(), 1);
            assert!(
                host.proxy
                    .services
                    .contains_key(&host.workspace.proxies[0].id)
            );
            host.workspace.proxies[0].settings.skip_tls_verification = true;
            assert!(
                host.prepare_oauth_proxy(1, directory.path(), cx)
                    .unwrap_err()
                    .contains("重新启动")
            );
        });
    }
    #[gpui::test]
    fn oauth_proxy_browser_failure_cancels_authorization_and_releases_callback(
        cx: &mut gpui::TestAppContext,
    ) {
        let directory = tempfile::tempdir().unwrap();
        let host = cx.new(|cx| oauth_proxy_workspace(directory.path(), cx));
        let calls = std::rc::Rc::new(std::cell::Cell::new(0));
        let called = calls.clone();
        host.update(cx, |host, cx| {
            host.workspace
                .collections
                .push(RequestGroups::create_collection("API", &[]).unwrap());
            host.add_request(cx);
            let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let address = listener.local_addr().unwrap();
            drop(listener);
            host.oauth.load(
                oauth::Config {
                    client_id: "test-app".into(),
                    redirect_uri: format!("http://{address}/oauth/callback"),
                    manual_callback: false,
                    ..plugins::test_oauth_config()
                },
                cx,
            );
            host.authentication.update(cx, |field, cx| {
                field.set_selected(Some("oauth2".into()), cx)
            });
            host.oauth_browser_opener = Some(std::rc::Rc::new(move |environment, url, _| {
                assert_eq!(environment, 1);
                assert!(url.starts_with("https://"));
                called.set(called.get() + 1);
                Err("代理浏览器启动失败".into())
            }));
            host.oauth_authorize(cx);
            assert_eq!(calls.get(), 1);
            assert!(host.oauth.error.as_ref().unwrap().contains("代理浏览器"));
            assert!(host.oauth.pending.is_none());
            assert!(!host.oauth.is_busy());
            assert!(std::net::TcpListener::bind(address).is_ok());
            host.workspace.proxies[0].settings.enabled = false;
            host.open_oauth_browser("https://auth.example.test/authorize", cx)
                .unwrap();
            assert_eq!(calls.get(), 1);
        });
    }
    #[gpui::test]
    fn proxy_listener_starts_on_configured_port_captures_and_stops_on_workspace_switch(
        cx: &mut gpui::TestAppContext,
    ) {
        use std::io::{Read, Write};
        let directory = tempfile::tempdir().unwrap();
        let origin = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let origin_port = origin.local_addr().unwrap().port();
        let origin_task = std::thread::spawn(move || {
            let (mut socket, _) = origin.accept().unwrap();
            let mut request = [0u8; 4096];
            let _ = socket.read(&mut request).unwrap();
            socket
                .write_all(
                    b"HTTP/1.1 200 OK\r\nContent-Length: 8\r\nConnection: close\r\n\r\ncaptured",
                )
                .unwrap();
        });
        let (host, window) = cx.add_window_view(|_, cx| {
            let mut host = Workbench::with_store(
                storage::Store::open(&directory.path().join("listener.sqlite3")).unwrap(),
                cx,
            );
            host.workspace.proxies.push(environment::ProxyProfile {
                id: uuid::Uuid::new_v4().to_string(),
                name: "端口测试".into(),
                settings: environment::ProxySettings {
                    built_in: true,
                    mappings: vec![environment::HostMapping {
                        domain: "captured.test".into(),
                        ip: "127.0.0.1".into(),
                    }],
                    ..Default::default()
                },
            });
            host.reset_proxy_profiles(cx);
            host.page = crate::Page::Proxies;
            host
        });
        let (endpoint, port) = host.update(window, |host, cx| {
            assert!(host.proxy.services.is_empty());
            host.proxy.profile_inputs[0]
                .listener_port
                .update(cx, |entry, cx| entry.set_value("invalid", cx));
            assert!(host.start_proxy_service(cx).unwrap_err().contains("端口"));
            host.proxy.profile_inputs[0]
                .listener_port
                .update(cx, |entry, cx| entry.set_value("", cx));
            host.start_proxy_service(cx).unwrap();
            assert!(host.proxy.certificate_status.contains("SHA-256"));
            let service = &host.proxy.services[&host.workspace.proxies[0].id];
            assert_ne!(service.address.port(), 0);
            assert_eq!(host.profile_draft(0, cx).unwrap().listener.port, 0);
            assert!(service.address.ip().is_loopback());
            let tasks = host.background_tasks(cx);
            assert!(tasks.iter().any(|task| task.id
                == format!("proxy:{}", host.workspace.proxies[0].id)
                && task.detail == service.endpoint()));
            (service.endpoint(), service.address.port())
        });
        let result = reqwest::blocking::Client::builder()
            .no_proxy()
            .proxy(reqwest::Proxy::all(endpoint).unwrap())
            .timeout(std::time::Duration::from_secs(5))
            .build()
            .unwrap()
            .get(format!("http://captured.test:{origin_port}/test"))
            .send()
            .unwrap()
            .text()
            .unwrap();
        assert_eq!(result, "captured");
        origin_task.join().unwrap();
        host.update(window, |host, cx| {
            host.proxy.tab = 1;
            cx.notify();
        });
        assert!(window.debug_bounds("proxy-capture-page").is_some());
        assert!(window.debug_bounds("table-empty-state").is_none());
        let captures = host.read_with(window, |host, _| {
            host.proxy.captures[&host.workspace.proxies[0].id].clone()
        });
        assert_eq!(captures.summaries().len(), 1);
        let other = host.update(window, |host, _| {
            host.workspace
                .storage
                .create_workspace("另一工作区")
                .unwrap()
        });
        window.update(|window, cx| {
            host.update(cx, |host, cx| {
                host.switch_workspace(&other, window, cx).unwrap()
            })
        });
        host.read_with(window, |host, _| assert!(host.proxy.services.is_empty()));
        // Drop requests asynchronously on the proxy runtime; eventually no listener remains.
        for _ in 0..100 {
            if std::net::TcpStream::connect(("127.0.0.1", port)).is_err() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(std::net::TcpStream::connect(("127.0.0.1", port)).is_err());
    }
}
