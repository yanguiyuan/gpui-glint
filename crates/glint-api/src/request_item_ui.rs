//! Platform [`ItemHandle`] adapter for API requests.
//!
//! Separates shared request draft state ([`RequestDraftModel`]), headless HTTP
//! execution ([`RequestExecutionSlot`] backed by `glint-http`), and per-view UI
//! selection ([`RequestItemView`]) so moving a tab preserves its [`ItemId`] and
//! duplicating a view allocates a new [`ItemId`] while sharing the same draft.

use glint_http::{CancelToken, ExecutionContext, ExecutionResult, HttpEngine, RequestSpec};
use glint_platform::item::{ItemHandle, ItemRegistry, SaveError};
use glint_platform::resource::{OpenTarget, OpenerRegistry, ResourceId, split_exact};
use glint_platform::snapshot::SnapshotItem;
use glint_platform::workspace::{ItemId, WorkspaceId};
use gpui::{
    AnyView, App, AppContext, Context, Entity, FocusHandle, IntoElement, ParentElement, Render,
    SharedString, Task, Window, div,
};
use std::sync::{Arc, Mutex};

pub const API_REQUEST_ITEM_TYPE: &str = "api.request";

/// Registers API request item factories and `glint://api/...` resource openers with the platform.
pub fn register_platform(items: &mut ItemRegistry, openers: &mut OpenerRegistry<OpenTarget>) {
    let _ = items.register(
        API_REQUEST_ITEM_TYPE,
        Box::new(|id, resource, cx| {
            let (workspace, request_id) = resource
                .and_then(|r| r.as_str().strip_prefix("glint://api/workspaces/"))
                .and_then(|rest| split_exact::<3>(rest, '/'))
                .filter(|[_, kind, req_id]| *kind == "requests" && !req_id.is_empty())
                .and_then(|[ws, _, req_id]| {
                    Some((ws.parse::<WorkspaceId>().ok()?, req_id.to_owned()))
                })
                .unwrap_or_else(|| (WorkspaceId::default(), format!("req-{}", id.0)));
            let draft = cx.new(|_| {
                RequestDraftModel::new(workspace, request_id.clone(), request_id, "GET", "")
            });
            Ok(Box::new(ApiRequestItem::new(
                id,
                draft,
                RequestExecutionSlot::new(),
                cx,
            )))
        }),
    );
    let _ = openers.register(
        "workbench.api",
        "glint://api/workspaces/",
        false,
        |resource, _| {
            let uri = resource.as_str();
            let rest = uri
                .strip_prefix("glint://api/workspaces/")
                .ok_or_else(|| format!("malformed API resource URI: {uri}"))?;
            let Some([ws, kind, id]) = split_exact::<3>(rest, '/') else {
                return Err(format!("malformed API resource URI: {uri}"));
            };
            if id.is_empty() {
                return Err(format!("malformed API resource URI: {uri}"));
            }
            let _ = ws.parse::<WorkspaceId>()?;
            match kind {
                "requests" => Ok(OpenTarget::Item {
                    item_type: API_REQUEST_ITEM_TYPE,
                    fallback_route_id: Some("api:requests"),
                }),
                "environments" => Ok(OpenTarget::Route {
                    route_id: "api:environments".into(),
                }),
                other => Err(format!("unsupported API resource kind: {other:?}")),
            }
        },
    );
}

/// Shared mutable request draft owned by a workspace resource.
/// Multiple views can reference the same `Entity<RequestDraftModel>`.
pub struct RequestDraftModel {
    pub workspace: WorkspaceId,
    pub request_id: String,
    pub name: String,
    pub method: String,
    pub url: String,
    pub dirty: bool,
    pub revision: u64,
}

impl RequestDraftModel {
    pub fn new(
        workspace: WorkspaceId,
        request_id: impl Into<String>,
        name: impl Into<String>,
        method: impl Into<String>,
        url: impl Into<String>,
    ) -> Self {
        Self {
            workspace,
            request_id: request_id.into(),
            name: name.into(),
            method: method.into(),
            url: url.into(),
            dirty: false,
            revision: 0,
        }
    }

    pub fn resource_id(&self) -> Result<ResourceId, String> {
        ResourceId::api_request(&self.workspace, &self.request_id)
    }

    pub fn mark_edited(&mut self, method: impl Into<String>, url: impl Into<String>) {
        self.method = method.into();
        self.url = url.into();
        self.dirty = true;
        self.revision += 1;
    }

    pub fn mark_saved(&mut self) {
        self.dirty = false;
    }

    pub fn display_title(&self) -> SharedString {
        if self.name.trim().is_empty() {
            format!("{} {}", self.method, self.url).into()
        } else {
            self.name.clone().into()
        }
    }
}

/// Summary of one execution recorded against a [`RequestExecutionSlot`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExecutionHistoryRecord {
    pub method: String,
    pub url: String,
    pub status: Option<u16>,
    pub elapsed_ms: u64,
    pub error: Option<String>,
    pub trace_hops: usize,
}

#[derive(Default)]
struct ExecutionSlotInner {
    active_cancel: Option<Arc<CancelToken>>,
    last_result: Option<ExecutionResult>,
    history: Vec<ExecutionHistoryRecord>,
}

/// Each run has its own token, even when the caller reuses an execution context.
/// Dropping an unfinished future must release only its own cancellation handle.
struct ActiveRun<'a> {
    slot: &'a RequestExecutionSlot,
    cancel: Arc<CancelToken>,
}

impl Drop for ActiveRun<'_> {
    fn drop(&mut self) {
        if let Ok(mut state) = self.slot.inner.lock()
            && state
                .active_cancel
                .as_ref()
                .is_some_and(|current| Arc::ptr_eq(current, &self.cancel))
        {
            state.active_cancel = None;
        }
    }
}

/// Headless execution coordinator backed by `glint-http`.
/// Tracks cancellation, trace/error capture, and execution history independently of UI views.
#[derive(Clone, Default)]
pub struct RequestExecutionSlot {
    inner: Arc<Mutex<ExecutionSlotInner>>,
}

impl RequestExecutionSlot {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn cancel_in_flight(&self) -> bool {
        let Ok(guard) = self.inner.lock() else {
            return false;
        };
        if let Some(token) = &guard.active_cancel {
            token.cancel();
            true
        } else {
            false
        }
    }

    pub fn last_result(&self) -> Option<ExecutionResult> {
        self.inner
            .lock()
            .ok()
            .and_then(|guard| guard.last_result.clone())
    }

    pub fn history(&self) -> Vec<ExecutionHistoryRecord> {
        self.inner
            .lock()
            .ok()
            .map(|guard| guard.history.clone())
            .unwrap_or_default()
    }

    fn begin(&self) -> ActiveRun<'_> {
        let cancel = Arc::new(CancelToken::new());
        let previous = self
            .inner
            .lock()
            .expect("execution slot poisoned")
            .active_cancel
            .replace(cancel.clone());
        if let Some(previous) = previous {
            previous.cancel();
        }
        ActiveRun { slot: self, cancel }
    }

    /// Keep HTTP timers and sockets on Tokio even when called from a GPUI task.
    pub async fn execute(&self, spec: &RequestSpec, ctx: &ExecutionContext) -> ExecutionResult {
        let run = self.begin();
        let mut context = ctx.clone();
        let external = std::mem::replace(&mut context.cancel, (*run.cancel).clone());
        let request = spec.clone();
        let job = glint_runtime::async_job::Job::start(async move {
            let call = HttpEngine::execute(request, &context);
            tokio::pin!(call);
            Ok(tokio::select! {
                biased;
                _ = external.cancelled() => {
                    context.cancel.cancel();
                    call.await
                }
                result = &mut call => result,
            })
        });
        let outcome = match job {
            Ok(job) => job.result().await,
            Err(error) => Err(error),
        };
        let result = outcome.unwrap_or_else(|error| ExecutionResult {
            response: None,
            traces: Vec::new(),
            assertions: Vec::new(),
            elapsed_ms: 0,
            error: Some(error),
            error_kind: Some(glint_http::HttpErrorKind::Network),
            redacted_request_preview: String::new(),
        });
        let mut guard = self.inner.lock().expect("execution slot poisoned");
        guard.history.push(ExecutionHistoryRecord {
            method: spec.method.clone(),
            url: spec.url.clone(),
            status: result.response.as_ref().map(|r| r.status),
            elapsed_ms: result.elapsed_ms,
            error: result.error.clone(),
            trace_hops: result.traces.len(),
        });
        if guard
            .active_cancel
            .as_ref()
            .is_some_and(|current| Arc::ptr_eq(current, &run.cancel))
        {
            guard.active_cancel = None;
            guard.last_result = Some(result.clone());
        }
        result
    }
}

/// View-local selection state; remains independent when duplicating a request view across panes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RequestSection {
    Params,
    Headers,
    Body,
    Response,
}

pub struct RequestItemView {
    draft: Entity<RequestDraftModel>,
    execution: RequestExecutionSlot,
    focus_handle: FocusHandle,
    active_section: RequestSection,
    scroll_y: f32,
}

impl RequestItemView {
    pub fn new(
        draft: Entity<RequestDraftModel>,
        execution: RequestExecutionSlot,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            draft,
            execution,
            focus_handle: cx.focus_handle(),
            active_section: RequestSection::Params,
            scroll_y: 0.0,
        }
    }

    pub fn draft(&self) -> &Entity<RequestDraftModel> {
        &self.draft
    }

    pub fn execution(&self) -> &RequestExecutionSlot {
        &self.execution
    }

    pub fn active_section(&self) -> RequestSection {
        self.active_section
    }

    pub fn set_active_section(&mut self, section: RequestSection) {
        self.active_section = section;
    }

    pub fn scroll_y(&self) -> f32 {
        self.scroll_y
    }

    pub fn set_scroll_y(&mut self, offset: f32) {
        self.scroll_y = offset.max(0.0);
    }

    pub fn focus_handle(&self) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for RequestItemView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        use gpui::{InteractiveElement, Styled, px, rgb};
        let p = gpui_glint::theme::active_theme(cx).palette();
        let draft = self.draft.read(cx);
        let title = draft.display_title();
        let method = draft.method.clone();
        let url = draft.url.clone();
        let dirty = draft.dirty;
        let last_summary = self.execution.last_result().map(|res| {
            if let Some(err) = res.error {
                format!("错误: {err} ({} ms)", res.elapsed_ms)
            } else if let Some(resp) = res.response {
                format!("HTTP {} · {} ms", resp.status, res.elapsed_ms)
            } else {
                format!("{} ms", res.elapsed_ms)
            }
        });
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
                    .text_size(px(12.5))
                    .text_color(rgb(p.text_muted))
                    .child(format!("{method} {url}")),
            )
            .child(
                div()
                    .text_size(px(11.5))
                    .text_color(rgb(p.text_muted))
                    .child(last_summary.unwrap_or_else(|| {
                        "只读请求摘要 · 请在 API 请求编辑器中编辑和发送".to_owned()
                    })),
            )
    }
}

/// Concrete [`ItemHandle`] for an API request tab inside a workbench pane.
pub struct ApiRequestItem {
    id: ItemId,
    resource: Option<ResourceId>,
    draft: Entity<RequestDraftModel>,
    view: Entity<RequestItemView>,
    execution: RequestExecutionSlot,
}

impl ApiRequestItem {
    pub fn new(
        id: ItemId,
        draft: Entity<RequestDraftModel>,
        execution: RequestExecutionSlot,
        cx: &mut App,
    ) -> Self {
        let resource = draft.read(cx).resource_id().ok();
        let view = cx.new(|cx| RequestItemView::new(draft.clone(), execution.clone(), cx));
        Self {
            id,
            resource,
            draft,
            view,
            execution,
        }
    }

    /// Create a split/duplicate view with a fresh [`ItemId`] sharing the same draft model
    /// and execution history while keeping view-local selection & scroll independent.
    pub fn duplicate_view(&self, new_id: ItemId, cx: &mut App) -> Self {
        Self::new(new_id, self.draft.clone(), self.execution.clone(), cx)
    }

    pub fn draft(&self) -> &Entity<RequestDraftModel> {
        &self.draft
    }

    pub fn execution(&self) -> &RequestExecutionSlot {
        &self.execution
    }

    pub fn item_view(&self) -> &Entity<RequestItemView> {
        &self.view
    }
}

impl ItemHandle for ApiRequestItem {
    fn id(&self) -> ItemId {
        self.id
    }

    fn item_type(&self) -> &'static str {
        API_REQUEST_ITEM_TYPE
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
        if self.is_dirty(cx) {
            return Task::ready(Err(SaveError::Rejected(
                "只读请求摘要无法保存更改，请在 API 请求编辑器中保存".into(),
            )));
        }
        Task::ready(Ok(()))
    }

    fn snapshot(&self, cx: &App) -> Option<SnapshotItem> {
        let draft = self.draft.read(cx);
        Some(SnapshotItem {
            id: self.id.0.to_string(),
            item_type: API_REQUEST_ITEM_TYPE.into(),
            uri: self
                .resource
                .as_ref()
                .map(|r| r.as_str().to_owned())
                .unwrap_or_default(),
            state: Some(serde_json::json!({
                "workspace": draft.workspace.as_str(),
                "request_id": draft.request_id,
                "method": draft.method,
                "url": draft.url,
            })),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bytes::Bytes;
    use http_body_util::Full;
    use hyper::{Request, Response, service::service_fn};
    use hyper_util::rt::TokioIo;
    use std::convert::Infallible;
    use tokio::net::TcpListener;

    #[gpui::test]
    fn duplicate_view_shares_draft_and_keeps_selection_independent(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            let draft = cx.new(|_| {
                RequestDraftModel::new(
                    WorkspaceId::new("demo").unwrap(),
                    "req-42",
                    "List Users",
                    "GET",
                    "https://api.example.com/users",
                )
            });
            let slot = RequestExecutionSlot::new();
            let first = ApiRequestItem::new(ItemId(1), draft.clone(), slot, cx);
            let second = first.duplicate_view(ItemId(2), cx);

            assert_ne!(first.id(), second.id());
            assert_eq!(first.resource(), second.resource());
            assert_ne!(first.view().entity_id(), second.view().entity_id());

            // Independent per-view section and scroll.
            first.item_view().update(cx, |v, _| {
                v.set_active_section(RequestSection::Headers);
                v.set_scroll_y(120.0);
            });
            second.item_view().update(cx, |v, _| {
                v.set_active_section(RequestSection::Response);
                v.set_scroll_y(40.0);
            });
            assert_eq!(
                first.item_view().read(cx).active_section(),
                RequestSection::Headers
            );
            assert_eq!(
                second.item_view().read(cx).active_section(),
                RequestSection::Response
            );

            // Editing the shared draft marks both views dirty.
            draft.update(cx, |d, _| {
                d.mark_edited("POST", "https://api.example.com/users")
            });
            assert!(first.is_dirty(cx));
            assert!(second.is_dirty(cx));
            assert_eq!(
                first.snapshot(cx).unwrap().uri,
                "glint://api/workspaces/demo/requests/req-42"
            );
        });
    }

    #[gpui::test]
    async fn summary_rejects_send_and_never_clears_dirty_on_failed_save(
        cx: &mut gpui::TestAppContext,
    ) {
        let (item, save) = cx.update(|cx| {
            let draft = cx.new(|_| {
                RequestDraftModel::new(
                    WorkspaceId::default(),
                    "request",
                    "Summary",
                    "GET",
                    "https://example.invalid",
                )
            });
            let item =
                ApiRequestItem::new(ItemId(1), draft.clone(), RequestExecutionSlot::new(), cx);
            assert!(!item.trigger_primary_action(cx));
            draft.update(cx, |draft, _| {
                draft.mark_edited("POST", "https://example.invalid")
            });
            let save = item.save(cx);
            (item, save)
        });
        assert!(matches!(save.await, Err(SaveError::Rejected(_))));
        cx.update(|cx| assert!(item.is_dirty(cx)));
        assert!(item.execution().history().is_empty());
    }

    #[tokio::test]
    async fn superseded_completion_cannot_replace_latest_result_or_cancel_handle() {
        use std::task::{Context, Waker};
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let slow = RequestSpec {
            url: format!("http://{}/pending", listener.local_addr().unwrap()),
            ..Default::default()
        };
        let slot = RequestExecutionSlot::new();
        let ctx = ExecutionContext::default();
        let mut first = std::pin::pin!(slot.execute(&slow, &ctx));
        assert!(
            first
                .as_mut()
                .poll(&mut Context::from_waker(Waker::noop()))
                .is_pending()
        );
        let latest = slot.execute(&RequestSpec::default(), &ctx).await;
        assert_eq!(
            latest.error_kind,
            Some(glint_http::HttpErrorKind::InvalidRequest)
        );
        let mut third = std::pin::pin!(slot.execute(&slow, &ctx));
        assert!(
            third
                .as_mut()
                .poll(&mut Context::from_waker(Waker::noop()))
                .is_pending()
        );
        assert_eq!(
            first.await.error_kind,
            Some(glint_http::HttpErrorKind::Cancelled)
        );
        assert_eq!(slot.last_result(), Some(latest));
        assert!(slot.cancel_in_flight());
        assert_eq!(
            third.await.error_kind,
            Some(glint_http::HttpErrorKind::Cancelled)
        );
        assert!(!ctx.cancel.is_cancelled());
        assert!(!slot.cancel_in_flight());
        assert_eq!(slot.history().len(), 3);
    }

    #[test]
    fn execution_slot_runs_glint_http_and_records_history_once() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let addr = listener.local_addr().unwrap();
            let server = tokio::spawn(async move {
                let (stream, _) = listener.accept().await.unwrap();
                let service = service_fn(|_req: Request<hyper::body::Incoming>| async {
                    Ok::<_, Infallible>(
                        Response::builder()
                            .status(200)
                            .header("content-type", "application/json")
                            .body(Full::new(Bytes::from_static(br#"{"ok":true}"#)))
                            .unwrap(),
                    )
                });
                let _ = hyper::server::conn::http1::Builder::new()
                    .serve_connection(TokioIo::new(stream), service)
                    .await;
            });

            let slot = RequestExecutionSlot::new();
            let spec = RequestSpec {
                method: "GET".into(),
                url: format!("http://{addr}/health"),
                headers: Vec::new(),
                body: glint_http::RequestBody::None,
                credential_ref: None,
                skip_tls_verification: false,
                timeout_ms: 5_000,
                max_redirects: 5,
                assertions: Vec::new(),
            };
            let ctx = ExecutionContext::default();
            let result = slot.execute(&spec, &ctx).await;

            assert_eq!(result.response.as_ref().map(|r| r.status), Some(200));
            assert!(result.error.is_none());
            let history = slot.history();
            assert_eq!(history.len(), 1);
            assert_eq!(history[0].status, Some(200));
            assert!(history[0].trace_hops >= 1);

            // Pre-cancelled context records cancellation without hitting network.
            let cancelled_ctx = ExecutionContext::default();
            cancelled_ctx.cancel.cancel();
            let cancelled = slot.execute(&spec, &cancelled_ctx).await;
            assert!(cancelled.error.is_some());
            assert_eq!(slot.history().len(), 2);

            let _ = server.await;
        });
    }
}
