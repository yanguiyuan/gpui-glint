//! Platform [`ItemHandle`] adapters for database SQL queries ([`QueryItem`])
//! and table viewers ([`TableItem`]).
//!
//! Safety invariant: restoring or reopening a [`QueryItem`] from a snapshot or
//! resource URI never auto-executes SQL; execution happens strictly on explicit
//! user action (`trigger_primary_action` / `Ctrl+Enter`).

use glint_platform::item::{ItemHandle, ItemRegistry, SaveError};
use glint_platform::resource::{OpenTarget, OpenerRegistry, ResourceId, split_exact};
use glint_platform::snapshot::SnapshotItem;
use glint_platform::workspace::{ItemId, WorkspaceId};
use gpui::{
    AnyView, App, AppContext, Context, Entity, FocusHandle, InteractiveElement, IntoElement,
    ParentElement, Render, SharedString, Styled, Task, Window, div, px, rgb,
};

pub const DB_QUERY_ITEM_TYPE: &str = "db.query";
pub const DB_TABLE_ITEM_TYPE: &str = "db.table";

/// Registers DB query/table item factories and `glint://db/...` resource openers with the platform.
pub fn register_platform(items: &mut ItemRegistry, openers: &mut OpenerRegistry<OpenTarget>) {
    let _ = items.register(
        DB_QUERY_ITEM_TYPE,
        Box::new(|id, resource, cx| {
            let (workspace, conn_id, query_id) = resource
                .and_then(|r| r.as_str().strip_prefix("glint://db/workspaces/"))
                .and_then(|rest| split_exact::<5>(rest, '/'))
                .filter(|[_, c_seg, conn, kind, q]| {
                    *c_seg == "connections"
                        && *kind == "queries"
                        && !conn.is_empty()
                        && !q.is_empty()
                })
                .and_then(|[ws, _, conn, _, q]| {
                    Some((
                        ws.parse::<WorkspaceId>().ok()?,
                        conn.to_owned(),
                        q.to_owned(),
                    ))
                })
                .unwrap_or_else(|| {
                    (
                        WorkspaceId::default(),
                        "default".to_owned(),
                        format!("q-{}", id.0),
                    )
                });
            let draft = cx
                .new(|_| QueryDraftModel::new(workspace, conn_id, query_id.clone(), query_id, ""));
            Ok(Box::new(QueryItem::new(id, draft, cx)))
        }),
    );
    let _ = items.register(
        DB_TABLE_ITEM_TYPE,
        Box::new(|id, resource, cx| {
            let (workspace, conn_id, table_name) = resource
                .and_then(|r| r.as_str().strip_prefix("glint://db/workspaces/"))
                .and_then(|rest| split_exact::<5>(rest, '/'))
                .filter(|[_, c_seg, conn, kind, t]| {
                    *c_seg == "connections"
                        && *kind == "tables"
                        && !conn.is_empty()
                        && !t.is_empty()
                })
                .and_then(|[ws, _, conn, _, t]| {
                    Some((
                        ws.parse::<WorkspaceId>().ok()?,
                        conn.to_owned(),
                        t.to_owned(),
                    ))
                })
                .unwrap_or_else(|| {
                    (
                        WorkspaceId::default(),
                        "default".to_owned(),
                        format!("table-{}", id.0),
                    )
                });
            let model = cx.new(|_| TableItemModel::new(workspace, conn_id, table_name));
            Ok(Box::new(TableItem::new(id, model, cx)))
        }),
    );
    let _ = openers.register(
        "workbench.db",
        "glint://db/workspaces/",
        false,
        |resource, _| {
            let uri = resource.as_str();
            let rest = uri
                .strip_prefix("glint://db/workspaces/")
                .ok_or_else(|| format!("malformed DB resource URI: {uri}"))?;
            let Some([ws, "connections", conn, kind, target]) = split_exact::<5>(rest, '/') else {
                return Err(format!("malformed DB resource URI: {uri}"));
            };
            if conn.is_empty() || target.is_empty() {
                return Err(format!("malformed DB resource URI: {uri}"));
            }
            let _ = ws.parse::<WorkspaceId>()?;
            match kind {
                "queries" => Ok(OpenTarget::Item {
                    item_type: DB_QUERY_ITEM_TYPE,
                    fallback_route_id: Some("db"),
                }),
                "tables" => Ok(OpenTarget::Item {
                    item_type: DB_TABLE_ITEM_TYPE,
                    fallback_route_id: Some("db"),
                }),
                other => Err(format!("unsupported DB resource kind: {other:?}")),
            }
        },
    );
}

/// Shared mutable SQL query draft owned by a workspace resource.
pub struct QueryDraftModel {
    pub workspace: WorkspaceId,
    pub connection_id: String,
    pub query_id: String,
    pub title: String,
    pub sql: String,
    pub dirty: bool,
    pub execution_count: u64,
    pub last_status: Option<String>,
}

impl QueryDraftModel {
    pub fn new(
        workspace: WorkspaceId,
        connection_id: impl Into<String>,
        query_id: impl Into<String>,
        title: impl Into<String>,
        sql: impl Into<String>,
    ) -> Self {
        Self {
            workspace,
            connection_id: connection_id.into(),
            query_id: query_id.into(),
            title: title.into(),
            sql: sql.into(),
            dirty: false,
            execution_count: 0,
            last_status: None,
        }
    }

    pub fn resource_id(&self) -> Result<ResourceId, String> {
        ResourceId::parse(format!(
            "glint://db/workspaces/{}/connections/{}/queries/{}",
            self.workspace.as_str(),
            self.connection_id,
            self.query_id
        ))
    }

    pub fn mark_edited(&mut self, sql: impl Into<String>) {
        self.sql = sql.into();
        self.dirty = true;
    }

    pub fn mark_saved(&mut self) {
        self.dirty = false;
    }

    pub fn display_title(&self) -> SharedString {
        if self.title.trim().is_empty() {
            format!("SQL {}", self.query_id).into()
        } else {
            self.title.clone().into()
        }
    }
}

pub struct QueryItemView {
    draft: Entity<QueryDraftModel>,
    focus_handle: FocusHandle,
}

impl QueryItemView {
    pub fn new(draft: Entity<QueryDraftModel>, cx: &mut Context<Self>) -> Self {
        Self {
            draft,
            focus_handle: cx.focus_handle(),
        }
    }

    pub fn focus_handle(&self) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for QueryItemView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = gpui_glint::theme::active_theme(cx).palette();
        let draft = self.draft.read(cx);
        let title = draft.display_title();
        let conn = draft.connection_id.clone();
        let sql = draft.sql.clone();
        let dirty = draft.dirty;
        let status = draft
            .last_status
            .clone()
            .unwrap_or_else(|| "重开不自动执行 SQL · 按 Ctrl+Enter 手动执行".to_owned());

        div()
            .track_focus(&self.focus_handle)
            .size_full()
            .p(px(16.))
            .flex()
            .flex_col()
            .gap(px(8.))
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
                    .child(format!("连接: {conn}")),
            )
            .child(
                div()
                    .p(px(10.))
                    .rounded(px(6.))
                    .bg(rgb(p.panel))
                    .text_size(px(12.))
                    .text_color(rgb(p.text))
                    .child(if sql.trim().is_empty() {
                        "-- 输入 SQL 语句".to_owned()
                    } else {
                        sql
                    }),
            )
            .child(
                div()
                    .text_size(px(11.5))
                    .text_color(rgb(p.text_muted))
                    .child(status),
            )
    }
}

/// Concrete [`ItemHandle`] for a SQL query editor tab.
pub struct QueryItem {
    id: ItemId,
    resource: Option<ResourceId>,
    draft: Entity<QueryDraftModel>,
    view: Entity<QueryItemView>,
}

impl QueryItem {
    pub fn new(id: ItemId, draft: Entity<QueryDraftModel>, cx: &mut App) -> Self {
        let resource = draft.read(cx).resource_id().ok();
        let view = cx.new(|cx| QueryItemView::new(draft.clone(), cx));
        Self {
            id,
            resource,
            draft,
            view,
        }
    }

    /// Restore a [`QueryItem`] from a persisted [`SnapshotItem`] without executing SQL.
    pub fn restore_from_snapshot(
        id: ItemId,
        snapshot: &SnapshotItem,
        cx: &mut App,
    ) -> Result<Self, String> {
        let state = snapshot.state.as_ref();
        let workspace = state
            .and_then(|v| v.get("workspace"))
            .and_then(|v| v.as_str())
            .unwrap_or("default");
        let connection_id = state
            .and_then(|v| v.get("connection_id"))
            .and_then(|v| v.as_str())
            .unwrap_or("default");
        let query_id = state
            .and_then(|v| v.get("query_id"))
            .and_then(|v| v.as_str())
            .unwrap_or("query");
        let title = state
            .and_then(|v| v.get("title"))
            .and_then(|v| v.as_str())
            .unwrap_or(query_id);
        let sql = state
            .and_then(|v| v.get("sql"))
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let ws_id = WorkspaceId::new(workspace)?;
        let draft = cx.new(|_| QueryDraftModel::new(ws_id, connection_id, query_id, title, sql));
        Ok(Self::new(id, draft, cx))
    }

    pub fn duplicate_view(&self, new_id: ItemId, cx: &mut App) -> Self {
        Self::new(new_id, self.draft.clone(), cx)
    }

    pub fn draft(&self) -> &Entity<QueryDraftModel> {
        &self.draft
    }
}

impl ItemHandle for QueryItem {
    fn id(&self) -> ItemId {
        self.id
    }

    fn item_type(&self) -> &'static str {
        DB_QUERY_ITEM_TYPE
    }

    fn resource(&self) -> Option<&ResourceId> {
        self.resource.as_ref()
    }

    fn view(&self) -> AnyView {
        self.view.clone().into()
    }

    fn title(&self, cx: &App) -> SharedString {
        self.draft.read(cx).display_title()
    }

    fn is_dirty(&self, cx: &App) -> bool {
        self.draft.read(cx).dirty
    }

    fn focus_handle(&self, cx: &App) -> Option<FocusHandle> {
        Some(self.view.read(cx).focus_handle())
    }

    fn save(&self, cx: &mut App) -> Task<Result<(), SaveError>> {
        self.draft.update(cx, |draft, _| draft.mark_saved());
        Task::ready(Ok(()))
    }

    fn snapshot(&self, cx: &App) -> Option<SnapshotItem> {
        let draft = self.draft.read(cx);
        Some(SnapshotItem {
            id: self.id.0.to_string(),
            item_type: DB_QUERY_ITEM_TYPE.into(),
            uri: self
                .resource
                .as_ref()
                .map(|r| r.as_str().to_owned())
                .unwrap_or_default(),
            state: Some(serde_json::json!({
                "workspace": draft.workspace.as_str(),
                "connection_id": draft.connection_id,
                "query_id": draft.query_id,
                "title": draft.title,
                "sql": draft.sql,
                "auto_execute": false,
            })),
        })
    }

    fn trigger_primary_action(&self, cx: &mut App) -> bool {
        let has_sql = !self.draft.read(cx).sql.trim().is_empty();
        if !has_sql {
            return false;
        }
        self.draft.update(cx, |draft, _| {
            draft.execution_count = draft.execution_count.saturating_add(1);
            draft.last_status = Some(format!("已手动执行（第 {} 次）", draft.execution_count));
        });
        self.view.update(cx, |_, cx| cx.notify());
        true
    }
}

/// Shared state for a database table viewer tab.
pub struct TableItemModel {
    pub workspace: WorkspaceId,
    pub connection_id: String,
    pub table_name: String,
    pub page: usize,
    pub filter: String,
    pub pending_edits: usize,
}

impl TableItemModel {
    pub fn new(
        workspace: WorkspaceId,
        connection_id: impl Into<String>,
        table_name: impl Into<String>,
    ) -> Self {
        Self {
            workspace,
            connection_id: connection_id.into(),
            table_name: table_name.into(),
            page: 1,
            filter: String::new(),
            pending_edits: 0,
        }
    }

    pub fn resource_id(&self) -> Result<ResourceId, String> {
        ResourceId::parse(format!(
            "glint://db/workspaces/{}/connections/{}/tables/{}",
            self.workspace.as_str(),
            self.connection_id,
            self.table_name
        ))
    }

    pub fn record_pending_edit(&mut self) {
        self.pending_edits = self.pending_edits.saturating_add(1);
    }

    pub fn commit_edits(&mut self) {
        self.pending_edits = 0;
    }
}

pub struct TableItemView {
    model: Entity<TableItemModel>,
    focus_handle: FocusHandle,
}

impl TableItemView {
    pub fn new(model: Entity<TableItemModel>, cx: &mut Context<Self>) -> Self {
        Self {
            model,
            focus_handle: cx.focus_handle(),
        }
    }

    pub fn focus_handle(&self) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for TableItemView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = gpui_glint::theme::active_theme(cx).palette();
        let model = self.model.read(cx);
        let title = if model.pending_edits > 0 {
            format!("{} ({} 项未提交)", model.table_name, model.pending_edits)
        } else {
            model.table_name.clone()
        };
        let meta = format!("连接: {} · 第 {} 页", model.connection_id, model.page);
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
                    .text_size(px(11.5))
                    .text_color(rgb(p.text_muted))
                    .child(meta),
            )
    }
}

/// Concrete [`ItemHandle`] for a database table tab.
pub struct TableItem {
    id: ItemId,
    resource: Option<ResourceId>,
    model: Entity<TableItemModel>,
    view: Entity<TableItemView>,
}

impl TableItem {
    pub fn new(id: ItemId, model: Entity<TableItemModel>, cx: &mut App) -> Self {
        let resource = model.read(cx).resource_id().ok();
        let view = cx.new(|cx| TableItemView::new(model.clone(), cx));
        Self {
            id,
            resource,
            model,
            view,
        }
    }

    pub fn model(&self) -> &Entity<TableItemModel> {
        &self.model
    }
}

impl ItemHandle for TableItem {
    fn id(&self) -> ItemId {
        self.id
    }

    fn item_type(&self) -> &'static str {
        DB_TABLE_ITEM_TYPE
    }

    fn resource(&self) -> Option<&ResourceId> {
        self.resource.as_ref()
    }

    fn view(&self) -> AnyView {
        self.view.clone().into()
    }

    fn title(&self, cx: &App) -> SharedString {
        self.model.read(cx).table_name.clone().into()
    }

    fn is_dirty(&self, cx: &App) -> bool {
        self.model.read(cx).pending_edits > 0
    }

    fn focus_handle(&self, cx: &App) -> Option<FocusHandle> {
        Some(self.view.read(cx).focus_handle())
    }

    fn save(&self, cx: &mut App) -> Task<Result<(), SaveError>> {
        self.model.update(cx, |m, _| m.commit_edits());
        Task::ready(Ok(()))
    }

    fn snapshot(&self, cx: &App) -> Option<SnapshotItem> {
        let model = self.model.read(cx);
        Some(SnapshotItem {
            id: self.id.0.to_string(),
            item_type: DB_TABLE_ITEM_TYPE.into(),
            uri: self
                .resource
                .as_ref()
                .map(|r| r.as_str().to_owned())
                .unwrap_or_default(),
            state: Some(serde_json::json!({
                "workspace": model.workspace.as_str(),
                "connection_id": model.connection_id,
                "table_name": model.table_name,
                "page": model.page,
                "filter": model.filter,
            })),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[gpui::test]
    fn query_item_restore_never_auto_executes_sql_and_runs_only_on_manual_trigger(
        cx: &mut gpui::TestAppContext,
    ) {
        cx.update(|cx| {
            let draft = cx.new(|_| {
                let mut d = QueryDraftModel::new(
                    WorkspaceId::new("demo").unwrap(),
                    "sqlite-main",
                    "q-1",
                    "Recent Orders",
                    "DELETE FROM orders WHERE id = 1;",
                );
                d.mark_edited("DELETE FROM orders WHERE id = 1;");
                d
            });
            let item = QueryItem::new(ItemId(1), draft, cx);
            assert!(item.is_dirty(cx));
            assert_eq!(item.draft().read(cx).execution_count, 0);

            let snapshot = item.snapshot(cx).expect("snapshot should be present");
            assert_eq!(
                snapshot.uri,
                "glint://db/workspaces/demo/connections/sqlite-main/queries/q-1"
            );
            assert_eq!(
                snapshot.state.as_ref().and_then(|s| s.get("auto_execute")),
                Some(&serde_json::json!(false))
            );

            // Reopening from snapshot MUST NOT execute SQL automatically.
            let restored =
                QueryItem::restore_from_snapshot(ItemId(2), &snapshot, cx).expect("restore");
            assert_eq!(restored.draft().read(cx).execution_count, 0);
            assert_eq!(
                restored.draft().read(cx).sql,
                "DELETE FROM orders WHERE id = 1;"
            );

            // Explicit manual trigger runs the query once.
            assert!(restored.trigger_primary_action(cx));
            assert_eq!(restored.draft().read(cx).execution_count, 1);
        });
    }

    #[gpui::test]
    fn table_item_tracks_dirty_edits_save_and_snapshot(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            let model = cx.new(|_| {
                TableItemModel::new(WorkspaceId::new("demo").unwrap(), "pg-prod", "users")
            });
            let item = TableItem::new(ItemId(3), model.clone(), cx);
            assert!(!item.is_dirty(cx));
            assert_eq!(item.title(cx).as_ref(), "users");

            model.update(cx, |m, _| m.record_pending_edit());
            assert!(item.is_dirty(cx));

            let _ = item.save(cx);
            assert!(!item.is_dirty(cx));

            let snapshot = item.snapshot(cx).expect("table snapshot");
            assert_eq!(
                snapshot.uri,
                "glint://db/workspaces/demo/connections/pg-prod/tables/users"
            );
        });
    }
}
