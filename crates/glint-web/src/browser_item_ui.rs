//! Platform [`ItemHandle`] adapter for embedded web browser sessions ([`BrowserItem`]).
//!
//! Preserves native WebView session identity and navigation state across
//! cross-window handoff (hide native -> establish target -> transfer -> release,
//! or rollback restoring visibility without recreating the session).

use glint_platform::item::{ItemHandle, ItemRegistry};
use glint_platform::resource::{OpenTarget, OpenerRegistry, ResourceId, split_exact};
use glint_platform::snapshot::SnapshotItem;
use glint_platform::workspace::{ItemId, WorkspaceId};
use gpui::{
    AnyView, App, AppContext, Context, Entity, FocusHandle, InteractiveElement, IntoElement,
    ParentElement, Render, SharedString, Styled, Window, div, px, rgb,
};

pub const WEB_BROWSER_ITEM_TYPE: &str = "web.browser";

/// Registers Web browser item factories and `glint://web/...` resource openers with the platform.
pub fn register_platform(items: &mut ItemRegistry, openers: &mut OpenerRegistry<OpenTarget>) {
    let _ = items.register(
        WEB_BROWSER_ITEM_TYPE,
        Box::new(|id, resource, cx| {
            let (workspace, session_id) = resource
                .and_then(|r| r.as_str().strip_prefix("glint://web/workspaces/"))
                .and_then(|rest| split_exact::<3>(rest, '/'))
                .filter(|[_, kind, sid]| *kind == "sessions" && !sid.is_empty())
                .and_then(|[ws, _, sid]| {
                    Some((ws.parse::<WorkspaceId>().ok()?, sid.to_owned()))
                })
                .unwrap_or_else(|| (WorkspaceId::default(), format!("sess-{}", id.0)));
            let session = cx.new(|_| {
                BrowserSessionModel::new(
                    workspace,
                    session_id.clone(),
                    session_id.clone(),
                    session_id,
                    "about:blank",
                )
            });
            Ok(Box::new(BrowserItem::new(id, session, cx)))
        }),
    );
    let _ = openers.register(
        "workbench.web",
        "glint://web/workspaces/",
        false,
        |resource, _| {
            let uri = resource.as_str();
            let rest = uri
                .strip_prefix("glint://web/workspaces/")
                .ok_or_else(|| format!("malformed Web resource URI: {uri}"))?;
            let Some([ws, "sessions", session_id]) = split_exact::<3>(rest, '/') else {
                return Err(format!("malformed Web resource URI: {uri}"));
            };
            if session_id.is_empty() {
                return Err(format!("malformed Web resource URI: {uri}"));
            }
            let _ = ws.parse::<WorkspaceId>()?;
            Ok(OpenTarget::Item {
                item_type: WEB_BROWSER_ITEM_TYPE,
                fallback_route_id: Some("web"),
            })
        },
    );
}

/// Shared browser session state surviving pane moves and cross-window native handoff.
pub struct BrowserSessionModel {
    pub workspace: WorkspaceId,
    pub session_id: String,
    pub app_id: String,
    pub title: String,
    pub url: String,
    pub native_attached: bool,
    pub native_visible: bool,
    pub occluded: bool,
    pub handoff_count: u64,
}

impl BrowserSessionModel {
    pub fn new(
        workspace: WorkspaceId,
        session_id: impl Into<String>,
        app_id: impl Into<String>,
        title: impl Into<String>,
        url: impl Into<String>,
    ) -> Self {
        Self {
            workspace,
            session_id: session_id.into(),
            app_id: app_id.into(),
            title: title.into(),
            url: url.into(),
            native_attached: true,
            native_visible: true,
            occluded: false,
            handoff_count: 0,
        }
    }

    pub fn resource_id(&self) -> Result<ResourceId, String> {
        ResourceId::parse(format!(
            "glint://web/workspaces/{}/sessions/{}",
            self.workspace.as_str(),
            self.session_id
        ))
    }

    pub fn navigate(&mut self, url: impl Into<String>) {
        self.url = url.into();
    }

    pub fn set_occluded(&mut self, occluded: bool) {
        self.occluded = occluded;
        self.native_visible = self.native_attached && !occluded;
    }

    /// Phase 1 of cross-window handoff: hide native child window while keeping session alive.
    pub fn hide_for_handoff(&mut self) {
        self.native_visible = false;
    }

    /// Phase 3/4 of cross-window handoff: reattach visibility in destination without losing session.
    pub fn complete_handoff(&mut self) {
        self.native_attached = true;
        self.native_visible = !self.occluded;
        self.handoff_count = self.handoff_count.saturating_add(1);
    }

    /// Rollback when target window creation fails: restore native visibility in source window.
    pub fn rollback_handoff(&mut self) {
        self.native_visible = self.native_attached && !self.occluded;
    }

    pub fn display_title(&self) -> SharedString {
        if self.title.trim().is_empty() {
            self.url.clone().into()
        } else {
            self.title.clone().into()
        }
    }
}

pub struct BrowserItemView {
    session: Entity<BrowserSessionModel>,
    focus_handle: FocusHandle,
}

impl BrowserItemView {
    pub fn new(session: Entity<BrowserSessionModel>, cx: &mut Context<Self>) -> Self {
        Self {
            session,
            focus_handle: cx.focus_handle(),
        }
    }

    pub fn focus_handle(&self) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for BrowserItemView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = gpui_glint::theme::active_theme(cx).palette();
        let session = self.session.read(cx);
        let title = session.display_title();
        let url = session.url.clone();
        let state_label = if session.occluded {
            "原生 WebView 已遮挡（会话保留）"
        } else if !session.native_visible {
            "原生窗口移交中（会话保留）"
        } else {
            "原生 WebView 会话活跃"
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
                    .child(title),
            )
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(rgb(p.text_muted))
                    .truncate()
                    .child(url),
            )
            .child(
                div()
                    .text_size(px(11.5))
                    .text_color(rgb(p.text_muted))
                    .child(state_label),
            )
    }
}

/// Concrete [`ItemHandle`] for an embedded web browser tab.
pub struct BrowserItem {
    id: ItemId,
    resource: Option<ResourceId>,
    session: Entity<BrowserSessionModel>,
    view: Entity<BrowserItemView>,
}

impl BrowserItem {
    pub fn new(id: ItemId, session: Entity<BrowserSessionModel>, cx: &mut App) -> Self {
        let resource = session.read(cx).resource_id().ok();
        let view = cx.new(|cx| BrowserItemView::new(session.clone(), cx));
        Self {
            id,
            resource,
            session,
            view,
        }
    }

    pub fn session(&self) -> &Entity<BrowserSessionModel> {
        &self.session
    }
}

impl ItemHandle for BrowserItem {
    fn id(&self) -> ItemId {
        self.id
    }

    fn item_type(&self) -> &'static str {
        WEB_BROWSER_ITEM_TYPE
    }

    fn resource(&self) -> Option<&ResourceId> {
        self.resource.as_ref()
    }

    fn view(&self) -> AnyView {
        self.view.clone().into()
    }

    fn title(&self, cx: &App) -> SharedString {
        self.session.read(cx).display_title()
    }

    fn is_dirty(&self, _cx: &App) -> bool {
        false
    }

    fn focus_handle(&self, cx: &App) -> Option<FocusHandle> {
        Some(self.view.read(cx).focus_handle())
    }

    fn snapshot(&self, cx: &App) -> Option<SnapshotItem> {
        let session = self.session.read(cx);
        Some(SnapshotItem {
            id: self.id.0.to_string(),
            item_type: WEB_BROWSER_ITEM_TYPE.into(),
            uri: self
                .resource
                .as_ref()
                .map(|r| r.as_str().to_owned())
                .unwrap_or_default(),
            state: Some(serde_json::json!({
                "workspace": session.workspace.as_str(),
                "session_id": session.session_id,
                "app_id": session.app_id,
                "title": session.title,
                "url": session.url,
            })),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[gpui::test]
    fn browser_item_preserves_session_across_handoff_and_rollback(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            let session = cx.new(|_| {
                BrowserSessionModel::new(
                    WorkspaceId::new("demo").unwrap(),
                    "sess-7",
                    "docs",
                    "Glint Docs",
                    "https://docs.example.com/guide",
                )
            });
            let item = BrowserItem::new(ItemId(10), session.clone(), cx);
            let view_entity_id = item.view().entity_id();
            assert_eq!(
                item.snapshot(cx).unwrap().uri,
                "glint://web/workspaces/demo/sessions/sess-7"
            );

            // Handoff hides native window, preserves session/URL, then re-shows on completion.
            session.update(cx, |s, _| {
                s.navigate("https://docs.example.com/guide#step-2");
                s.hide_for_handoff();
            });
            assert!(!session.read(cx).native_visible);
            assert!(session.read(cx).native_attached);

            session.update(cx, |s, _| s.complete_handoff());
            assert!(session.read(cx).native_visible);
            assert_eq!(session.read(cx).handoff_count, 1);
            assert_eq!(
                session.read(cx).url,
                "https://docs.example.com/guide#step-2"
            );
            assert_eq!(item.view().entity_id(), view_entity_id);

            // Rollback after hide restores visibility without incrementing handoff_count.
            session.update(cx, |s, _| {
                s.hide_for_handoff();
                s.rollback_handoff();
            });
            assert!(session.read(cx).native_visible);
            assert_eq!(session.read(cx).handoff_count, 1);
        });
    }
}
