//! Application entry point and built-in module assembly.
use super::*;

#[cfg(feature = "markdown")]
pub(crate) mod markdown;

// Keep the legacy host adapter at the application boundary.
pub(crate) type ModuleDescriptor = glint_platform::FeatureDescriptor<
    Route,
    fn(&mut Workbench, &mut Context<Workbench>) -> AnyView,
>;

// Also defines the fallback order after moving a module to a separate window.
pub(crate) const MODULES: &[ModuleDescriptor] = &[
    ModuleDescriptor {
        id: "glint.agent",
        home: Route::Agent(glint_agent::Page::Chat),
        split_fallback: Route::Db,
        window_title: Some("Agent"),
        register: |registry| registry.register(glint_agent::NAVIGATION, Route::Agent),
        mount: |host, _cx| host.agent.clone().into(),
    },
    ModuleDescriptor {
        id: "glint.api",
        home: Route::Api(glint_api::Page::Requests),
        split_fallback: Route::Agent(glint_agent::Page::Projects),
        window_title: Some("API 工作台"),
        register: |registry| registry.register(glint_api::NAVIGATION, Route::Api),
        mount: |host, _cx| host.api.clone().into(),
    },
    ModuleDescriptor {
        id: "glint.db",
        home: Route::Db,
        split_fallback: Route::Agent(glint_agent::Page::Projects),
        window_title: None,
        register: |registry| registry.register(glint_db::NAVIGATION, |_| Route::Db),
        mount: |host, cx| host.ensure_db(cx).into(),
    },
    #[cfg(feature = "markdown")]
    markdown::DESCRIPTOR,
    ModuleDescriptor {
        id: "glint.requirements",
        home: Route::Requirements,
        split_fallback: Route::Agent(glint_agent::Page::Chat),
        window_title: None,
        register: |registry| registry.register(glint_req::NAVIGATION, |_| Route::Requirements),
        mount: |host, cx| host.ensure_req(cx).into(),
    },
    ModuleDescriptor {
        id: "glint.review",
        home: Route::Review,
        split_fallback: Route::Agent(glint_agent::Page::Chat),
        window_title: None,
        register: |registry| registry.register(glint_review::NAVIGATION, |_| Route::Review),
        mount: |host, cx| host.ensure_review(cx).into(),
    },
    ModuleDescriptor {
        id: "glint.web",
        home: Route::Web,
        split_fallback: Route::Agent(glint_agent::Page::Chat),
        window_title: None,
        register: |registry| registry.register(glint_web::NAVIGATION, |_| Route::Web),
        mount: |host, cx| host.ensure_web(cx).into(),
    },
    ModuleDescriptor {
        id: "glint.apps",
        home: Route::Apps,
        split_fallback: Route::Agent(glint_agent::Page::Chat),
        window_title: None,
        register: |registry| registry.register(glint_app::NAVIGATION, |_| Route::Apps),
        mount: |host, cx| host.ensure_apps(cx).into(),
    },
    ModuleDescriptor {
        id: "glint.plugins",
        home: Route::Plugins,
        split_fallback: Route::Agent(glint_agent::Page::Chat),
        window_title: None,
        register: |registry| registry.register(&[PLUGINS], std::convert::identity),
        mount: |host, cx| host.ensure_plugins(cx).into(),
    },
    ModuleDescriptor {
        id: "glint.settings",
        home: Route::Settings,
        split_fallback: Route::Agent(glint_agent::Page::Chat),
        window_title: None,
        register: |registry| registry.register(&[SETTINGS], std::convert::identity),
        mount: |host, cx| host.ensure_settings(cx).into(),
    },
];

const PLUGINS: glint_platform::NavEntry<Route> = glint_platform::NavEntry {
    id: "nav-plugins",
    icon: Icon::Puzzle,
    title: "插件管理",
    keywords: "plugins extensions registry marketplace 插件 扩展",
    shortcut_slot: Some(9),
    route: Route::Plugins,
    saved_id: "plugins",
    order: 190,
    toggleable: true,
};

const SETTINGS: glint_platform::NavEntry<Route> = glint_platform::NavEntry {
    id: "nav-settings",
    icon: Icon::Settings,
    title: "设置",
    keywords: "settings preferences config provider theme code review 审查 设置 偏好 模型 主题",
    shortcut_slot: None,
    route: Route::Settings,
    saved_id: "settings",
    order: 200,
    toggleable: false,
};

/// Business preloads are assembled here. The boot view only handles loading,
/// retry, and the transition to a ready window.
pub(super) struct Preloaded {
    api: glint_api::PreloadedWorkbench,
    agent: glint_agent::PreloadedAgent,
    plugins: glint_plugin_host::PreloadedPluginHost,
}

pub(super) fn preload(cx: &App) -> impl Future<Output = Result<Preloaded, String>> + use<> {
    let api_task = cx
        .background_executor()
        .spawn(async { glint_api::preload_workbench() });
    let agent_task = cx
        .background_executor()
        .spawn(async { glint_agent::preload_workspace() });
    let plugin_task = cx.background_executor().spawn(async {
        glint_plugin_host::preload(
            glint_api::bundled_plugins(),
            std::sync::Arc::new(glint_api::validate_plugin_manifest),
        )
    });

    async move {
        let api = api_task.await;
        let agent = agent_task.await;
        let plugins = plugin_task.await;
        Ok(Preloaded {
            api: api?,
            agent,
            plugins: plugins?,
        })
    }
}

impl Preloaded {
    pub(super) fn mount(
        self,
        state: state::WorkbenchStateFile,
        window: &mut Window,
        cx: &mut App,
    ) -> Entity<Workbench> {
        cx.new(|cx| {
            Workbench::from_preloaded(self.api, self.agent, self.plugins, state, window, cx)
        })
    }
}

pub(super) fn run() {
    if std::env::args().nth(1).as_deref() == Some("--glint-code-mode-worker") {
        glint_agent::run_code_mode_worker();
        return;
    }
    if glint_api::handle_background_command() {
        return;
    }
    let cwd = std::env::current_dir().unwrap_or_else(|_| std::path::PathBuf::from("."));
    let initial_md_files = match cli_open::parse_cli_args(std::env::args(), &cwd) {
        cli_open::CliAction::Help => {
            cli_open::print_help();
            return;
        }
        cli_open::CliAction::Version => {
            println!("Glint Workbench {}", env!("CARGO_PKG_VERSION"));
            return;
        }
        #[cfg(not(feature = "markdown"))]
        cli_open::CliAction::RegisterMd | cli_open::CliAction::UnregisterMd => {
            eprintln!("当前构建未启用 Markdown 编辑器，无法管理文件关联。");
            std::process::exit(2);
        }
        #[cfg(feature = "markdown")]
        cli_open::CliAction::RegisterMd => {
            match md_association::register_current_exe(true) {
                Ok(md_association::RegisterOutcome::Registered) => {
                    println!("已将 Glint Workbench 注册为 .md / .markdown 默认打开方式。");
                }
                Ok(md_association::RegisterOutcome::RegisteredNeedsUserChoice) => {
                    println!(
                        "已注册 Glint Workbench 文件关联，已打开 Windows 默认应用设置以便确认 .md 默认程序。"
                    );
                }
                Err(err) => {
                    eprintln!("{err}");
                    std::process::exit(1);
                }
            }
            return;
        }
        #[cfg(feature = "markdown")]
        cli_open::CliAction::UnregisterMd => {
            if let Err(err) = md_association::unregister_current_exe() {
                eprintln!("{err}");
                std::process::exit(1);
            }
            println!("已取消 Glint Workbench 的 .md / .markdown 文件关联。");
            return;
        }
        cli_open::CliAction::Launch { markdown_files } => {
            if !cfg!(feature = "markdown") && !markdown_files.is_empty() {
                eprintln!("当前构建未启用 Markdown 编辑器，无法打开文件。");
                std::process::exit(2);
            }
            markdown_files
        }
    };

    #[cfg(all(target_os = "windows", feature = "webview"))]
    if std::env::var_os("GPUI_DISABLE_DIRECT_COMPOSITION").is_none() {
        unsafe {
            std::env::set_var("GPUI_DISABLE_DIRECT_COMPOSITION", "1");
        }
    }

    glint_runtime::logging::init("glint-workbench");
    let ipc_endpoint = cli_open::ipc_endpoint_path();
    let _instance = match glint_api::workbench_guard() {
        Ok(Some(guard)) => guard,
        Ok(None) => {
            if cli_open::try_forward_to_running(&ipc_endpoint, &initial_md_files) {
                return;
            }
            tracing::warn!("api workspace lock already held by another instance");
            eprintln!("API 工作区已由 Glint API 或 Glint Workbench 打开。");
            return;
        }
        Err(error) => {
            tracing::error!(error = %error, "failed to acquire api workspace lock");
            eprintln!("无法锁定工作区：{error}");
            std::process::exit(1);
        }
    };
    let (_ipc_guard, ipc_tx, ipc_rx) = match cli_open::start_ipc_listener(ipc_endpoint) {
        Ok((guard, tx, rx)) => (Some(guard), Some(tx), Some(rx)),
        Err(error) => {
            tracing::warn!(error = %error, "failed to start single-instance open IPC");
            (None, None, None)
        }
    };
    // Validate the selected edition before creating any GPUI views.
    navigation::nav_entries();
    let app = gpui_platform::application().with_assets(GlintAssets);
    #[cfg(target_os = "macos")]
    app.on_reopen(glint_agent::macos_desktop::reopen);
    if let Some(tx) = ipc_tx.filter(|_| cfg!(feature = "markdown")) {
        app.on_open_urls(move |urls| {
            let cwd = std::env::current_dir().unwrap_or_else(|_| std::path::PathBuf::from("."));
            let paths: Vec<std::path::PathBuf> = urls
                .iter()
                .filter_map(|url| cli_open::normalize_cli_path(url, &cwd))
                .filter(|path| cli_open::is_markdown_path(path))
                .collect();
            if !paths.is_empty() {
                let _ = tx.send_blocking(paths);
            }
        });
    }
    app.run(move |cx: &mut App| {
        app_icon::install();
        cx.set_global(LaunchMarkdownQueue {
            initial: initial_md_files,
            rx: ipc_rx,
        });
        gpui_glint::desktop::install_appearance_preferences(cx);
        glint_api::initialize(cx);
        glint_agent::initialize(cx);
        #[cfg(feature = "markdown")]
        markdown::bind_workspace_keys(cx);
        bind_workbench_keys(cx);
        #[cfg(not(target_os = "macos"))]
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        #[cfg(target_os = "macos")]
        glint_agent::macos_desktop::install(
            cx,
            "Glint Workbench",
            open_workbench_window,
            |host, window, cx| host.ensure_ready_agent(window, cx),
            |host, cx| host.flush_before_close(None, cx),
        );
        #[cfg(not(target_os = "macos"))]
        open_workbench_window(cx);
        cx.activate(true);
    });
}

fn open_workbench_window(cx: &mut App) -> gpui::WindowHandle<WorkbenchHost> {
    let initial_theme = glint_agent::peek_active_theme();
    gpui_glint::desktop::set_active_theme(cx, initial_theme);
    let saved_state = state::load();
    let window_bounds = saved_state.resolve_window_bounds(cx);
    cx.open_window(
        WindowOptions {
            window_bounds: Some(window_bounds),
            window_min_size: Some(size(px(1100.), px(700.))),
            titlebar: Some(TitlebarOptions {
                title: Some("Glint Workbench".into()),
                appears_transparent: true,
                traffic_light_position: Some(point(px(16.), px(14.))),
            }),
            ..Default::default()
        },
        |window, cx| {
            let (initial_md_files, ipc_rx) = if cx.has_global::<LaunchMarkdownQueue>() {
                let queue = cx.global_mut::<LaunchMarkdownQueue>();
                (std::mem::take(&mut queue.initial), queue.rx.clone())
            } else {
                (Vec::new(), None)
            };
            let host = cx.new(|cx| {
                WorkbenchHost::new(initial_theme, initial_md_files, saved_state, window, cx)
            });
            let weak_close = host.downgrade();
            window.on_window_should_close(cx, move |window, cx| {
                weak_close
                    .update(cx, |host, cx| host.flush_before_close(Some(window), cx))
                    .unwrap_or(true)
            });
            if let Some(rx) = ipc_rx {
                let weak_host = host.downgrade();
                window
                    .spawn(cx, async move |cx| {
                        while let Ok(paths) = rx.recv().await {
                            let _ = cx.update(|window, cx| {
                                let _ = weak_host.update(cx, |host, cx| {
                                    host.open_markdown_files(paths, window, cx);
                                });
                            });
                        }
                    })
                    .detach();
            }
            host
        },
    )
    .expect("无法打开 Glint Workbench 窗口")
}
