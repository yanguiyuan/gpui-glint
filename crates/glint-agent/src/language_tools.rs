use super::*;
use crate::go_definition::Server;
use gpui_glint::components::CodeCard;
use std::{collections::BTreeMap, path::Path, process::Stdio, time::Duration};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const DEFAULTS: &str = r#"{
  "go": {
    "server": ["gopls", "serve"],
    "formatter": ["gofmt"]
  },
  "rs": {
    "languageId": "rust",
    "server": ["rust-analyzer"],
    "formatter": ["rustfmt", "--edition", "2024", "--emit", "stdout"]
  }
}"#;

/// Language server / formatter entry supplied by an enabled host plugin.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PluginLanguageTool {
    pub language: String,
    pub extensions: Vec<String>,
    pub command: Vec<String>,
    pub formatter: Option<Vec<String>>,
}

#[derive(Clone, serde::Deserialize, Default)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Entry {
    language_id: Option<String>,
    server: Option<Vec<String>>,
    formatter: Option<Vec<String>>,
}

#[derive(Clone)]
pub(super) struct Tools(BTreeMap<String, Entry>);

impl Default for Tools {
    fn default() -> Self {
        Self(serde_json::from_str(DEFAULTS).unwrap())
    }
}

impl Tools {
    fn with_plugins(plugin_tools: &[PluginLanguageTool]) -> Self {
        let mut tools = Self::default();
        for plugin in plugin_tools {
            if plugin.command.is_empty() && plugin.formatter.is_none() {
                continue;
            }
            for extension in &plugin.extensions {
                let ext = extension.to_ascii_lowercase();
                let current = tools.0.entry(ext).or_default();
                if !plugin.language.is_empty() {
                    current.language_id = Some(plugin.language.clone());
                }
                if !plugin.command.is_empty() {
                    current.server = Some(plugin.command.clone());
                }
                if let Some(formatter) = &plugin.formatter {
                    current.formatter = Some(formatter.clone());
                }
            }
        }
        tools
    }

    fn parse(text: &str) -> Result<Self, String> {
        Self::parse_with_plugins(text, &[])
    }

    fn parse_with_plugins(text: &str, plugin_tools: &[PluginLanguageTool]) -> Result<Self, String> {
        if text.len() > 256 * 1024 {
            return Err("配置不能超过 256 KB".into());
        }
        let entries: BTreeMap<String, Entry> =
            serde_json::from_str(text).map_err(|error| error.to_string())?;
        let mut tools = Self::with_plugins(plugin_tools);
        for (extension, entry) in entries {
            if extension.is_empty()
                || !extension.bytes().all(|byte| {
                    byte.is_ascii_lowercase() || byte.is_ascii_digit() || b"_+-".contains(&byte)
                })
            {
                return Err(format!("扩展名应小写且不含点：{extension}"));
            }
            if entry
                .language_id
                .as_ref()
                .is_some_and(|id| id.trim().is_empty())
            {
                return Err(format!("{extension} 的 languageId 不能为空"));
            }
            for command in [&entry.server, &entry.formatter].into_iter().flatten() {
                if command.first().is_some_and(|name| {
                    name.trim().is_empty()
                        || (!Path::new(name).is_absolute() && name.contains(['/', '\\']))
                }) || command.iter().any(|arg| arg.contains('\0'))
                {
                    return Err(format!("{extension} 的命令无效"));
                }
            }
            let current = tools.0.entry(extension).or_default();
            if entry.language_id.is_some() {
                current.language_id = entry.language_id;
            }
            if entry.server.is_some() {
                current.server = entry.server;
            }
            if entry.formatter.is_some() {
                current.formatter = entry.formatter;
            }
        }
        Ok(tools)
    }

    pub fn server(&self, path: &Path) -> Option<Server> {
        self.server_for_extension(&path.extension()?.to_str()?.to_ascii_lowercase())
    }

    pub fn server_for_extension(&self, extension: &str) -> Option<Server> {
        let (extension, entry) = self.0.get_key_value(extension)?;
        let command = entry.server.as_ref().filter(|args| !args.is_empty())?;
        Some(Server {
            extension: extension.clone(),
            language: entry
                .language_id
                .clone()
                .unwrap_or_else(|| extension.clone()),
            command: command.clone(),
        })
    }

    pub fn formatter(&self, path: &Path) -> Option<&[String]> {
        self.0
            .get(&path.extension()?.to_str()?.to_ascii_lowercase())?
            .formatter
            .as_deref()
    }
}

pub(super) async fn format(
    command: Vec<String>,
    root: PathBuf,
    path: String,
    source: String,
) -> Result<String, String> {
    let (program, args) = command.split_first().ok_or("格式化已禁用")?;
    let mut child = crate::child_process::async_command(program)
        .args(args.iter().map(|arg| arg.replace("{file}", &path)))
        .current_dir(root)
        .kill_on_drop(true)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| format!("无法启动 {program}：{error}"))?;
    let mut input = child.stdin.take().unwrap();
    let mut output = child.stdout.take().unwrap().take(2 * 1024 * 1024 + 1);
    let mut errors = child.stderr.take().unwrap().take(4097);
    let mut bytes = Vec::new();
    let mut detail = Vec::new();
    tokio::time::timeout(Duration::from_secs(15), async {
        let write = async {
            let result = input.write_all(source.as_bytes()).await;
            drop(input);
            result
        };
        let (written, read, logged) = tokio::join!(
            write,
            output.read_to_end(&mut bytes),
            errors.read_to_end(&mut detail)
        );
        read.map_err(|error| error.to_string())?;
        logged.map_err(|error| error.to_string())?;
        if bytes.len() > 2 * 1024 * 1024 || detail.len() > 4096 {
            return Err("格式化工具输出过大".into());
        }
        let status = child.wait().await.map_err(|error| error.to_string())?;
        if !status.success() {
            return Err(format!(
                "{program} ({status})：{}",
                String::from_utf8_lossy(&detail).trim()
            ));
        }
        written.map_err(|error| error.to_string())?;
        let text = String::from_utf8(bytes).map_err(|_| "格式化结果不是 UTF-8")?;
        if text.trim().is_empty() && !source.trim().is_empty() {
            return Err("格式化工具未返回内容".into());
        }
        Ok(text)
    })
    .await
    .map_err(|_| "格式化超时".to_string())?
}

pub(super) struct State {
    editor: Entity<CodeCard>,
    saved: Option<String>,
    notice: Option<String>,
    plugin_tools: Vec<PluginLanguageTool>,
}

impl State {
    pub(super) fn load(anchor: &Path, cx: &mut Context<AgentWorkspace>) -> (Self, Tools) {
        let result = crate::atomic_file::current(&anchor.with_file_name("language-tools.json"));
        let saved = result.as_ref().ok().cloned().flatten();
        let text = saved.as_deref().unwrap_or(DEFAULTS);
        let parsed = result.and_then(|_| Tools::parse(text));
        let notice = parsed
            .as_ref()
            .err()
            .map(|error| format!("已使用默认配置：{error}"));
        let editor = cx.new(|cx| {
            CodeCard::new(cx, "json", text.to_owned())
                .viewport()
                .show_header(false)
        });
        (
            Self {
                editor,
                saved,
                notice,
                plugin_tools: Vec::new(),
            },
            parsed.unwrap_or_default(),
        )
    }

    pub(super) fn set_plugin_tools(&mut self, plugin_tools: Vec<PluginLanguageTool>) -> Tools {
        self.plugin_tools = plugin_tools;
        let text = self.saved.as_deref().unwrap_or(DEFAULTS);
        Tools::parse_with_plugins(text, &self.plugin_tools)
            .unwrap_or_else(|_| Tools::with_plugins(&self.plugin_tools))
    }

    fn save(&mut self, anchor: &Path, cx: &App) -> Result<Tools, String> {
        let text = self.editor.read(cx).content();
        let tools = Tools::parse_with_plugins(text, &self.plugin_tools)?;
        let path = anchor.with_file_name("language-tools.json");
        let parent = path.parent().ok_or("数据目录不可用")?;
        std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
        let path = parent
            .canonicalize()
            .map_err(|error| error.to_string())?
            .join("language-tools.json");
        crate::atomic_file::replace(&path, self.saved.as_deref(), text)?;
        self.saved = Some(text.to_owned());
        Ok(tools)
    }
}

impl AgentWorkspace {
    pub(super) fn language_tool_settings(&self, cx: &mut Context<Self>) -> gpui::Div {
        let palette = self.theme.palette();
        self.language_tools
            .editor
            .update(cx, |editor, cx| editor.set_theme(self.theme, cx));
        div().flex().flex_col().gap_3()
            .child("按小写扩展名配置本地项目。server 用于跳转定义，formatter 从标准输入读取并向标准输出写回。")
            .child(div().text_color(rgb(palette.text_muted)).child("数组首项为程序，之后为参数。省略沿用默认值，[] 禁用。打开文件会启动对应服务，请只配置可信程序。"))
            .child(div().text_size(px(12.)).child(r#"示例："js": {"languageId":"javascript", "server":["typescript-language-server","--stdio"], "formatter":["prettier","--stdin-filepath","{file}"]}"#))
            .child(div().h(px(340.)).w_full().child(self.language_tools.editor.clone()))
            .child(div().flex().items_center().gap_2()
                .child(Button::new("保存并应用").theme(self.theme).render().id("save-language-tools").debug_selector(|| "save-language-tools".into()).on_click(cx.listener(|this, _, _, cx| {
                    this.language_tools.notice = Some(match this.language_tools.save(&this.path, cx) {
                        Ok(tools) => {
                            this.for_each_project_files(|files, cx| {
                                files.update(cx, |files, cx| files.set_language_tools(tools.clone(), cx));
                            }, cx);
                            "已应用到本地项目".into()
                        }
                        Err(error) => format!("保存失败：{error}"),
                    });
                    cx.notify();
                })))
                .child(Button::new("恢复默认").kind(ButtonKind::Plain).theme(self.theme).render().id("reset-language-tools").on_click(cx.listener(|this, _, _, cx| {
                    this.language_tools.editor.update(cx, |editor, cx| editor.set_content(DEFAULTS, cx));
                    this.language_tools.notice = Some("保存后生效".into());
                    cx.notify();
                }))))
            .children(self.language_tools.notice.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overrides_merge_with_defaults_and_allow_explicit_disable() {
        let tools = Tools::parse(r#"{"rs":{"server":[]},"go":{"formatter":[]},"js":{"languageId":"javascript","server":["ts-ls","--stdio"]}}"#).unwrap();
        assert!(tools.server(Path::new("lib.rs")).is_none());
        assert_eq!(tools.formatter(Path::new("lib.rs")).unwrap()[0], "rustfmt");
        assert_eq!(
            tools.server(Path::new("main.go")).unwrap().command,
            ["gopls", "serve"]
        );
        assert!(tools.formatter(Path::new("main.go")).unwrap().is_empty());
        assert_eq!(
            tools.server(Path::new("app.JS")).unwrap().language,
            "javascript"
        );
        assert!(tools.formatter(Path::new("input.json")).is_none());
        for invalid in [
            r#"{".js":{}}"#,
            r#"{"js":{"format":[]}}"#,
            r#"{"js":{"server":[" "]}}"#,
            r#"{"js":{"server":["./local"]}}"#,
        ] {
            assert!(Tools::parse(invalid).is_err());
        }
    }

    #[test]
    fn plugin_language_tools_merge_below_user_overrides() {
        let plugins = vec![PluginLanguageTool {
            language: "xidl".into(),
            extensions: vec!["xidl".into()],
            command: vec!["node".into(), "server.js".into()],
            formatter: None,
        }];
        let merged = Tools::parse_with_plugins(DEFAULTS, &plugins).unwrap();
        let xidl = merged.server(Path::new("service.xidl")).unwrap();
        assert_eq!(xidl.language, "xidl");
        assert_eq!(xidl.command, ["node", "server.js"]);

        let disabled = Tools::parse_with_plugins(r#"{"xidl":{"server":[]}}"#, &plugins).unwrap();
        assert!(disabled.server(Path::new("service.xidl")).is_none());
    }

    #[gpui::test]
    fn settings_save_valid_json_only(cx: &mut gpui::TestAppContext) {
        cx.executor().allow_parking();
        let directory = tempfile::tempdir().unwrap();
        let anchor = directory.path().join("sessions.json");
        std::fs::write(
            directory.path().join("providers.json"),
            r#"{"providers":[],"active":null,"active_model":""}"#,
        )
        .unwrap();
        let (host, window) = cx.add_window_view(|_, cx| {
            let mut host = AgentWorkspace::with_path(anchor.clone(), cx);
            host.page = crate::Page::Settings;
            host.provider_settings.section = provider_ui::Section::LanguageTools;
            host
        });
        window.simulate_resize(size(px(1440.), px(1100.)));
        window.run_until_parked();
        let config = r#"{"py":{"formatter":["black","-"]}}"#;
        for text in [config, "{"] {
            host.update(window, |host, cx| {
                host.language_tools
                    .editor
                    .update(cx, |editor, cx| editor.set_content(text, cx))
            });
            window.run_until_parked();
            let button = window.debug_bounds("save-language-tools").unwrap();
            window.simulate_click(button.center(), gpui::Modifiers::default());
            window.run_until_parked();
            assert_eq!(
                std::fs::read_to_string(directory.path().join("language-tools.json")).unwrap(),
                config
            );
        }
        host.update(window, |_, cx| {
            let (_, restored) = State::load(&anchor, cx);
            assert_eq!(
                restored.formatter(Path::new("app.py")).unwrap(),
                ["black", "-"]
            );
        });
    }

    #[cfg(unix)]
    #[gpui::test]
    fn formatter_menu_updates_an_open_file_without_saving(cx: &mut gpui::TestAppContext) {
        cx.executor().allow_parking();
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().canonicalize().unwrap();
        let path = root.join("sample.foo");
        std::fs::write(&path, "hello").unwrap();
        let (files, window) = cx.add_window_view(|_, cx| project_files::ProjectFiles::new(cx));
        window.simulate_resize(size(px(1200.), px(800.)));
        files.update(window, |files, cx| {
            files.set_root(root, cx);
            files.open_at(path.to_string_lossy().into_owned(), None, cx);
        });
        window.run_until_parked();
        files.update(window, |files, cx| {
            let tools = Tools::parse(r#"{"foo":{"formatter":["tr","a-z","A-Z"]}}"#).unwrap();
            files.set_language_tools(tools, cx);
        });
        window.run_until_parked();
        let bounds = window.debug_bounds("project-file-preview").unwrap();
        window.simulate_mouse_down(
            gpui::point(bounds.left() + px(120.), bounds.top() + px(60.)),
            gpui::MouseButton::Right,
            Default::default(),
        );
        window.run_until_parked();
        let button = window.debug_bounds("code-card-format").unwrap();
        window.simulate_click(button.center(), Default::default());
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        loop {
            window.run_until_parked();
            if window.debug_bounds("project-file-save").is_some() {
                break;
            }
            assert!(std::time::Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(std::fs::read_to_string(path).unwrap(), "hello");
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn formatter_pipes_source_and_rejects_empty_or_failed_output() {
        let directory = tempfile::tempdir().unwrap();
        let run = |script: &str| {
            format(
                vec![
                    "/bin/sh".into(),
                    "-c".into(),
                    script.into(),
                    "tool".into(),
                    "{file}".into(),
                ],
                directory.path().to_owned(),
                "a b.js".into(),
                "hello".into(),
            )
        };
        assert_eq!(
            run(r#"cat; printf '%s' "$1""#).await.unwrap(),
            "helloa b.js"
        );
        assert!(run("cat >/dev/null").await.is_err());
        assert!(
            run("echo invalid >&2; exit 1")
                .await
                .unwrap_err()
                .contains("invalid")
        );
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn configured_stdio_server_receives_language_and_resolves_definition() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().canonicalize().unwrap();
        let file = root.join("app.foo");
        std::fs::write(&file, "hello").unwrap();
        let script = r#"
import json, sys
stream = sys.stdin.buffer
while True:
    length = int(stream.readline().split(b':')[1])
    assert stream.readline() == b'\r\n'
    message = json.loads(stream.read(length))
    if message['method'] == 'textDocument/didOpen':
        doc = message['params']['textDocument']
        assert doc['languageId'] == 'example' and doc['text'] == 'hello'
    if 'id' in message:
        result = {} if message['method'] == 'initialize' else {'uri':doc['uri'], 'range':{'start':{'line':0}}}
        if message['method'] == 'textDocument/references':
            assert message['params']['context']['includeDeclaration'] is False
            result = [{'uri':doc['uri'], 'range':{'start':{'line':0,'character':0},'end':{'line':0,'character':5}}}]
        body = json.dumps({'jsonrpc':'2.0','id':message['id'],'result':result})
        sys.stdout.write(f'Content-Length: {len(body)}\r\n\r\n{body}')
        sys.stdout.flush()
"#;
        let config =
            serde_json::json!({"foo":{"languageId":"example","server":["python3","-c",script]}});
        let server = Tools::parse(&config.to_string())
            .unwrap()
            .server(&file)
            .unwrap();
        let session =
            crate::go_definition::GoDefinitions::start(server, root.clone(), file.clone()).unwrap();
        let path = file.to_string_lossy().into_owned();
        let job = session.lookup(path.clone(), "hello".into(), 1).unwrap();
        assert_eq!(
            tokio::time::timeout(Duration::from_secs(8), job.result())
                .await
                .unwrap()
                .unwrap(),
            (path.clone(), 1)
        );
        let job = session.references(path, "hello".into(), 1, root).unwrap();
        let result = tokio::time::timeout(Duration::from_secs(8), job.result())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(result.matches.len(), 1);
        assert_eq!(result.matches[0].path, "app.foo");
        assert_eq!(result.matches[0].match_range, Some(0..5));
    }
}
