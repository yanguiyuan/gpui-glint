//! Workbench resource opener registry wiring `ResourceId` URIs to routes and modules.

use crate::navigation::Route;
use crate::state;
use glint_platform::resource::{OpenerRegistry, ResourceId};
use glint_platform::workspace::WorkspaceId;
use std::path::PathBuf;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum OpenRouteAction {
    Navigate(Route),
    #[cfg(feature = "markdown")]
    OpenMarkdownFile(PathBuf),
    OpenApiRequest {
        workspace: WorkspaceId,
        request_id: String,
    },
    OpenApiEnvironment {
        workspace: WorkspaceId,
        env_id: String,
    },
    OpenDbQuery {
        workspace: WorkspaceId,
        connection_id: String,
        query_id: String,
    },
    OpenDbTable {
        workspace: WorkspaceId,
        connection_id: String,
        table_name: String,
    },
    OpenWebBrowser {
        workspace: WorkspaceId,
        session_id: String,
    },
    OpenIdeFile {
        workspace: WorkspaceId,
        path: String,
        line: Option<u32>,
        column: Option<u32>,
    },
    OpenAgentSession {
        workspace: WorkspaceId,
        session_id: String,
    },
    OpenVault {
        workspace: WorkspaceId,
        entry_id: Option<String>,
    },
    OpenPlugins {
        plugin_id: Option<String>,
    },
    OpenSettings {
        section_id: Option<String>,
    },
}

fn decode_file_uri(uri: &str) -> Result<PathBuf, String> {
    let rest = uri
        .strip_prefix("file://")
        .ok_or_else(|| format!("not a file URI: {uri:?}"))?;
    let path_str = if cfg!(target_os = "windows") {
        // Strip leading slash before Windows drive letters like `/D:/foo/bar.md`.
        if rest.starts_with('/') && rest.as_bytes().get(2) == Some(&b':') {
            &rest[1..]
        } else {
            rest
        }
    } else {
        rest
    };
    if path_str.is_empty() {
        return Err("empty file path".into());
    }
    Ok(PathBuf::from(path_str))
}

fn split_exact<const N: usize>(input: &str, sep: char) -> Option<[&str; N]> {
    let mut parts = input.split(sep);
    let mut out = [""; N];
    for slot in &mut out {
        *slot = parts.next()?;
    }
    if parts.next().is_some() {
        return None;
    }
    Some(out)
}

impl TryFrom<&ResourceId> for OpenRouteAction {
    type Error = String;

    fn try_from(resource: &ResourceId) -> Result<Self, Self::Error> {
        let uri = resource.as_str();
        if uri.starts_with("file://") {
            let path = decode_file_uri(uri)?;
            #[cfg(feature = "markdown")]
            if crate::cli_open::is_markdown_path(&path) {
                return Ok(Self::OpenMarkdownFile(path));
            }
            return Err(format!(
                "no registered file opener for {}",
                gpui_glint::paths::display_path(&path)
            ));
        }

        if let Some(rest) = uri.strip_prefix("glint://api/workspaces/") {
            let Some([ws, kind, id]) = split_exact::<3>(rest, '/') else {
                return Err(format!("malformed API resource URI: {uri}"));
            };
            if id.is_empty() {
                return Err(format!("malformed API resource URI: {uri}"));
            }
            let workspace = ws.parse::<WorkspaceId>()?;
            return match kind {
                "requests" => Ok(Self::OpenApiRequest {
                    workspace,
                    request_id: id.to_owned(),
                }),
                "environments" => Ok(Self::OpenApiEnvironment {
                    workspace,
                    env_id: id.to_owned(),
                }),
                other => Err(format!("unsupported API resource kind: {other:?}")),
            };
        }

        if let Some(rest) = uri.strip_prefix("glint://db/workspaces/") {
            let Some([ws, "connections", conn, kind, target]) = split_exact::<5>(rest, '/') else {
                return Err(format!("malformed DB resource URI: {uri}"));
            };
            if conn.is_empty() || target.is_empty() {
                return Err(format!("malformed DB resource URI: {uri}"));
            }
            let workspace = ws.parse::<WorkspaceId>()?;
            let connection_id = conn.to_owned();
            return match kind {
                "queries" => Ok(Self::OpenDbQuery {
                    workspace,
                    connection_id,
                    query_id: target.to_owned(),
                }),
                "tables" => Ok(Self::OpenDbTable {
                    workspace,
                    connection_id,
                    table_name: target.to_owned(),
                }),
                other => Err(format!("unsupported DB resource kind: {other:?}")),
            };
        }

        if let Some(rest) = uri.strip_prefix("glint://web/workspaces/") {
            let Some([ws, "sessions", session_id]) = split_exact::<3>(rest, '/') else {
                return Err(format!("malformed Web resource URI: {uri}"));
            };
            if session_id.is_empty() {
                return Err(format!("malformed Web resource URI: {uri}"));
            }
            return Ok(Self::OpenWebBrowser {
                workspace: ws.parse::<WorkspaceId>()?,
                session_id: session_id.to_owned(),
            });
        }

        if uri.starts_with("glint://ide/workspaces/") {
            let loc = glint_ide::items::IdeFileLocation::try_from(resource)?;
            return Ok(Self::OpenIdeFile {
                workspace: loc.workspace,
                path: loc.path,
                line: loc.line,
                column: loc.column,
            });
        }

        if let Some(rest) = uri.strip_prefix("glint://agent/workspaces/") {
            let Some([ws, "sessions", session_id]) = split_exact::<3>(rest, '/') else {
                return Err(format!("malformed Agent resource URI: {uri}"));
            };
            if session_id.is_empty() {
                return Err(format!("malformed Agent resource URI: {uri}"));
            }
            return Ok(Self::OpenAgentSession {
                workspace: ws.parse::<WorkspaceId>()?,
                session_id: session_id.to_owned(),
            });
        }

        if let Some(rest) = uri.strip_prefix("glint://vault/workspaces/") {
            if let Some([ws, "entries", entry_id]) = split_exact::<3>(rest, '/')
                && !entry_id.is_empty()
            {
                return Ok(Self::OpenVault {
                    workspace: ws.parse::<WorkspaceId>()?,
                    entry_id: Some(entry_id.to_owned()),
                });
            }
            if let Some([ws]) = split_exact::<1>(rest, '/') {
                return Ok(Self::OpenVault {
                    workspace: ws.parse::<WorkspaceId>()?,
                    entry_id: None,
                });
            }
            return Err(format!("malformed Vault resource URI: {uri}"));
        }

        if let Some(rest) = uri.strip_prefix("glint://plugins") {
            let plugin_id = rest
                .strip_prefix('/')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned);
            return Ok(Self::OpenPlugins { plugin_id });
        }

        if let Some(rest) = uri.strip_prefix("glint://settings") {
            let section_id = rest
                .strip_prefix('/')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned);
            return Ok(Self::OpenSettings { section_id });
        }

        if let Some(saved_id) = uri.strip_prefix("glint://route/") {
            let route = state::route_from_id(saved_id)
                .ok_or_else(|| format!("unknown or disabled route: {saved_id:?}"))?;
            return Ok(Self::Navigate(route));
        }

        Err(format!("unsupported resource URI: {uri}"))
    }
}

pub(crate) fn build_openers() -> OpenerRegistry<OpenRouteAction> {
    let mut registry = OpenerRegistry::default();
    for (id, prefix, allow_external) in [
        ("workbench.file", "file://", true),
        ("workbench.api", "glint://api/workspaces/", false),
        ("workbench.db", "glint://db/workspaces/", false),
        ("workbench.web", "glint://web/workspaces/", false),
        ("workbench.ide", "glint://ide/workspaces/", false),
        ("workbench.agent", "glint://agent/workspaces/", false),
        ("workbench.vault", "glint://vault/workspaces/", false),
        ("workbench.plugins", "glint://plugins", false),
        ("workbench.settings", "glint://settings", false),
        ("workbench.legacy.route", "glint://route/", false),
    ] {
        registry
            .register(id, prefix, allow_external, |resource, _| {
                OpenRouteAction::try_from(resource)
            })
            .expect("unique workbench opener");
    }
    registry
}

#[cfg(test)]
mod tests {
    use super::*;
    use glint_platform::resource::{OpenError, OpenOptions};
    use std::path::Path;

    #[test]
    fn openers_route_api_legacy_and_markdown_files_with_external_policy() {
        let registry = build_openers();
        let demo = WorkspaceId::new("demo").unwrap();

        // API request resource: internal allowed, external denied.
        let api_uri = ResourceId::api_request(&demo, "req-42").unwrap();
        assert!(matches!(
            registry.resolve(
                &api_uri,
                &OpenOptions {
                    external_caller: true,
                    ..Default::default()
                }
            ),
            Err(OpenError::ExternalAccessDenied {
                opener_id: "workbench.api",
                ..
            })
        ));
        let resolved = registry.resolve(&api_uri, &OpenOptions::default()).unwrap();
        assert_eq!(
            resolved.target,
            OpenRouteAction::OpenApiRequest {
                workspace: demo,
                request_id: "req-42".into(),
            }
        );

        // Legacy route URI compatibility.
        let legacy = ResourceId::legacy_route("db").unwrap();
        let resolved_legacy = registry.resolve(&legacy, &OpenOptions::default()).unwrap();
        assert_eq!(resolved_legacy.target, OpenRouteAction::Navigate(Route::Db));

        // DB query/table & Web browser resources route cleanly.
        let db_q =
            ResourceId::parse("glint://db/workspaces/demo/connections/sqlite/queries/q-1").unwrap();
        assert!(matches!(
            registry.resolve(&db_q, &OpenOptions::default()).unwrap().target,
            OpenRouteAction::OpenDbQuery { .. }
        ));
        let web_s = ResourceId::parse("glint://web/workspaces/demo/sessions/sess-1").unwrap();
        assert!(matches!(
            registry.resolve(&web_s, &OpenOptions::default()).unwrap().target,
            OpenRouteAction::OpenWebBrowser { .. }
        ));
        let ide_f =
            ResourceId::parse("glint://ide/workspaces/demo/files/src/lib.rs?line=15&col=4")
                .unwrap();
        assert!(matches!(
            registry.resolve(&ide_f, &OpenOptions::default()).unwrap().target,
            OpenRouteAction::OpenIdeFile {
                line: Some(15),
                column: Some(4),
                ..
            }
        ));
        let agent_s =
            ResourceId::parse("glint://agent/workspaces/demo/sessions/chat-1").unwrap();
        assert!(matches!(
            registry
                .resolve(&agent_s, &OpenOptions::default())
                .unwrap()
                .target,
            OpenRouteAction::OpenAgentSession { .. }
        ));

        // Vault, Plugins, Settings resources and legacy aliases recover cleanly.
        let vault_u =
            ResourceId::parse("glint://vault/workspaces/demo/entries/cred-1").unwrap();
        assert!(matches!(
            registry
                .resolve(&vault_u, &OpenOptions::default())
                .unwrap()
                .target,
            OpenRouteAction::OpenVault {
                entry_id: Some(ref id),
                ..
            } if id == "cred-1"
        ));
        let plugins_u = ResourceId::parse("glint://plugins/oauth-helper").unwrap();
        assert_eq!(
            registry
                .resolve(&plugins_u, &OpenOptions::default())
                .unwrap()
                .target,
            OpenRouteAction::OpenPlugins {
                plugin_id: Some("oauth-helper".into()),
            }
        );
        let settings_u = ResourceId::parse("glint://settings/vault").unwrap();
        assert_eq!(
            registry
                .resolve(&settings_u, &OpenOptions::default())
                .unwrap()
                .target,
            OpenRouteAction::OpenSettings {
                section_id: Some("vault".into()),
            }
        );
        for (alias, expected) in [
            ("vault", Route::Api(glint_api::Page::Vault)),
            ("agent:vault", Route::Agent(glint_agent::Page::Vault)),
            ("extensions", Route::Plugins),
            ("api:plugins", Route::Plugins),
            ("preferences", Route::Settings),
            ("agent:settings", Route::Settings),
        ] {
            let legacy_alias = ResourceId::legacy_route(alias).unwrap();
            assert_eq!(
                registry
                    .resolve(&legacy_alias, &OpenOptions::default())
                    .unwrap()
                    .target,
                OpenRouteAction::Navigate(expected)
            );
        }

        // External file open for Markdown.
        let md_uri = ResourceId::local_file(Path::new(r"D:\docs\notes.md"));
        let md_result = registry.resolve(
            &md_uri,
            &OpenOptions {
                external_caller: true,
                ..Default::default()
            },
        );
        #[cfg(feature = "markdown")]
        assert!(matches!(
            md_result.unwrap().target,
            OpenRouteAction::OpenMarkdownFile(_)
        ));
        #[cfg(not(feature = "markdown"))]
        assert!(matches!(md_result, Err(OpenError::ResolutionFailed(_))));
    }
}
