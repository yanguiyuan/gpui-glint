//! Glint-owned DeepSeek Harness installation and local Web UI.
use super::*;
use std::{
    collections::VecDeque,
    io::{BufRead, BufReader},
    path::Path,
    process::{Child, Command, Stdio},
    sync::mpsc::{self, Receiver},
    time::{Duration, Instant},
};

pub(super) const ID: &str = "deepseek-harness";
pub(super) const URL: &str = "http://127.0.0.1:3080";
const MAX_LINES: usize = 120;
const VERSION: &str = "0.3.0-rc.5";

fn node_package() -> &'static str {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("macos", "aarch64") => "node-bin-darwin-arm64",
        ("macos", "x86_64") => "node-darwin-x64",
        ("windows", "x86_64") => "node-win-x64",
        ("windows", "aarch64") => "node-win-arm64",
        ("linux", "x86_64") => "node-linux-x64",
        ("linux", "aarch64") => "node-linux-arm64",
        _ => "",
    }
}

fn node(root: &Path) -> PathBuf {
    root.join("node_modules")
        .join(node_package())
        .join("bin")
        .join(if cfg!(windows) { "node.exe" } else { "node" })
}

fn cli(root: &Path) -> PathBuf {
    root.join("node_modules/@deepseek-ai/dsh/lib/bin.js")
}

fn installed(root: &Path) -> bool {
    root.join(".installed").is_file() && node(root).is_file() && cli(root).is_file()
}

fn install(root: &Path) -> Result<Command, String> {
    if node_package().is_empty() {
        return Err("当前平台暂不支持自动安装".into());
    }
    std::fs::create_dir_all(root).map_err(|e| format!("无法创建安装目录：{e}"))?;
    let mut paths: Vec<_> =
        std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()).collect();
    if let Some(home) = gpui_glint::paths::home_dir() {
        paths.extend(
            [
                ".local/share/mise/installs/node/latest/bin",
                ".volta/bin",
                ".local/bin",
            ]
            .map(|dir| home.join(dir)),
        );
    }
    if cfg!(unix) {
        paths.extend(["/opt/homebrew/bin".into(), "/usr/local/bin".into()]);
    }
    let npm = paths
        .iter()
        .map(|p| p.join(if cfg!(windows) { "npm.cmd" } else { "npm" }))
        .find(|p| p.is_absolute() && p.is_file())
        .ok_or("未找到 npm，请安装 Node.js 后重试")?;
    let mut cmd = Command::new(npm);
    cmd.current_dir(root)
        .env(
            "PATH",
            std::env::join_paths(paths).map_err(|e| e.to_string())?,
        )
        .env_remove("DEEPSEEK_API_KEY")
        .args([
            "install",
            "--prefix",
            ".",
            "--ignore-scripts",
            "--loglevel=silly",
            "--color=false",
            "--prefer-offline",
            "--no-audit",
            "--no-fund",
            "--before=2026-12-26T00:00:00Z",
        ])
        .arg(format!("{}@24.22.3", node_package()))
        .arg(format!("@deepseek-ai/dsh@{VERSION}"));
    Ok(cmd)
}

fn launch(root: &Path, key: &str) -> Result<Command, String> {
    let data = root.parent().unwrap().join("data");
    std::fs::create_dir_all(&data).map_err(|e| e.to_string())?;
    let mut cmd = Command::new(node(root));
    cmd.arg(cli(root))
        .args(["web", "--no-open", "--host", "127.0.0.1", "--port", "0"])
        .current_dir(&data)
        .env("DSH_HOME", &data);
    if !key.is_empty() {
        cmd.env("DEEPSEEK_API_KEY", key);
    }
    Ok(cmd)
}

// Only forward package information. Raw npm output can contain registry credentials,
// and the server prints its authenticated bootstrap URL to stdout.
enum Event {
    Log(String),
    Listening(String),
}

fn parse_line(line: &str, installing: bool) -> Option<Event> {
    if !installing {
        let url = line.trim().strip_prefix("dsh web: ")?;
        let (port, token) = url
            .strip_prefix("http://127.0.0.1:")?
            .split_once("/?token=")?;
        if port.parse::<u16>().ok()? == 0
            || token.is_empty()
            || !token
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
        {
            return None;
        }
        return Some(Event::Listening(url.into()));
    }
    let line = line.strip_prefix("npm ")?;
    let safe = |s: &str| {
        !s.is_empty()
            && s.len() <= 160
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"@/._-~^+".contains(&b))
    };
    let message = if let Some(spec) = line.strip_prefix("silly fetch manifest ") {
        if !safe(spec) {
            return None;
        }
        format!("解析依赖  {spec}")
    } else if let Some(download) = line.strip_prefix("http fetch GET ") {
        let mut fields = download.split_whitespace();
        let code = fields.next()?.parse::<u16>().ok()?;
        let url = fields.next()?.split(['?', '#']).next()?;
        let name = url
            .rsplit('/')
            .next()?
            .replace("%2f", "/")
            .replace("%2F", "/");
        if !safe(&name) {
            return None;
        }
        let action = if name.ends_with(".tgz") {
            "下载"
        } else {
            "查询"
        };
        format!("{action}  {code}  {name}")
    } else if let Some(code) = line
        .strip_prefix("error code ")
        .or_else(|| line.strip_prefix("ERR! code "))
    {
        if !safe(code) {
            return None;
        }
        format!("npm 错误  {code}")
    } else if let Some(pkg) = line.strip_prefix("silly tarball no local data for ") {
        let name = pkg.split("@http").next()?;
        if !safe(name) {
            return None;
        }
        format!("准备下载  {name}")
    } else {
        return None;
    };
    Some(Event::Log(message))
}

struct Process {
    child: Child,
    events: Receiver<Event>,
}

impl Drop for Process {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Process {
    fn spawn(mut cmd: Command, installing: bool) -> Result<Self, String> {
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x08000000);
        }
        let (reader, writer) = std::io::pipe().map_err(|e| e.to_string())?;
        let child = cmd
            .stdin(Stdio::null())
            .stdout(writer.try_clone().map_err(|e| e.to_string())?)
            .stderr(writer)
            .spawn()
            .map_err(|e| format!("无法运行安装程序或服务：{e}"))?;
        let (tx, events) = mpsc::sync_channel(512);
        std::thread::spawn(move || {
            for line in BufReader::new(reader).lines().map_while(Result::ok) {
                if let Some(event) = parse_line(&line, installing)
                    && tx.send(event).is_err()
                {
                    break;
                }
            }
        });
        Ok(Self { child, events })
    }
}

#[derive(Default)]
pub(super) struct Harness {
    task: Option<Task<()>>,
    process: Option<Process>,
    pub(super) login_url: Option<String>,
    status: Option<String>,
    elapsed: u64,
    pub(super) key: Option<Entity<TextEntry>>,
    lines: VecDeque<String>,
    scroll: gpui::ScrollHandle,
}

impl Harness {
    fn log(&mut self, line: String) {
        if self.lines.len() == MAX_LINES {
            self.lines.pop_front();
        }
        self.lines.push_back(line);
        if self.scroll.max_offset().y + self.scroll.offset().y <= px(2.) {
            self.scroll.scroll_to_bottom();
        }
    }

    pub(super) fn public_url(&self) -> Option<&str> {
        self.login_url
            .as_deref()?
            .split_once('?')
            .map(|(url, _)| url)
    }
}

impl WebWorkspace {
    fn harness_root(&self) -> PathBuf {
        self.config_path.with_file_name(ID).join(VERSION)
    }

    pub(super) fn stop_harness(&mut self, cx: &mut Context<Self>) {
        self.harness = Harness::default();
        #[cfg(all(feature = "webview", any(target_os = "macos", target_os = "windows")))]
        {
            if self.creating_app_id.as_deref() == Some(ID) {
                self._create_task = None;
                self.creating_app_id = None;
            }
            self.sessions.retain(|s| s.app_id != ID);
        }
        cx.notify();
    }

    fn start_harness(&mut self, cx: &mut Context<Self>) {
        if self.harness.task.is_some() {
            return;
        }
        let root = self.harness_root();
        let key = self
            .harness
            .key
            .take()
            .map(|k| k.read(cx).value().trim().to_owned())
            .unwrap_or_default();
        let needs_install = !installed(&root);
        self.harness.lines.clear();
        self.harness.scroll = gpui::ScrollHandle::new();
        self.harness.log(if needs_install {
            format!("准备安装  @deepseek-ai/dsh@{VERSION} · Node.js 24.22.3")
        } else {
            "已找到本地安装".into()
        });
        self.harness.status = Some(
            if needs_install {
                "正在安装 Harness 和 Node.js，首次下载可能需要几分钟…"
            } else {
                "正在启动本地服务…"
            }
            .into(),
        );
        self.harness.task = Some(cx.spawn(async move |weak, cx| {
            let result: Result<(), String> = async {
                for installing in [true, false] {
                    if installing && !needs_install {
                        continue;
                    }
                    let cmd = if installing {
                        install(&root)?
                    } else {
                        launch(&root, &key)?
                    };
                    let process = Process::spawn(cmd, installing)?;
                    weak.update(cx, |this, cx| {
                        if !installing {
                            this.harness.status = Some("正在启动本地服务…".into());
                            if needs_install {
                                this.harness.log("依赖安装完成".into());
                            }
                            this.harness.log("正在启动 Web UI，等待本机服务就绪".into());
                        }
                        this.harness.process = Some(process);
                        cx.notify();
                    })
                    .map_err(|e| e.to_string())?;
                    let start = Instant::now();
                    let mut running = false;
                    loop {
                        cx.background_executor()
                            .timer(Duration::from_millis(if running { 2000 } else { 300 }))
                            .await;
                        let exit = weak
                            .update(cx, |this, cx| {
                                let h = &mut this.harness;
                                let process = h.process.as_mut().ok_or("服务已取消")?;
                                let exit = process.child.try_wait().map_err(|e| e.to_string())?;
                                let batch: Vec<_> = process.events.try_iter().take(512).collect();
                                let elapsed = start.elapsed().as_secs();
                                if !batch.is_empty() || (!running && elapsed != h.elapsed) {
                                    h.elapsed = elapsed;
                                    cx.notify();
                                }
                                for event in batch {
                                    match event {
                                        Event::Log(line) => h.log(line),
                                        Event::Listening(url) => {
                                            h.login_url = Some(url);
                                            running = true;
                                            h.status = None;
                                        }
                                    }
                                }
                                Ok::<_, String>(exit)
                            })
                            .map_err(|e| e.to_string())??;
                        if let Some(code) = exit {
                            if installing
                                && code.success()
                                && cli(&root).is_file()
                                && node(&root).is_file()
                            {
                                std::fs::write(root.join(".installed"), VERSION)
                                    .map_err(|e| e.to_string())?;
                                break;
                            }
                            return Err(if installing {
                                format!("安装失败（{code}），请检查 npm 和网络后重试")
                            } else {
                                format!("Harness 服务已退出（{code}），请重新启动")
                            });
                        }
                        if running {
                            continue;
                        }
                        if start.elapsed() > Duration::from_secs(if installing { 900 } else { 60 })
                        {
                            return Err("安装或启动超时，请重试".into());
                        }
                    }
                }
                Ok(())
            }
            .await;
            if let Err(error) = result {
                let _ = weak.update(cx, |this, cx| {
                    let lines = std::mem::take(&mut this.harness.lines);
                    this.stop_harness(cx);
                    this.harness.lines = lines;
                    this.harness.scroll.scroll_to_bottom();
                    this.harness.status = Some(error);
                });
            }
        }));
        cx.notify();
    }

    pub(super) fn harness_panel(&mut self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let t = self.theme.tokens();
        let busy = self.harness.task.is_some();
        let mut panel = div()
            .min_w_0()
            .w_full()
            .max_w(px(520.))
            .max_h(gpui::relative(1.))
            .flex()
            .flex_col()
            .gap_3()
            .text_size(px(13.))
            .text_color(rgb(t.text_muted))
            .child(
                div()
                    .text_size(px(19.))
                    .text_color(rgb(t.text))
                    .child("DeepSeek Harness"),
            );
        if !busy && self.harness.login_url.is_none() {
            let theme = self.theme;
            let key = self.harness.key.get_or_insert_with(|| {
                cx.new(|cx| {
                    TextEntry::new(cx, "DeepSeek API Key（可选，仅本次启动）", "")
                        .masked(true)
                        .theme(theme)
                })
            });
            panel = panel
                .child("通过 npm 安装到 Glint 独立目录，仅监听本机 127.0.0.1。")
                .child(key.clone())
                .child("留空可使用 DEEPSEEK_API_KEY，或启动后在「设置 → 模型」中保存密钥。");
        }
        if let Some(mut message) = self.harness.status.clone() {
            if busy {
                let secs = self.harness.elapsed;
                message.push_str(&format!("  {:02}:{:02}", secs / 60, secs % 60));
            }
            panel = panel.child(
                div()
                    .when(!busy, |d| d.text_color(rgb(t.danger)))
                    .child(message),
            );
        }
        if busy && self.harness.login_url.is_none() {
            panel = panel.child(
                gpui_glint::components::IndeterminateProgressBar::new("harness-progress")
                    .theme(self.theme),
            );
        }
        if !self.harness.lines.is_empty() && self.harness.login_url.is_none() {
            panel = panel.child(
                div()
                    .id("harness-install-log")
                    .debug_selector(|| "harness-install-log".into())
                    .w_full()
                    .min_w_0()
                    .min_h_0()
                    .h(px(144.))
                    .p_2()
                    .rounded(px(7.))
                    .bg(rgb(t.surface_subtle))
                    .text_size(px(11.5))
                    .line_height(px(19.))
                    .overflow_y_scroll()
                    .track_scroll(&self.harness.scroll)
                    .children(
                        self.harness
                            .lines
                            .iter()
                            .map(|line| div().w_full().truncate().child(line.clone())),
                    ),
            );
        }
        let label = if self.harness.login_url.is_some() {
            "在浏览器中打开"
        } else if busy {
            "取消"
        } else if installed(&self.harness_root()) {
            "启动 Harness"
        } else {
            "一键安装并配置"
        };
        panel = panel.child(
            div().flex().child(
                Button::new(label)
                    .kind(ButtonKind::Primary)
                    .theme(self.theme)
                    .render()
                    .debug_selector(|| "harness-setup-action".into())
                    .on_click(cx.listener(|this, _, _, cx| {
                        if let Some(url) = &this.harness.login_url {
                            cx.open_url(url);
                        } else if this.harness.task.is_some() {
                            this.stop_harness(cx);
                        } else {
                            this.start_harness(cx);
                        }
                    })),
            ),
        );
        div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .p_6()
            .bg(rgb(t.surface))
            .child(panel)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preset_is_isolated_and_disables_injection() {
        let apps = WebAppSpec::builtin_presets();
        let app = apps.iter().find(|a| a.id == ID).unwrap();
        assert_eq!(app.url, URL);
        assert_eq!(app.profile, ProfileScope::Isolated(ID.into()));
        assert_eq!(app.tweak_policy, TweakPolicy::Disabled);
        assert!(apps.iter().any(|a| a.id == "deepseek"));
    }

    #[gpui::test]
    fn selecting_preset_shows_setup_without_starting_a_process(cx: &mut gpui::TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let (view, window) = cx.add_window_view(|_, cx| {
            WebWorkspace::new_with_paths(
                dir.path().join("apps.json"),
                dir.path().join("profiles"),
                None,
                cx,
            )
        });
        window.simulate_resize(gpui::size(px(680.), px(520.)));
        window.run_until_parked();
        let preset = window.debug_bounds("web-app-deepseek-harness").unwrap();
        window.simulate_click(preset.center(), Default::default());
        window.run_until_parked();
        let action = window.debug_bounds("harness-setup-action").unwrap();
        assert!(
            action.left() >= preset.right() && action.right() <= px(680.),
            "{action:?} {preset:?}"
        );
        view.update_in(window, |this, _, cx| {
            assert!(this.harness.task.is_none());
            this.harness
                .key
                .as_ref()
                .unwrap()
                .update(cx, |k, cx| k.set_value("sample-key", cx));
            this.persist_config();
            assert!(
                !std::fs::read_to_string(&this.config_path)
                    .unwrap()
                    .contains("sample-key")
            );
            this.harness.task = Some(cx.spawn(async |_, _| std::future::pending::<()>().await));
            this.harness.status = Some("正在安装".into());
            for i in 0..150 {
                this.harness.log(format!("下载 200 package-{i}.tgz"));
            }
            assert_eq!(this.harness.lines.len(), MAX_LINES);
            cx.notify();
        });
        window.run_until_parked();
        let log = window.debug_bounds("harness-install-log").unwrap();
        let cancel = window.debug_bounds("harness-setup-action").unwrap();
        assert!(log.size.height > px(50.) && log.bottom() <= cancel.top());
        assert!(cancel.bottom() < px(520.));
        window.simulate_click(cancel.center(), Default::default());
        window.run_until_parked();
        assert!(window.debug_bounds("harness-install-log").is_none());
        view.update_in(window, |this, _, _| assert!(this.harness.task.is_none()));
    }

    #[test]
    fn partial_install_is_not_reused() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        for file in [node(root), cli(root)] {
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, "").unwrap();
        }
        assert!(!installed(root));
        std::fs::write(root.join(".installed"), VERSION).unwrap();
        assert!(installed(root));
        std::fs::remove_file(cli(root)).unwrap();
        assert!(!installed(root));
    }

    #[test]
    fn logs_exclude_credentials_and_only_accept_local_login_links() {
        let line =
            "npm http fetch GET 200 https://user:pass@registry.example/pkg.tgz?token=secret 12ms";
        let Some(Event::Log(msg)) = parse_line(line, true) else {
            panic!()
        };
        assert_eq!(msg, "下载  200  pkg.tgz");
        assert!(parse_line("dsh web: http://example.org:1234/?token=abc", false).is_none());
        assert!(parse_line("dsh web: http://127.0.0.1:1234/?token=abc", true).is_none());
        assert!(matches!(
            parse_line("dsh web: http://127.0.0.1:1234/?token=abc", false),
            Some(Event::Listening(_))
        ));
    }

    #[test]
    #[ignore = "downloads Harness via npm and starts a local server"]
    fn install_start_and_stop() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join(VERSION);
        let mut installer = Process::spawn(install(&root).unwrap(), true).unwrap();
        assert!(installer.events.iter().count() > 0);
        assert!(installer.child.wait().unwrap().success());
        let cmd = launch(&root, "test-only").unwrap();
        assert!(!cmd.get_args().any(|a| a == "test-only"));
        let server = Process::spawn(cmd, false).unwrap();
        let Event::Listening(url) = server.events.recv_timeout(Duration::from_secs(60)).unwrap()
        else {
            panic!()
        };
        let addr = url
            .strip_prefix("http://")
            .unwrap()
            .split('/')
            .next()
            .unwrap();
        assert!(std::net::TcpStream::connect(addr).is_ok());
        drop(server);
        assert!(std::net::TcpStream::connect(addr).is_err());
    }
}
