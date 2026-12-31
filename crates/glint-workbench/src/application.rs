//! Application entry point and built-in module assembly.
use super::*;

#[cfg(feature = "markdown")]
pub(crate) mod markdown;

mod factories;
pub(crate) use factories::Services;
#[cfg(feature = "web")]
pub(crate) use factories::web_tweaks;
use glint_workbench_core::ViewFactory;

pub(crate) type ModuleDescriptor =
    glint_platform::FeatureDescriptor<Route, fn(&Services, ShellRenderer) -> ViewFactory>;
// Also defines the fallback order after moving a module to a separate window.
pub(crate) const MODULES: &[ModuleDescriptor] = &[
    #[cfg(feature = "agent")]
    ModuleDescriptor {
        id: "glint.agent",
        home: Route::Agent(glint_agent::Page::Chat),
        #[cfg(feature = "db")]
        split_fallback: Route::Db,
        #[cfg(not(feature = "db"))]
        split_fallback: Route::Settings,
        window_title: Some("Agent"),
        register: |registry| registry.register(glint_agent::NAVIGATION, Route::Agent),
        mount: factories::agent,
    },
    #[cfg(feature = "api")]
    ModuleDescriptor {
        id: "glint.api",
        home: Route::Api(glint_api::Page::Requests),
        #[cfg(feature = "agent")]
        split_fallback: Route::Agent(glint_agent::Page::Projects),
        #[cfg(not(feature = "agent"))]
        split_fallback: Route::Settings,
        window_title: Some("API 工作台"),
        register: |registry| registry.register(glint_api::NAVIGATION, Route::Api),
        mount: factories::api,
    },
    #[cfg(feature = "db")]
    ModuleDescriptor {
        id: "glint.db",
        home: Route::Db,
        #[cfg(feature = "agent")]
        split_fallback: Route::Agent(glint_agent::Page::Projects),
        #[cfg(not(feature = "agent"))]
        split_fallback: Route::Settings,
        window_title: None,
        register: |registry| registry.register(glint_db::NAVIGATION, |_| Route::Db),
        mount: factories::db,
    },
    #[cfg(feature = "markdown")]
    markdown::DESCRIPTOR,
    #[cfg(feature = "req")]
    ModuleDescriptor {
        id: "glint.requirements",
        home: Route::Requirements,
        #[cfg(feature = "agent")]
        split_fallback: Route::Agent(glint_agent::Page::Chat),
        #[cfg(not(feature = "agent"))]
        split_fallback: Route::Settings,
        window_title: None,
        register: |registry| registry.register(glint_req::NAVIGATION, |_| Route::Requirements),
        mount: factories::req,
    },
    #[cfg(feature = "review")]
    ModuleDescriptor {
        id: "glint.review",
        home: Route::Review,
        #[cfg(feature = "agent")]
        split_fallback: Route::Agent(glint_agent::Page::Chat),
        #[cfg(not(feature = "agent"))]
        split_fallback: Route::Settings,
        window_title: None,
        register: |registry| registry.register(glint_review::NAVIGATION, |_| Route::Review),
        mount: factories::review,
    },
    #[cfg(feature = "web")]
    ModuleDescriptor {
        id: "glint.web",
        home: Route::Web,
        #[cfg(feature = "agent")]
        split_fallback: Route::Agent(glint_agent::Page::Chat),
        #[cfg(not(feature = "agent"))]
        split_fallback: Route::Settings,
        window_title: None,
        register: |registry| registry.register(glint_web::NAVIGATION, |_| Route::Web),
        mount: factories::web,
    },
    #[cfg(feature = "apps")]
    ModuleDescriptor {
        id: "glint.apps",
        home: Route::Apps,
        #[cfg(feature = "agent")]
        split_fallback: Route::Agent(glint_agent::Page::Chat),
        #[cfg(not(feature = "agent"))]
        split_fallback: Route::Settings,
        window_title: None,
        register: |registry| registry.register(glint_app::NAVIGATION, |_| Route::Apps),
        mount: factories::apps,
    },
    #[cfg(all(feature = "vault", not(feature = "api")))]
    ModuleDescriptor {
        id: "glint.vault",
        home: Route::Vault,
        split_fallback: Route::Settings,
        window_title: Some("密码箱"),
        register: |registry| registry.register(&[VAULT], std::convert::identity),
        mount: factories::vault,
    },
    ModuleDescriptor {
        id: "glint.plugins",
        home: Route::Plugins,
        #[cfg(feature = "agent")]
        split_fallback: Route::Agent(glint_agent::Page::Chat),
        #[cfg(not(feature = "agent"))]
        split_fallback: Route::Settings,
        window_title: None,
        register: |registry| registry.register(&[PLUGINS], std::convert::identity),
        mount: factories::plugins,
    },
    ModuleDescriptor {
        id: "glint.settings",
        home: Route::Settings,
        #[cfg(feature = "agent")]
        split_fallback: Route::Agent(glint_agent::Page::Chat),
        #[cfg(not(feature = "agent"))]
        split_fallback: Route::Plugins,
        window_title: None,
        register: |registry| registry.register(&[SETTINGS], std::convert::identity),
        mount: factories::settings,
    },
];

#[cfg(all(feature = "vault", not(feature = "api")))]
const VAULT: glint_platform::NavEntry<Route> = glint_platform::NavEntry {
    id: "nav-vault",
    icon: Icon::Key,
    title: "密码箱",
    keywords: "vault password secret 密码 凭据",
    shortcut_slot: Some(8),
    route: Route::Vault,
    saved_id: "vault",
    order: 180,
    toggleable: true,
};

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
    #[cfg(feature = "api")]
    pub(super) api: glint_api::PreloadedWorkbench,
    #[cfg(feature = "agent")]
    pub(super) agent: glint_agent::PreloadedAgent,
    pub(super) plugins: glint_plugin_host::PreloadedPluginHost,
}

pub(super) fn preload(cx: &App) -> impl Future<Output = Result<Preloaded, String>> + use<> {
    #[cfg(feature = "api")]
    let api_task = cx
        .background_executor()
        .spawn(async { glint_api::preload_workbench() });
    #[cfg(feature = "agent")]
    let agent_task = cx
        .background_executor()
        .spawn(async { glint_agent::preload_workspace() });
    let plugin_task = cx.background_executor().spawn(async {
        #[cfg(feature = "api")]
        let res = glint_plugin_host::preload(
            glint_api::bundled_plugins(),
            std::sync::Arc::new(glint_api::validate_plugin_manifest),
        );
        #[cfg(not(feature = "api"))]
        let res = glint_plugin_host::preload(Vec::new(), std::sync::Arc::new(|_| Ok(())));
        res
    });

    async move {
        #[cfg(feature = "api")]
        let api = api_task.await;
        #[cfg(feature = "agent")]
        let agent = agent_task.await;
        let plugins = plugin_task.await;
        Ok(Preloaded {
            #[cfg(feature = "api")]
            api: api?,
            #[cfg(feature = "agent")]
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
        cx.new(|cx| Workbench::from_preloaded(self, state, window, cx))
    }
}

pub(super) fn run() {
    #[cfg(feature = "agent")]
    if std::env::args().nth(1).as_deref() == Some("--glint-code-mode-worker") {
        glint_agent::run_code_mode_worker();
        return;
    }
    #[cfg(feature = "api")]
    {
        let handled = if cfg!(glint_api_product) {
            glint_api::handle_product_command()
        } else {
            glint_api::handle_background_command()
        };
        if handled {
            return;
        }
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
    #[cfg(feature = "api")]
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
    #[cfg(all(target_os = "macos", feature = "agent"))]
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
        #[cfg(feature = "api")]
        glint_api::initialize(cx);
        #[cfg(feature = "agent")]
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
        #[cfg(all(target_os = "macos", feature = "agent"))]
        glint_agent::macos_desktop::install(
            cx,
            "Glint Workbench",
            open_workbench_window,
            |host, window, cx| host.ensure_ready_agent(window, cx),
            |host, cx| host.flush_before_close(None, cx),
        );
        #[cfg(not(all(target_os = "macos", feature = "agent")))]
        open_workbench_window(cx);
        cx.activate(true);
    });
}

fn open_workbench_window(cx: &mut App) -> gpui::WindowHandle<WorkbenchHost> {
    #[cfg(feature = "agent")]
    let initial_theme = glint_agent::peek_active_theme();
    #[cfg(not(feature = "agent"))]
    let initial_theme = ThemePreset::default();
    gpui_glint::desktop::set_active_theme(cx, initial_theme);
    let saved_state = state::load();
    let window_bounds = saved_state.resolve_window_bounds(cx);
    cx.open_window(
        WindowOptions {
            window_bounds: Some(window_bounds),
            window_min_size: Some(size(px(1100.), px(700.))),
            titlebar: Some(TitlebarOptions {
                title: Some(env!("GLINT_PRODUCT_NAME").into()),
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
