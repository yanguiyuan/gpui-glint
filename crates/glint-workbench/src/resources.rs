//! Workbench host resource openers and composition-root feature registration.
//!
//! Feature-specific URI parsing and `ItemHandle` factories live inside each feature crate
//! (`register_platform`), so the host never maintains a closed enum of business resources.

use crate::state;
use glint_platform::item::ItemRegistry;
use glint_platform::resource::{OpenTarget, OpenerRegistry, split_exact};
use glint_platform::workspace::WorkspaceId;
use std::path::PathBuf;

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

/// Registers host-owned openers (local files, vault, plugins, settings, legacy routes).
pub(crate) fn build_host_openers() -> OpenerRegistry<OpenTarget> {
    let mut registry = OpenerRegistry::default();
    registry
        .register("workbench.file", "file://", true, |resource, _| {
            let path = decode_file_uri(resource.as_str())?;
            #[cfg(feature = "markdown")]
            if crate::cli_open::is_markdown_path(&path) {
                return Ok(OpenTarget::LocalFile(path));
            }
            Err(format!(
                "no registered file opener for {}",
                gpui_glint::paths::display_path(&path)
            ))
        })
        .expect("unique file opener");
    registry
        .register(
            "workbench.vault",
            "glint://vault/workspaces/",
            false,
            |resource, _| {
                let uri = resource.as_str();
                let rest = uri
                    .strip_prefix("glint://vault/workspaces/")
                    .ok_or_else(|| format!("malformed Vault resource URI: {uri}"))?;
                if let Some([ws, "entries", entry_id]) = split_exact::<3>(rest, '/')
                    && !entry_id.is_empty()
                {
                    let _ = ws.parse::<WorkspaceId>()?;
                    return Ok(OpenTarget::Route {
                        route_id: "api:vault".into(),
                    });
                }
                if let Some([ws]) = split_exact::<1>(rest, '/') {
                    let _ = ws.parse::<WorkspaceId>()?;
                    return Ok(OpenTarget::Route {
                        route_id: "api:vault".into(),
                    });
                }
                Err(format!("malformed Vault resource URI: {uri}"))
            },
        )
        .expect("unique vault opener");
    registry
        .register("workbench.plugins", "glint://plugins", false, |_, _| {
            Ok(OpenTarget::Route {
                route_id: "plugins".into(),
            })
        })
        .expect("unique plugins opener");
    registry
        .register(
            "workbench.settings",
            "glint://settings",
            false,
            |resource, _| {
                let section_id = resource
                    .as_str()
                    .strip_prefix("glint://settings")
                    .and_then(|rest| rest.strip_prefix('/'))
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned);
                Ok(OpenTarget::Settings { section_id })
            },
        )
        .expect("unique settings opener");
    registry
        .register(
            "workbench.legacy.route",
            "glint://route/",
            false,
            |resource, _| {
                let saved_id = resource
                    .as_str()
                    .strip_prefix("glint://route/")
                    .ok_or("invalid legacy route URI")?;
                let route = state::route_from_id(saved_id)
                    .ok_or_else(|| format!("unknown or disabled route: {saved_id:?}"))?;
                Ok(OpenTarget::Route {
                    route_id: state::route_to_id(route).to_owned(),
                })
            },
        )
        .expect("unique legacy route opener");
    registry
}

/// Composition root: delegates feature URI openers & `ItemHandle` factories to each crate.
pub(crate) fn register_builtin_features(
    items: &mut ItemRegistry,
    openers: &mut OpenerRegistry<OpenTarget>,
) {
    let _ = (&items, &openers);
    #[cfg(feature = "api")]
    glint_api::request_item::register_platform(items, openers);
    #[cfg(feature = "db")]
    glint_db::items::register_platform(items, openers);
    #[cfg(feature = "web")]
    glint_web::browser_item::register_platform(items, openers);
    #[cfg(feature = "ide")]
    glint_ide::items::register_platform(items, openers);
    #[cfg(feature = "agent")]
    glint_agent::items::register_platform(items, openers);
}

#[cfg(test)]
#[allow(unused_imports)]
mod tests {
    use super::*;
    use glint_platform::resource::{OpenError, OpenOptions, ResourceId};
    use std::path::Path;

    #[cfg(all(
        feature = "api",
        feature = "db",
        feature = "web",
        feature = "ide",
        feature = "agent"
    ))]
    #[test]
    fn openers_route_feature_items_legacy_aliases_and_external_policy() {
        let mut items = ItemRegistry::new();
        let mut registry = build_host_openers();
        register_builtin_features(&mut items, &mut registry);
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
        assert_eq!(
            registry.resolve(&api_uri, &OpenOptions::default()).unwrap().target,
            OpenTarget::Item {
                item_type: glint_api::request_item::API_REQUEST_ITEM_TYPE,
                fallback_route_id: Some("api:requests"),
            }
        );

        // Feature crates resolve directly to their own item_type without a host enum.
        for (uri, expected_item_type) in [
            (
                "glint://db/workspaces/demo/connections/sqlite/queries/q-1",
                glint_db::items::DB_QUERY_ITEM_TYPE,
            ),
            (
                "glint://db/workspaces/demo/connections/sqlite/tables/users",
                glint_db::items::DB_TABLE_ITEM_TYPE,
            ),
            (
                "glint://web/workspaces/demo/sessions/sess-1",
                glint_web::browser_item::WEB_BROWSER_ITEM_TYPE,
            ),
            (
                "glint://ide/workspaces/demo/files/src/lib.rs?line=15&col=4",
                glint_ide::items::IDE_EDITOR_ITEM_TYPE,
            ),
            (
                "glint://agent/workspaces/demo/sessions/chat-1",
                glint_agent::items::AGENT_SESSION_ITEM_TYPE,
            ),
        ] {
            let resource = ResourceId::parse(uri).unwrap();
            assert!(matches!(
                registry.resolve(&resource, &OpenOptions::default()).unwrap().target,
                OpenTarget::Item { item_type, .. } if item_type == expected_item_type
            ));
        }

        // Vault, Plugins, Settings resources and legacy aliases recover cleanly.
        let vault_u = ResourceId::parse("glint://vault/workspaces/demo/entries/cred-1").unwrap();
        assert_eq!(
            registry.resolve(&vault_u, &OpenOptions::default()).unwrap().target,
            OpenTarget::Route {
                route_id: "api:vault".into()
            }
        );
        let plugins_u = ResourceId::parse("glint://plugins/oauth-helper").unwrap();
        assert_eq!(
            registry.resolve(&plugins_u, &OpenOptions::default()).unwrap().target,
            OpenTarget::Route {
                route_id: "plugins".into()
            }
        );
        let settings_u = ResourceId::parse("glint://settings/vault").unwrap();
        assert_eq!(
            registry.resolve(&settings_u, &OpenOptions::default()).unwrap().target,
            OpenTarget::Settings {
                section_id: Some("vault".into())
            }
        );
        for (alias, expected_id) in [
            ("db", "db"),
            ("vault", "api:vault"),
            ("agent:vault", "agent:vault"),
            ("extensions", "plugins"),
            ("api:plugins", "plugins"),
            ("preferences", "settings"),
            ("agent:settings", "settings"),
        ] {
            let legacy_alias = ResourceId::legacy_route(alias).unwrap();
            assert_eq!(
                registry
                    .resolve(&legacy_alias, &OpenOptions::default())
                    .unwrap()
                    .target,
                OpenTarget::Route {
                    route_id: expected_id.into()
                }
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
            OpenTarget::LocalFile(_)
        ));
        #[cfg(not(feature = "markdown"))]
        assert!(matches!(md_result, Err(OpenError::ResolutionFailed(_))));
    }
}
