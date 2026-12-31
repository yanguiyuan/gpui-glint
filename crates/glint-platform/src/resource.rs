//! Resource identifiers, local/remote locations, and unified resource opener registry.

use crate::workspace::WorkspaceId;
use serde::{Deserialize, Serialize};
use std::fmt;
use std::path::{Path, PathBuf};
use std::str::FromStr;

/// Physical or remote storage backend location for a file resource.
/// Platform layers preserve raw I/O paths; display formatting happens in the UI layer.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ResourceLocation {
    Local(PathBuf),
    Wsl { distro: String, path: String },
    Ssh { connection_id: String, path: String },
    Container { context_id: String, path: String },
}

/// Stable URI-backed resource identifier.
/// Same-named resources in different workspaces have distinct `ResourceId`s.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct ResourceId(String);

impl ResourceId {
    pub fn parse(uri: impl Into<String>) -> Result<Self, String> {
        let uri = uri.into();
        let trimmed = uri.trim();
        let Some((scheme, rest)) = trimmed.split_once("://") else {
            return Err(format!("resource URI missing scheme: {uri:?}"));
        };
        if scheme.is_empty()
            || !scheme
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.'))
            || rest.is_empty()
        {
            return Err(format!("invalid resource URI: {uri:?}"));
        }
        Ok(Self(trimmed.to_owned()))
    }

    pub fn local_file(path: &Path) -> Self {
        let normalized = path.to_string_lossy().replace('\\', "/");
        if normalized.starts_with('/') {
            Self(format!("file://{normalized}"))
        } else {
            Self(format!("file:///{normalized}"))
        }
    }

    pub fn remote_file(location: &ResourceLocation) -> Self {
        match location {
            ResourceLocation::Local(path) => Self::local_file(path),
            ResourceLocation::Wsl { distro, path } => Self(format!("wsl://{distro}/{path}")),
            ResourceLocation::Ssh {
                connection_id,
                path,
            } => Self(format!("ssh://{connection_id}/{path}")),
            ResourceLocation::Container { context_id, path } => {
                Self(format!("container://{context_id}/{path}"))
            }
        }
    }

    pub fn api_request(workspace: &WorkspaceId, request_id: &str) -> Result<Self, String> {
        let id = request_id.trim();
        if id.is_empty() || id.contains('/') {
            return Err(format!("invalid API request id: {request_id:?}"));
        }
        Ok(Self(format!(
            "glint://api/workspaces/{}/requests/{id}",
            workspace.as_str()
        )))
    }

    pub fn api_environment(workspace: &WorkspaceId, env_id: &str) -> Result<Self, String> {
        let id = env_id.trim();
        if id.is_empty() || id.contains('/') {
            return Err(format!("invalid API environment id: {env_id:?}"));
        }
        Ok(Self(format!(
            "glint://api/workspaces/{}/environments/{id}",
            workspace.as_str()
        )))
    }

    pub fn legacy_route(saved_id: &str) -> Result<Self, String> {
        let id = saved_id.trim();
        if id.is_empty() {
            return Err("empty legacy route id".into());
        }
        Ok(Self(format!("glint://route/{id}")))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn scheme(&self) -> &str {
        self.0.split_once("://").map_or("", |(s, _)| s)
    }

    /// Extracts the workspace ID from workspace-scoped `glint://<feature>/workspaces/<ws>/...` URIs.
    pub fn workspace_id(&self) -> Option<WorkspaceId> {
        let rest = self.0.strip_prefix("glint://")?;
        let mut parts = rest.split('/');
        let _feature = parts.next()?;
        if parts.next()? != "workspaces" {
            return None;
        }
        WorkspaceId::new(parts.next()?).ok()
    }
}

impl AsRef<str> for ResourceId {
    fn as_ref(&self) -> &str {
        self.as_str()
    }
}

impl FromStr for ResourceId {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::parse(s)
    }
}

impl fmt::Display for ResourceId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum OpenPlacement {
    #[default]
    ReuseOrActivePane,
    SplitRight,
    SplitDown,
    NewWindow,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OpenOptions {
    pub placement: OpenPlacement,
    pub line: Option<u32>,
    pub column: Option<u32>,
    /// True when triggered by an external deep link / OS handler; enforces opener policy.
    pub external_caller: bool,
}

/// Module-agnostic target resolved by [`OpenerRegistry`].
///
/// Feature crates register their own URI prefixes returning `OpenTarget::Item`
/// so the host workbench never needs a closed enum of business resource types.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OpenTarget {
    /// Create or focus a heterogeneous [`crate::item::ItemHandle`] via `ItemRegistry`.
    Item {
        item_type: &'static str,
        fallback_route_id: Option<&'static str>,
    },
    /// Navigate to a registered route by its saved ID or legacy alias.
    Route { route_id: String },
    /// Open a settings section in the host settings shell.
    Settings { section_id: Option<String> },
    /// Open a local filesystem path (e.g. from OS file association).
    LocalFile(PathBuf),
}

/// Splits `input` by `sep` into exactly `N` segments without heap allocation.
pub fn split_exact<const N: usize>(input: &str, sep: char) -> Option<[&str; N]> {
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

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResolvedOpen<T> {
    pub opener_id: &'static str,
    pub resource: ResourceId,
    pub target: T,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OpenError {
    NoMatchingOpener(String),
    ExternalAccessDenied {
        opener_id: &'static str,
        uri: String,
    },
    ResolutionFailed(String),
}

type OpenerFn<T> = Box<dyn Fn(&ResourceId, &OpenOptions) -> Result<T, String>>;

struct RegisteredOpener<T> {
    id: &'static str,
    prefix: String,
    allow_external: bool,
    resolve: OpenerFn<T>,
}

/// Routes `open_resource(uri, options)` to registered feature openers.
pub struct OpenerRegistry<T> {
    openers: Vec<RegisteredOpener<T>>,
}

impl<T> Default for OpenerRegistry<T> {
    fn default() -> Self {
        Self {
            openers: Vec::new(),
        }
    }
}

impl<T> OpenerRegistry<T> {
    pub fn register(
        &mut self,
        id: &'static str,
        prefix: impl Into<String>,
        allow_external: bool,
        resolve: impl Fn(&ResourceId, &OpenOptions) -> Result<T, String> + 'static,
    ) -> Result<(), String> {
        let prefix = prefix.into();
        if id.trim().is_empty() || prefix.trim().is_empty() {
            return Err("opener id and prefix must be non-empty".into());
        }
        if self
            .openers
            .iter()
            .any(|o| o.id == id || o.prefix == prefix)
        {
            return Err(format!("duplicate opener {id:?} or prefix {prefix:?}"));
        }
        self.openers.push(RegisteredOpener {
            id,
            prefix,
            allow_external,
            resolve: Box::new(resolve),
        });
        // Prefer more specific prefixes (e.g. `glint://api/workspaces/` before `glint://`).
        self.openers
            .sort_by_key(|a| std::cmp::Reverse(a.prefix.len()));
        Ok(())
    }

    pub fn unregister(&mut self, id: &str) -> bool {
        let before = self.openers.len();
        self.openers.retain(|o| o.id != id);
        self.openers.len() != before
    }

    pub fn resolve(
        &self,
        resource: &ResourceId,
        options: &OpenOptions,
    ) -> Result<ResolvedOpen<T>, OpenError> {
        let Some(opener) = self
            .openers
            .iter()
            .find(|o| resource.as_str().starts_with(&o.prefix))
        else {
            return Err(OpenError::NoMatchingOpener(resource.as_str().to_owned()));
        };
        if options.external_caller && !opener.allow_external {
            return Err(OpenError::ExternalAccessDenied {
                opener_id: opener.id,
                uri: resource.as_str().to_owned(),
            });
        }
        let target = (opener.resolve)(resource, options).map_err(OpenError::ResolutionFailed)?;
        Ok(ResolvedOpen {
            opener_id: opener.id,
            resource: resource.clone(),
            target,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn workspace_scoped_requests_do_not_collide_across_workspaces() {
        let demo = WorkspaceId::new("demo").unwrap();
        let staging = WorkspaceId::new("staging").unwrap();
        let r1 = ResourceId::api_request(&demo, "req-123").unwrap();
        let r2 = ResourceId::api_request(&staging, "req-123").unwrap();
        assert_ne!(r1, r2);
        assert_eq!(r1.workspace_id(), Some(demo));
        assert_eq!(r2.workspace_id(), Some(staging));
    }

    #[test]
    fn opener_registry_routes_most_specific_prefix_and_enforces_external_policy() {
        let mut registry = OpenerRegistry::default();
        registry
            .register("file.opener", "file://", true, |res, opts| {
                Ok(format!("file:{}:{:?}", res.as_str(), opts.line))
            })
            .unwrap();
        registry
            .register(
                "api.request.opener",
                "glint://api/workspaces/",
                false,
                |res, _| Ok(format!("api:{}", res.as_str())),
            )
            .unwrap();

        let file_res = ResourceId::local_file(Path::new(r"D:\workspace\demo\README.md"));
        let opened = registry
            .resolve(
                &file_res,
                &OpenOptions {
                    line: Some(42),
                    external_caller: true,
                    ..Default::default()
                },
            )
            .unwrap();
        assert_eq!(opened.opener_id, "file.opener");
        assert!(opened.target.contains("README.md:Some(42)"));

        let api_res = ResourceId::api_request(&WorkspaceId::new("demo").unwrap(), "123").unwrap();
        assert!(matches!(
            registry.resolve(
                &api_res,
                &OpenOptions {
                    external_caller: true,
                    ..Default::default()
                }
            ),
            Err(OpenError::ExternalAccessDenied {
                opener_id: "api.request.opener",
                ..
            })
        ));
        let internal = registry.resolve(&api_res, &OpenOptions::default()).unwrap();
        assert_eq!(internal.opener_id, "api.request.opener");
        assert!(registry.unregister("api.request.opener"));
        assert!(matches!(
            registry.resolve(&api_res, &OpenOptions::default()),
            Err(OpenError::NoMatchingOpener(_))
        ));
    }
}
