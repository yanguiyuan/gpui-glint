//! Language server and external formatter configuration and execution runtime.

use crate::go_definition::Server;
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

pub const DEFAULTS: &str = r#"{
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

/// Read-only summary of a single resolved extension entry in [`Tools`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToolSummary {
    pub extension: String,
    pub language_id: Option<String>,
    pub server: Option<Vec<String>>,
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
pub struct Tools(BTreeMap<String, Entry>);

impl Default for Tools {
    fn default() -> Self {
        Self(serde_json::from_str(DEFAULTS).unwrap())
    }
}

impl Tools {
    pub fn with_plugins(plugin_tools: &[PluginLanguageTool]) -> Self {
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

    pub fn parse(text: &str) -> Result<Self, String> {
        Self::parse_with_plugins(text, &[])
    }

    pub fn parse_with_plugins(
        text: &str,
        plugin_tools: &[PluginLanguageTool],
    ) -> Result<Self, String> {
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

    pub fn summaries(&self) -> Vec<ToolSummary> {
        self.0
            .iter()
            .map(|(extension, entry)| ToolSummary {
                extension: extension.clone(),
                language_id: entry.language_id.clone(),
                server: entry.server.clone(),
                formatter: entry.formatter.clone(),
            })
            .collect()
    }
}

pub async fn format(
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
