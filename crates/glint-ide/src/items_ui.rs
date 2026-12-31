//! Platform [`ItemHandle`] and [`ToolWindowHandle`] adapters for IDE features:
//! - [`EditorItem`] (`ide.editor`): file editor supporting resource-based jump-to-line
//!   (e.g. from code review findings) and dirty-buffer close negotiation.
//! - [`ProjectTreeToolWindow`] (`ide.project_tree`) and [`GitToolWindow`] (`ide.git`):
//!   independently registered dockable tool windows.

use glint_platform::dock::ToolWindowHandle;
use glint_platform::item::{ItemHandle, ItemRegistry};
use glint_platform::resource::{OpenTarget, OpenerRegistry, ResourceId};
use glint_platform::snapshot::{DockSide, SnapshotItem};
use glint_platform::workspace::{ItemId, WorkspaceId};
use gpui::{
    AnyView, App, AppContext, Context, Entity, FocusHandle, InteractiveElement, IntoElement,
    ParentElement, Render, SharedString, Styled, Window, div, px, rgb,
};
use std::str::FromStr;

pub const IDE_EDITOR_ITEM_TYPE: &str = "ide.editor";
pub const TOOL_IDE_PROJECT_TREE: &str = "ide.project_tree";
pub const TOOL_IDE_GIT: &str = "ide.git";

/// Register the project tree and version control tools independently of editor items.
pub fn register_tool_windows(
    cx: &mut App,
    mut register: impl FnMut(DockSide, Box<dyn ToolWindowHandle>),
) {
    register(
        DockSide::Left,
        Box::new(ProjectTreeToolWindow::new("当前工作区", cx)),
    );
    register(
        DockSide::Left,
        Box::new(GitToolWindow::new("Git 变更", cx)),
    );
}

/// Registers IDE editor item factories and `glint://ide/...` resource openers with the platform.
pub fn register_platform(items: &mut ItemRegistry, openers: &mut OpenerRegistry<OpenTarget>) {
    let _ = items.register(
        IDE_EDITOR_ITEM_TYPE,
        Box::new(|id, resource, cx| {
            let loc = resource
                .and_then(|r| IdeFileLocation::try_from(r).ok())
                .unwrap_or_else(|| IdeFileLocation {
                    workspace: WorkspaceId::default(),
                    path: format!("untitled-{}.txt", id.0),
                    line: None,
                    column: None,
                });
            let model =
                cx.new(|_| EditorFileModel::new(loc.workspace, loc.path, loc.line, loc.column));
            Ok(Box::new(EditorItem::new(id, model, cx)))
        }),
    );
    let _ = openers.register(
        "workbench.ide",
        "glint://ide/workspaces/",
        false,
        |resource, _| {
            let _ = IdeFileLocation::try_from(resource)?;
            Ok(OpenTarget::Item {
                item_type: IDE_EDITOR_ITEM_TYPE,
                fallback_route_id: Some("agent:projects"),
            })
        },
    );
}

/// Parsed components of an IDE file resource URI:
/// `glint://ide/workspaces/<ws>/files/<relative_or_encoded_path>[?line=N[&col=M]]`
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IdeFileLocation {
    pub workspace: WorkspaceId,
    pub path: String,
    pub line: Option<u32>,
    pub column: Option<u32>,
}

impl IdeFileLocation {
    /// Builds a file URI for extensions without exposing the IDE's editor model.
    pub fn resource_at(
        workspace: &str,
        path: &str,
        line: Option<u32>,
        column: Option<u32>,
    ) -> Result<ResourceId, String> {
        ResourceId::try_from(&Self {
            workspace: workspace.parse()?,
            path: path.to_owned(),
            line,
            column,
        })
    }
}

impl TryFrom<&IdeFileLocation> for ResourceId {
    type Error = String;

    fn try_from(loc: &IdeFileLocation) -> Result<Self, Self::Error> {
        let trimmed = loc.path.trim().trim_start_matches('/');
        if trimmed.is_empty() {
            return Err("IDE file path cannot be empty".into());
        }
        let mut uri = format!(
            "glint://ide/workspaces/{}/files/{}",
            loc.workspace.as_str(),
            trimmed
        );
        if let Some(line) = loc.line {
            uri.push_str(&format!("?line={line}"));
            if let Some(col) = loc.column {
                uri.push_str(&format!("&col={col}"));
            }
        }
        ResourceId::parse(uri)
    }
}

impl TryFrom<&ResourceId> for IdeFileLocation {
    type Error = String;

    fn try_from(resource: &ResourceId) -> Result<Self, Self::Error> {
        let rest = resource
            .as_str()
            .strip_prefix("glint://ide/workspaces/")
            .ok_or_else(|| format!("invalid IDE file URI: {}", resource.as_str()))?;
        let (ws_str, after_ws) = rest
            .split_once("/files/")
            .ok_or_else(|| format!("missing /files/ segment in IDE URI: {}", resource.as_str()))?;
        let workspace = ws_str.parse::<WorkspaceId>()?;
        let (path_part, query_part) = match after_ws.split_once('?') {
            Some((p, q)) => (p, Some(q)),
            None => (after_ws, None),
        };
        if path_part.is_empty() {
            return Err(format!("empty file path in IDE URI: {}", resource.as_str()));
        }
        let mut line = None;
        let mut column = None;
        if let Some(query) = query_part {
            for pair in query.split('&') {
                if let Some((k, v)) = pair.split_once('=') {
                    match k {
                        "line" => line = v.parse::<u32>().ok(),
                        "col" | "column" => column = v.parse::<u32>().ok(),
                        _ => {}
                    }
                }
            }
        }
        Ok(Self {
            workspace,
            path: path_part.to_owned(),
            line,
            column,
        })
    }
}

impl FromStr for IdeFileLocation {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let resource = s.parse::<ResourceId>()?;
        Self::try_from(&resource)
    }
}

/// Shared mutable file buffer metadata for an IDE editor tab.
pub struct EditorFileModel {
    pub workspace: WorkspaceId,
    pub path: String,
    pub line: Option<u32>,
    pub column: Option<u32>,
    pub dirty: bool,
    pub revision: u64,
}

impl EditorFileModel {
    pub fn new(
        workspace: WorkspaceId,
        path: impl Into<String>,
        line: Option<u32>,
        column: Option<u32>,
    ) -> Self {
        Self {
            workspace,
            path: path.into(),
            line,
            column,
            dirty: false,
            revision: 0,
        }
    }

    pub fn resource_id(&self) -> Result<ResourceId, String> {
        ResourceId::try_from(&IdeFileLocation {
            workspace: self.workspace.clone(),
            path: self.path.clone(),
            line: None,
            column: None,
        })
    }

    pub fn jump_to(&mut self, line: u32, column: Option<u32>) {
        self.line = Some(line);
        self.column = column;
    }

    pub fn mark_edited(&mut self) {
        self.dirty = true;
        self.revision = self.revision.saturating_add(1);
    }

    pub fn mark_saved(&mut self) {
        self.dirty = false;
    }

    pub fn display_title(&self) -> SharedString {
        self.path
            .rsplit(['/', '\\'])
            .next()
            .filter(|name| !name.is_empty())
            .unwrap_or(&self.path)
            .to_owned()
            .into()
    }
}

pub struct EditorItemView {
    model: Entity<EditorFileModel>,
    focus_handle: FocusHandle,
}

impl EditorItemView {
    pub fn new(model: Entity<EditorFileModel>, cx: &mut Context<Self>) -> Self {
        Self {
            model,
            focus_handle: cx.focus_handle(),
        }
    }

    pub fn focus_handle(&self) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for EditorItemView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = gpui_glint::theme::active_theme(cx).palette();
        let model = self.model.read(cx);
        let title = model.display_title();
        let path = model.path.clone();
        let dirty = model.dirty;
        let location = match (model.line, model.column) {
            (Some(line), Some(col)) => format!("定位: 第 {line} 行，第 {col} 列"),
            (Some(line), None) => format!("定位: 第 {line} 行"),
            _ => "编辑器就绪".to_owned(),
        };

        div()
            .track_focus(&self.focus_handle)
            .size_full()
            .p(px(16.))
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(
                div()
                    .text_size(px(14.))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(rgb(p.text))
                    .child(if dirty {
                        format!("{title} *")
                    } else {
                        title.to_string()
                    }),
            )
            .child(
                div()
                    .text_size(px(11.5))
                    .text_color(rgb(p.text_muted))
                    .child(path),
            )
            .child(
                div()
                    .text_size(px(11.5))
                    .text_color(rgb(p.text_muted))
                    .child(location),
            )
    }
}

/// Concrete [`ItemHandle`] for an IDE file editor tab.
pub struct EditorItem {
    id: ItemId,
    resource: Option<ResourceId>,
    model: Entity<EditorFileModel>,
    view: Entity<EditorItemView>,
}

impl EditorItem {
    pub fn new(id: ItemId, model: Entity<EditorFileModel>, cx: &mut App) -> Self {
        let resource = model.read(cx).resource_id().ok();
        let view = cx.new(|cx| EditorItemView::new(model.clone(), cx));
        Self {
            id,
            resource,
            model,
            view,
        }
    }

    pub fn duplicate_view(&self, new_id: ItemId, cx: &mut App) -> Self {
        Self::new(new_id, self.model.clone(), cx)
    }

    pub fn model(&self) -> &Entity<EditorFileModel> {
        &self.model
    }
}

impl ItemHandle for EditorItem {
    fn id(&self) -> ItemId {
        self.id
    }

    fn item_type(&self) -> &'static str {
        IDE_EDITOR_ITEM_TYPE
    }

    fn resource(&self) -> Option<&ResourceId> {
        self.resource.as_ref()
    }

    fn view(&self) -> AnyView {
        self.view.clone().into()
    }

    fn title(&self, cx: &App) -> SharedString {
        self.model.read(cx).display_title()
    }

    fn is_dirty(&self, cx: &App) -> bool {
        self.model.read(cx).dirty
    }

    fn focus_handle(&self, cx: &App) -> Option<FocusHandle> {
        Some(self.view.read(cx).focus_handle())
    }

    fn snapshot(&self, cx: &App) -> Option<SnapshotItem> {
        let model = self.model.read(cx);
        Some(SnapshotItem {
            id: self.id.0.to_string(),
            item_type: IDE_EDITOR_ITEM_TYPE.into(),
            uri: self
                .resource
                .as_ref()
                .map(|r| r.as_str().to_owned())
                .unwrap_or_default(),
            state: Some(serde_json::json!({
                "workspace": model.workspace.as_str(),
                "path": model.path,
                "line": model.line,
                "column": model.column,
            })),
        })
    }
}

struct StaticToolView {
    title: SharedString,
    summary: SharedString,
}

impl Render for StaticToolView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = gpui_glint::theme::active_theme(cx).palette();
        div()
            .size_full()
            .p(px(12.))
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(
                div()
                    .text_size(px(12.5))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(rgb(p.text))
                    .child(self.title.clone()),
            )
            .child(
                div()
                    .text_size(px(11.5))
                    .text_color(rgb(p.text_muted))
                    .child(self.summary.clone()),
            )
    }
}

/// Independently registered dockable Project Tree tool window (`ide.project_tree`).
pub struct ProjectTreeToolWindow {
    view: AnyView,
}

impl ProjectTreeToolWindow {
    pub fn new(root_label: impl Into<SharedString>, cx: &mut App) -> Self {
        let summary = root_label.into();
        let view = cx
            .new(|_| StaticToolView {
                title: "项目树".into(),
                summary,
            })
            .into();
        Self { view }
    }
}

impl ToolWindowHandle for ProjectTreeToolWindow {
    fn id(&self) -> &'static str {
        TOOL_IDE_PROJECT_TREE
    }

    fn title(&self, _cx: &App) -> SharedString {
        "项目树".into()
    }

    fn view(&self) -> AnyView {
        self.view.clone()
    }
}

/// Independently registered dockable Git status/changes tool window (`ide.git`).
pub struct GitToolWindow {
    view: AnyView,
}

impl GitToolWindow {
    pub fn new(branch_label: impl Into<SharedString>, cx: &mut App) -> Self {
        let summary = branch_label.into();
        let view = cx
            .new(|_| StaticToolView {
                title: "Git 变更".into(),
                summary,
            })
            .into();
        Self { view }
    }
}

impl ToolWindowHandle for GitToolWindow {
    fn id(&self) -> &'static str {
        TOOL_IDE_GIT
    }

    fn title(&self, _cx: &App) -> SharedString {
        "Git 变更".into()
    }

    fn view(&self) -> AnyView {
        self.view.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[gpui::test]
    async fn editor_item_supports_review_jump_and_preserves_unsaved_changes(
        cx: &mut gpui::TestAppContext,
    ) {
        let item = cx.update(|cx| {
            let loc = IdeFileLocation {
                workspace: WorkspaceId::new("demo").unwrap(),
                path: "crates/glint-api/src/http.rs".into(),
                line: Some(128),
                column: Some(12),
            };
            let uri = ResourceId::try_from(&loc).expect("valid IDE URI");
            assert_eq!(
                uri.as_str(),
                "glint://ide/workspaces/demo/files/crates/glint-api/src/http.rs?line=128&col=12"
            );

            let parsed = IdeFileLocation::try_from(&uri).expect("parse IDE URI");
            assert_eq!(parsed, loc);

            let model = cx.new(|_| {
                EditorFileModel::new(parsed.workspace, parsed.path, parsed.line, parsed.column)
            });
            let item = EditorItem::new(ItemId(1), model.clone(), cx);
            assert_eq!(item.title(cx).as_ref(), "http.rs");
            assert!(!item.is_dirty(cx));
            assert_eq!(item.model().read(cx).line, Some(128));

            model.update(cx, |m, _| m.mark_edited());
            assert!(item.is_dirty(cx));

            item
        });
        let result = cx.update(|cx| item.save(cx)).await;
        assert!(matches!(
            result,
            Err(glint_platform::item::SaveError::Rejected(_))
        ));
        cx.update(|cx| assert!(item.is_dirty(cx)));
    }

    #[gpui::test]
    fn ide_project_tree_and_git_tools_register_independently(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            let mut tools = Vec::new();
            register_tool_windows(cx, |side, tool| {
                assert_eq!(side, DockSide::Left);
                tools.push(tool);
            });
            assert_eq!(tools.len(), 2);
            assert_eq!(tools[0].id(), TOOL_IDE_PROJECT_TREE);
            assert_eq!(tools[1].id(), TOOL_IDE_GIT);
            assert_ne!(tools[0].view().entity_id(), tools[1].view().entity_id());
        });
    }
}
