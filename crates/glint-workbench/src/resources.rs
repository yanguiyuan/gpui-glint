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

fn parse_api_resource(resource: &ResourceId) -> Result<OpenRouteAction, String> {
    let rest = resource
        .as_str()
        .strip_prefix("glint://api/workspaces/")
        .ok_or_else(|| format!("invalid API resource URI: {}", resource.as_str()))?;
    let mut parts = rest.split('/');
    let ws = WorkspaceId::new(parts.next().ok_or("missing workspace id")?)?;
    let kind = parts.next().ok_or("missing API resource kind")?;
    let id = parts.next().ok_or("missing API resource id")?;
    if id.is_empty() || parts.next().is_some() {
        return Err(format!("malformed API resource URI: {}", resource.as_str()));
    }
    match kind {
        "requests" => Ok(OpenRouteAction::OpenApiRequest {
            workspace: ws,
            request_id: id.to_owned(),
        }),
        "environments" => Ok(OpenRouteAction::OpenApiEnvironment {
            workspace: ws,
            env_id: id.to_owned(),
        }),
        other => Err(format!("unsupported API resource kind: {other:?}")),
    }
}

pub(crate) fn build_openers() -> OpenerRegistry<OpenRouteAction> {
    let mut registry = OpenerRegistry::default();
    registry
        .register("workbench.file", "file://", true, |resource, _| {
            let path = decode_file_uri(resource.as_str())?;
            #[cfg(feature = "markdown")]
            if crate::cli_open::is_markdown_path(&path) {
                return Ok(OpenRouteAction::OpenMarkdownFile(path));
            }
            Err(format!(
                "no registered file opener for {}",
                gpui_glint::paths::display_path(&path)
            ))
        })
        .expect("unique file opener");
    registry
        .register(
            "workbench.api",
            "glint://api/workspaces/",
            false,
            |resource, _| parse_api_resource(resource),
        )
        .expect("unique api opener");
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
                Ok(OpenRouteAction::Navigate(route))
            },
        )
        .expect("unique legacy route opener");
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
