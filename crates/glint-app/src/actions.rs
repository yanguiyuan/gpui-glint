use crate::{
    Applications, Job, JobTarget,
    backend::{Action, Inventory, MaintenanceOp, Manager, Operation, Row},
    catalog::{Category, Tool},
    proxy, workspace,
};
use gpui::{Context, px};
use std::sync::{Arc, atomic::Ordering};
use std::time::Instant;

impl Applications {
    pub(crate) fn refresh(&mut self, cx: &mut Context<Self>) {
        if self.scanning {
            self.rescan = true;
            return;
        }
        self.scanning = true;
        cx.notify();
        let task = cx.background_executor().spawn(async { Inventory::scan() });
        cx.spawn(async move |weak, cx| {
            let mut inventory = task.await;
            let _ = weak.update(cx, |page, cx| {
                page.scanning = false;
                if std::mem::take(&mut page.rescan) {
                    page.refresh(cx);
                } else {
                    inventory.outdated = page.inventory.outdated.clone();
                    page.inventory = Arc::new(inventory);
                    page.recompute_workspace_report();
                    page.rebuild_cache();
                    let should_check = !page.auto_outdated_checked
                        && (page.inventory.has_mise()
                            || page.inventory.has_brew()
                            || page.inventory.has_winget()
                            || page.inventory.paths.npm.is_some());
                    if should_check {
                        page.auto_outdated_checked = true;
                        page.check_outdated(cx);
                    }
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(crate) fn check_outdated(&mut self, cx: &mut Context<Self>) {
        if self.checking_outdated {
            return;
        }
        self.checking_outdated = true;
        cx.notify();
        let paths = self.inventory.paths.clone();
        let task = cx.background_executor().spawn(async move {
            let proxy = proxy::Proxy::detect();
            let status = proxy.status.clone();
            let outdated = Inventory::check_outdated_with_paths(&paths, &proxy);
            (outdated, status)
        });
        cx.spawn(async move |weak, cx| {
            let (outdated, status) = task.await;
            let _ = weak.update(cx, |page, cx| {
                page.checking_outdated = false;
                page.last_proxy_status = Some(status);
                page.inventory = Arc::new(page.inventory.with_outdated(outdated));
                page.rebuild_cache();
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn detect_proxy_now(&mut self, cx: &mut Context<Self>) {
        let task = cx
            .background_executor()
            .spawn(async { proxy::Proxy::detect().status });
        cx.spawn(async move |weak, cx| {
            let status = task.await;
            let _ = weak.update(cx, |page, cx| {
                page.last_proxy_status = Some(status);
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn load_remote_versions(&mut self, tool_id: String, cx: &mut Context<Self>) {
        if self.loading_versions.as_deref() == Some(tool_id.as_str()) {
            return;
        }
        self.loading_versions = Some(tool_id.clone());
        cx.notify();
        let tid = tool_id.clone();
        let paths = self.inventory.paths.clone();
        let task = cx.background_executor().spawn(async move {
            let proxy = proxy::Proxy::detect();
            Inventory::list_remote_versions_with_paths(&paths, &tid, &proxy)
        });
        cx.spawn(async move |weak, cx| {
            let res = task.await;
            let _ = weak.update(cx, |page, cx| {
                if page.loading_versions.as_deref() == Some(tool_id.as_str()) {
                    page.loading_versions = None;
                }
                page.remote_versions.insert(tool_id, res);
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn run_brew_search(&mut self, query: String, cx: &mut Context<Self>) {
        let q = query.trim().to_string();
        if q.is_empty() || self.brew_search_loading {
            return;
        }
        self.brew_search_query = q.clone();
        self.brew_search_loading = true;
        self.brew_search_results.clear();
        cx.notify();
        let paths = self.inventory.paths.clone();
        let task = cx.background_executor().spawn(async move {
            let proxy = proxy::Proxy::detect();
            Inventory::search_brew_with_paths(&paths, &q, &proxy)
        });
        cx.spawn(async move |weak, cx| {
            let res = task.await;
            let _ = weak.update(cx, |page, cx| {
                page.brew_search_loading = false;
                if let Ok(items) = res {
                    page.brew_search_results = items;
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn import_snapshot_text(&mut self, text: &str, cx: &mut Context<Self>) {
        let specs = workspace::parse_import_spec(text);
        if specs.is_empty() {
            self.snapshot_import_feedback = Some("未解析到有效条目，请检查格式".into());
            cx.notify();
            return;
        }
        let mut ops = Vec::new();
        let mut skipped = 0;
        for (tool_id, ver) in specs {
            let can_mise = self.inventory.has_mise() && self.inventory.registry.contains(&tool_id);
            if !can_mise {
                skipped += 1;
                continue;
            }
            let tool = self
                .tools
                .iter()
                .find(|t| t.id == tool_id)
                .cloned()
                .unwrap_or_else(|| Tool {
                    id: tool_id.clone(),
                    name: tool_id.clone(),
                    description: "快照导入的工具".into(),
                    category: Category::OtherInstalled,
                    homepage: None,
                    executable: Some(tool_id.clone()),
                    plugin: None,
                    winget: None,
                    brew: None,
                    is_cask: false,
                    is_extra: true,
                });
            let row = Row {
                tool,
                manager: Manager::Mise,
                package: tool_id,
                version: None,
                active_ver: None,
                outdated: None,
                old_versions: Vec::new(),
                local_versions: Vec::new(),
                available: true,
                mise_slots: Vec::new(),
                bin_path: None,
            };
            let action = if ver == "latest" {
                Action::Install
            } else {
                Action::InstallVersion(ver)
            };
            ops.push(Operation(row, action));
        }
        if ops.is_empty() {
            self.snapshot_import_feedback =
                Some(format!("跳过 {skipped} 项（当前 mise 注册表不可用）"));
            cx.notify();
            return;
        }
        let count = ops.len();
        self.snapshot_open = false;
        self.pending_batch = Some(ops);
        self.snapshot_import_feedback =
            Some(format!("已准备 {count} 项安装（跳过 {skipped} 项）"));
        cx.notify();
    }

    pub(crate) fn active(&self, row: &Row) -> Option<&Job> {
        self.jobs.iter().find(|job| {
            job.result.is_none()
                && matches!(&job.target, JobTarget::Op(op) if op.0.same_target(row))
        })
    }

    pub(crate) fn cancel_job(&mut self, id: usize, cx: &mut Context<Self>) {
        if let Some(job) = self.jobs.iter().find(|j| j.id == id && j.result.is_none()) {
            job.cancel.store(true, Ordering::Relaxed);
            cx.notify();
        }
    }

    pub(crate) fn retry_target(&mut self, target: JobTarget, cx: &mut Context<Self>) {
        match target {
            JobTarget::Op(op) => self.run(op, cx),
            JobTarget::Maintenance(op) => self.run_maintenance(op, cx),
        }
    }

    pub(crate) fn spawn_job(&mut self, job: Job, cx: &mut Context<Self>) {
        let id = job.id;
        let cancel = job.cancel.clone();
        let target = job.target.clone();
        let inv_snapshot = self.inventory.clone();
        let paths = self.inventory.paths.clone();
        self.selected = Some(id);
        self.drawer_open = true;
        if self.jobs.len() >= 16
            && let Some(idx) = self.jobs.iter().position(|j| j.result.is_some())
        {
            self.jobs.remove(idx);
        }
        self.jobs.push(job);
        cx.notify();

        let (tx, rx) = async_channel::bounded(128);
        let task = cx.background_executor().spawn(async move {
            let proxy = proxy::Proxy::detect();
            let _ = tx.send(proxy.status.clone()).await;
            match target {
                JobTarget::Op(op) => inv_snapshot.execute_cancellable(&op, tx, &proxy, cancel),
                JobTarget::Maintenance(op) => {
                    Inventory::execute_maintenance_with_paths(&paths, &op, tx, &proxy, cancel)
                }
            }
        });
        cx.spawn(async move |weak, cx| {
            let status = rx.recv().await.ok();
            let _ = weak.update(cx, |page, cx| {
                if let Some(s) = &status {
                    page.last_proxy_status = Some(s.clone());
                }
                if let Some(job) = page.jobs.iter_mut().find(|j| j.id == id) {
                    job.proxy_status = status;
                }
                cx.notify();
            });
            while let Ok(first) = rx.recv().await {
                let _ = weak.update(cx, |page, cx| {
                    let Some(job) = page.jobs.iter_mut().find(|j| j.id == id) else {
                        return;
                    };
                    let follow = job.scroll.max_offset().y + job.scroll.offset().y <= px(2.);
                    for line in std::iter::once(first)
                        .chain(std::iter::from_fn(|| rx.try_recv().ok()).take(128))
                    {
                        if job.lines.len() == 150 {
                            job.lines.pop_front();
                        }
                        job.lines.push_back(line);
                    }
                    if follow {
                        job.scroll.scroll_to_bottom();
                    }
                    cx.notify();
                });
            }
            let result = task.await;
            let _ = weak.update(cx, |page, cx| {
                if let Some(job) = page.jobs.iter_mut().find(|j| j.id == id) {
                    job.result = Some(result);
                    job.finished_at = Some(Instant::now());
                }
                page.refresh(cx);
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn run(&mut self, op: Operation, cx: &mut Context<Self>) {
        self.pending = None;
        if self.active(&op.0).is_some() {
            return;
        }
        self.next_job += 1;
        let id = self.next_job;
        self.jobs.retain(|job| {
            job.result.is_none()
                || !matches!(&job.target, JobTarget::Op(existing) if existing.0 == op.0)
        });
        let job = Job::new_operation(id, op);
        self.spawn_job(job, cx);
    }

    pub(crate) fn run_maintenance(&mut self, op: MaintenanceOp, cx: &mut Context<Self>) {
        self.pending_maintenance = None;
        self.next_job += 1;
        let id = self.next_job;
        let job = Job::new_maintenance(id, op);
        self.spawn_job(job, cx);
    }

}
