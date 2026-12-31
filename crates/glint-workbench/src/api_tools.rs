//! Asynchronous model-runtime to GPUI bridge. No MCP server or socket is involved.
#[allow(unused_imports)]
use crate::ModuleKind;
use glint_agent::host_tools::{HostToolFuture, HostTools};
use gpui::{Context, Entity, Task};
use serde_json::Value;
use std::{
    sync::{
        Arc, RwLock,
        atomic::{AtomicU8, Ordering},
    },
    time::{Duration, Instant},
};

const TIMEOUT: Duration = Duration::from_secs(30);
const QUEUED: u8 = 0;
const STARTED: u8 = 1;
const CANCELLED: u8 = 2;

struct Invocation {
    #[allow(dead_code)]
    id: String,
    name: String,
    arguments: Value,
    deadline: Instant,
    state: Arc<AtomicU8>,
    reply: async_channel::Sender<Result<Value, String>>,
}

// Dropping a model turn atomically cancels only calls which have not started.
// Running API operations retain their own explicit cancel/status tools.
struct Pending(Arc<AtomicU8>);
impl Drop for Pending {
    fn drop(&mut self) {
        let _ = self
            .0
            .compare_exchange(QUEUED, CANCELLED, Ordering::SeqCst, Ordering::SeqCst);
    }
}
impl Invocation {
    fn try_start(&self) -> bool {
        !self.reply.is_closed()
            && Instant::now() < self.deadline
            && self
                .state
                .compare_exchange(QUEUED, STARTED, Ordering::SeqCst, Ordering::SeqCst)
                .is_ok()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ToolTarget {
    Db,
    Review,
    Plugin,
    Api,
}

fn route_tool(name: &str) -> ToolTarget {
    if name.starts_with("glint_db_") {
        ToolTarget::Db
    } else if name.starts_with("glint_review_") {
        ToolTarget::Review
    } else if name.starts_with("plugin_") {
        ToolTarget::Plugin
    } else {
        ToolTarget::Api
    }
}

fn spawn_prepared_job<F>(
    job: Result<F, String>,
    deadline: Instant,
    reply: async_channel::Sender<Result<Value, String>>,
    cx: &mut gpui::AsyncApp,
) where
    F: FnOnce() -> Result<Value, String> + Send + 'static,
{
    match job {
        Ok(job) => cx
            .background_executor()
            .spawn(async move {
                if !reply.is_closed() && Instant::now() < deadline {
                    let _ = reply.try_send(job());
                }
            })
            .detach(),
        Err(error) => {
            let _ = reply.try_send(Err(error));
        }
    }
}

pub struct ApiTools {
    sender: async_channel::Sender<Invocation>,
    timeout: Duration,
    plugin_catalog: Arc<RwLock<Vec<Value>>>,
}

impl ApiTools {
    #[cfg(feature = "api")]
    pub fn connect(
        api: Option<&Entity<glint_api::ApiView>>,
        plugin_host: &Entity<glint_plugin_host::PluginHost>,
        cx: &mut Context<super::Workbench>,
    ) -> (Arc<dyn HostTools>, Task<()>, gpui::Subscription) {
        Self::connect_inner(api, plugin_host, cx)
    }

    #[cfg(not(feature = "api"))]
    pub fn connect(
        _api: Option<()>,
        plugin_host: &Entity<glint_plugin_host::PluginHost>,
        cx: &mut Context<super::Workbench>,
    ) -> (Arc<dyn HostTools>, Task<()>, gpui::Subscription) {
        Self::connect_inner(plugin_host, cx)
    }

    fn connect_inner(
        #[cfg(feature = "api")] api: Option<&Entity<glint_api::ApiView>>,
        plugin_host: &Entity<glint_plugin_host::PluginHost>,
        cx: &mut Context<super::Workbench>,
    ) -> (Arc<dyn HostTools>, Task<()>, gpui::Subscription) {
        let (sender, receiver) = async_channel::bounded::<Invocation>(32);
        let plugin_catalog = Arc::new(RwLock::new(
            plugin_host.read(cx).agent_plugin_tool_catalog(),
        ));
        let mut last_fp = plugin_host.read(cx).plugin_sync_fingerprint();
        let snapshot = plugin_catalog.clone();
        let subscription = cx.observe(plugin_host, move |_, host, cx| {
            let host_ref = host.read(cx);
            let fp = host_ref.plugin_sync_fingerprint();
            if fp == last_fp {
                return;
            }
            last_fp = fp;
            let catalog = host_ref.agent_plugin_tool_catalog();
            if let Ok(mut snapshot) = snapshot.write() {
                *snapshot = catalog;
            }
        });
        let workbench = cx.entity().downgrade();
        // Register `glint_review_*` on the live loopback MCP server so external MCP clients
        // (`glint-workbench --mcp`) share the exact same tools, audit log, and live UI sync.
        #[cfg(all(feature = "api", feature = "review"))]
        if let Some(api) = api {
            let mcp_workbench = workbench.clone();
            api.update(cx, |api, _| {
                api.register_extra_mcp_tools(
                    glint_review::agent_tools::tool_catalog(),
                    Arc::new(move |name, arguments, cx| {
                        if !name.starts_with("glint_review_") {
                            return None;
                        }
                        let default_repo = mcp_workbench
                            .read_with(cx, |wb, cx| wb.agent.read(cx).active_browser_project_root(cx))
                            .ok()
                            .flatten();
                        let result = glint_review::agent_tools::execute_tool(
                            name,
                            arguments,
                            default_repo.as_deref(),
                        );
                        if result.is_ok() && glint_review::agent_tools::is_mutating_tool(name) {
                            let wb = mcp_workbench.clone();
                            cx.defer(move |cx| {
                                let _ = wb.update(cx, |wb, cx| {
                                    if let Some(review) = wb
                                        .views
                                        .get::<glint_review::ReviewWorkspace>(ModuleKind::Review)
                                    {
                                        review.update(cx, |review, cx| review.reload_rules(cx));
                                    }
                                });
                            });
                        }
                        Some(result)
                    }),
                );
            });
        }
        #[cfg(feature = "api")]
        let api = api.map(|e| e.downgrade());
        let plugin_host = plugin_host.downgrade();
        let task = cx.spawn(async move |_, cx| {
            #[cfg(not(any(feature = "db", feature = "review")))]
            let _ = &workbench;
            while let Ok(call) = receiver.recv().await {
                // A cancelled model turn must not execute mutations still waiting in the queue.
                if !call.try_start() {
                    if Instant::now() >= call.deadline {
                        let _ = call
                            .reply
                            .try_send(Err("API 工具排队超时，未开始执行".into()));
                    }
                    continue;
                }
                match route_tool(&call.name) {
                    ToolTarget::Db => {
                        #[cfg(feature = "db")]
                        {
                            let job = workbench
                                .update(cx, |workbench, cx| {
                                    workbench
                                        .module_entity::<glint_db::DbWorkspace>(ModuleKind::Db, cx)
                                        .read(cx)
                                        .prepare_agent_tool(&call.name, call.arguments)
                                })
                                .unwrap_or_else(|_| Err("数据库工作区已关闭".into()));
                            spawn_prepared_job(job, call.deadline, call.reply, cx);
                        }
                        #[cfg(not(feature = "db"))]
                        {
                            let _ = call.reply.try_send(Err("当前构建未启用数据库模块".into()));
                        }
                    }
                    ToolTarget::Review => {
                        #[cfg(feature = "review")]
                        {
                            let default_repo = workbench
                                .read_with(cx, |workbench, cx| {
                                    workbench.agent.read(cx).active_browser_project_root(cx)
                                })
                                .ok()
                                .flatten();
                            let name = call.name;
                            let arguments = call.arguments;
                            let deadline = call.deadline;
                            let reply = call.reply;
                            let wb = workbench.clone();
                            let mutating = glint_review::agent_tools::is_mutating_tool(&name);
                            cx.spawn(async move |cx| {
                                let outcome = cx
                                    .background_executor()
                                    .spawn(async move {
                                        glint_review::agent_tools::execute_tool(
                                            &name,
                                            arguments,
                                            default_repo.as_deref(),
                                        )
                                    })
                                    .await;
                                let should_reload = mutating && outcome.is_ok();
                                if !reply.is_closed() && Instant::now() < deadline {
                                    let _ = reply.try_send(outcome);
                                }
                                if should_reload {
                                    let _ = wb.update(cx, |wb, cx| {
                                        if let Some(review) = wb
                                            .views
                                            .get::<glint_review::ReviewWorkspace>(ModuleKind::Review)
                                        {
                                            review.update(cx, |review, cx| review.reload_rules(cx));
                                        }
                                    });
                                }
                            })
                            .detach();
                        }
                        #[cfg(not(feature = "review"))]
                        {
                            let _ = call.reply.try_send(Err("当前构建未启用代码审查模块".into()));
                        }
                    }
                    ToolTarget::Plugin => {
                        let job = plugin_host
                            .read_with(cx, |host, _| {
                                host.prepare_agent_plugin_tool(&call.name, call.arguments)
                            })
                            .unwrap_or_else(|_| Err("插件宿主已关闭".into()));
                        spawn_prepared_job(job, call.deadline, call.reply, cx);
                    }
                    ToolTarget::Api => {
                        #[cfg(feature = "api")]
                        {
                            let result = api
                                .as_ref()
                                .and_then(|api| {
                                    api.update(cx, |api, cx| {
                                        api.execute_host_tool(
                                            call.id,
                                            call.name,
                                            call.arguments,
                                            call.deadline,
                                            cx,
                                        )
                                    })
                                    .ok()
                                })
                                .unwrap_or_else(|| Err("API 工作区已关闭".into()));
                            let _ = call.reply.try_send(result);
                        }
                        #[cfg(not(feature = "api"))]
                        {
                            let _ = call.reply.try_send(Err("当前构建未启用 API 模块".into()));
                        }
                    }
                }
            }
        });
        (
            Arc::new(Self {
                sender,
                timeout: TIMEOUT,
                plugin_catalog,
            }),
            task,
            subscription,
        )
    }
}

impl HostTools for ApiTools {
    fn catalog(&self) -> Vec<Value> {
        let mut tools = Vec::new();
        #[cfg(feature = "api")]
        tools.extend(glint_api::ApiView::tool_catalog());
        #[cfg(feature = "db")]
        tools.extend(glint_db::DbWorkspace::agent_tool_catalog());
        #[cfg(feature = "review")]
        tools.extend(glint_review::agent_tools::tool_catalog());
        if let Ok(plugin_catalog) = self.plugin_catalog.read() {
            tools.extend(plugin_catalog.iter().cloned());
        }
        tools
    }

    fn call(&self, id: String, name: String, arguments: Value) -> HostToolFuture {
        let sender = self.sender.clone();
        let timeout = self.timeout;
        Box::pin(async move {
            let (reply, result) = async_channel::bounded(1);
            let state = Arc::new(AtomicU8::new(QUEUED));
            let _pending = Pending(state.clone());
            let call = Invocation {
                state: state.clone(),
                id,
                name,
                arguments,
                deadline: Instant::now() + timeout,
                reply,
            };
            tokio::time::timeout(timeout, async move {
                sender
                    .send(call)
                    .await
                    .map_err(|_| "API 工作区已关闭".to_owned())?;
                let value = result
                    .recv()
                    .await
                    .map_err(|_| "API 工具调用已取消或工作区已关闭".to_owned())??;
                serde_json::to_string(&value).map_err(|error| error.to_string())
            })
            .await
            .map_err(|_| {
                if state.compare_exchange(QUEUED, CANCELLED, Ordering::SeqCst, Ordering::SeqCst).is_ok() {
                    "API 工具排队超时，未开始执行".to_owned()
                } else {
                    "API 工具等待结果超时，调用已开始，结果尚未确认；请查询状态或调用历史，勿直接重试写操作".to_owned()
                }
            })?
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn route_tool_dispatches_by_namespace_prefix() {
        assert_eq!(route_tool("glint_db_query"), ToolTarget::Db);
        assert_eq!(route_tool("glint_review_add_rule"), ToolTarget::Review);
        assert_eq!(route_tool("plugin_demo_action"), ToolTarget::Plugin);
        assert_eq!(route_tool("glint_request_send"), ToolTarget::Api);
    }

    #[tokio::test]
    async fn bridge_returns_results_and_cancelled_call_closes_its_reply() {
        let (sender, receiver) = async_channel::bounded::<Invocation>(2);
        let tools = ApiTools {
            sender,
            timeout: TIMEOUT,
            plugin_catalog: Default::default(),
        };
        let first = tokio::spawn(tools.call(
            "first".into(),
            "glint_workspace_get".into(),
            serde_json::json!({}),
        ));
        let call = receiver.recv().await.unwrap();
        assert_eq!(call.id, "first");
        call.reply
            .send(Ok(serde_json::json!({"live":true})))
            .await
            .unwrap();
        assert_eq!(first.await.unwrap().unwrap(), r#"{"live":true}"#);
        let pending = tokio::spawn(tools.call(
            "cancelled".into(),
            "glint_request_send".into(),
            serde_json::json!({}),
        ));
        let call = receiver.recv().await.unwrap();
        pending.abort();
        assert!(pending.await.unwrap_err().is_cancelled());
        assert!(call.reply.is_closed());
        assert!(!call.try_start());
        drop(receiver);
        assert!(
            tools
                .call(
                    "closed".into(),
                    "glint_workspace_get".into(),
                    serde_json::json!({})
                )
                .await
                .unwrap_err()
                .contains("已关闭")
        );
    }
    #[tokio::test]
    async fn timeout_distinguishes_queued_from_started_calls() {
        let (sender, receiver) = async_channel::bounded::<Invocation>(2);
        let tools = ApiTools {
            sender,
            timeout: Duration::from_millis(100),
            plugin_catalog: Default::default(),
        };
        let queued = tokio::spawn(tools.call(
            "queued".into(),
            "glint_request_send".into(),
            serde_json::json!({}),
        ));
        let call = receiver.recv().await.unwrap();
        assert!(queued.await.unwrap().unwrap_err().contains("未开始执行"));
        assert!(!call.try_start());
        let started = tokio::spawn(tools.call(
            "started".into(),
            "glint_request_send".into(),
            serde_json::json!({}),
        ));
        let call = receiver.recv().await.unwrap();
        assert!(call.try_start());
        assert!(!call.try_start());
        assert!(started.await.unwrap().unwrap_err().contains("勿直接重试"));
    }
}
