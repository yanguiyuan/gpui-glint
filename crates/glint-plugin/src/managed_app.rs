//! Declarative app.managed plugin contributions.
use crate::{Contribution, PluginError};
use serde::Deserialize;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ManagedApp {
    pub winget: Option<String>,
    pub title: String,
    pub tool: String,
    pub plugin_id: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ManagedAppSpec {
    pub winget: Option<String>,
    pub tool: String,
}

impl ManagedAppSpec {
    pub fn parse(c: &Contribution) -> Result<Self, PluginError> {
        let invalid = || PluginError("请使用 mise 工具短名和可选的 WinGet 包 ID".into());
        let spec: Self =
            serde_json::from_value(c.data.clone().ok_or_else(invalid)?).map_err(|_| invalid())?;
        if !c.hook.is_empty()
            || !spec
                .tool
                .starts_with(|ch: char| ch.is_ascii_lowercase() || ch.is_ascii_digit())
            || spec.winget.as_ref().is_some_and(|id| {
                id.len() > 128
                    || !id.contains('.')
                    || id.split('.').any(|part| {
                        !part.starts_with(|c: char| c.is_ascii_alphanumeric())
                            || !part
                                .bytes()
                                .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
                    })
            })
            || spec.tool.len() > 64
            || !spec
                .tool
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"-_".contains(&b))
        {
            return Err(invalid());
        }
        Ok(spec)
    }
}
