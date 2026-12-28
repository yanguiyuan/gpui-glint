//! User-facing events share the transcript's width and scroll position, but
//! never become prompt messages or change conversation indices.
use super::*;
use chrono::{DateTime, Local};

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub(crate) struct ModelChange {
    at: DateTime<Local>,
    from: String,
    to: String,
}

pub(super) type Changes = std::collections::BTreeMap<usize, Vec<ModelChange>>;

pub(super) struct Selection {
    source: String,
    provider: String,
    model: String,
    label: String,
}

impl Selection {
    pub(super) fn compact_label(&self) -> String {
        truncate_chars(short_model_name(&self.label), 26)
    }

    fn display(&self, qualify: bool) -> String {
        if qualify && !self.provider.is_empty() {
            format!("{} · {}", self.provider, self.label)
        } else {
            self.label.clone()
        }
    }
}

enum Kind<'a> {
    Model(&'a ModelChange),
    Compact,
    Pause,
    Error(Option<&'a str>),
}

fn http_detail(detail: &str) -> (Option<&str>, &str) {
    if let Some((code, message)) = detail.split_once('：')
        && code
            .strip_prefix("HTTP ")
            .or_else(|| code.strip_prefix("ChatGPT HTTP "))
            .is_some_and(|n| n.len() == 3 && n.bytes().all(|b| b.is_ascii_digit()))
        && !message.trim().is_empty()
    {
        return (Some(code), message.trim());
    }
    (None, detail)
}

impl AgentWorkspace {
    pub(super) fn feed_selection(&self, cx: &App) -> Option<Selection> {
        let id = self.history.active;
        if let Some(agent) = self.session_external_agent(id) {
            let model = self.session_external_model(id).unwrap_or_default();
            let label = self
                .external_agent_ui
                .read(cx)
                .catalog
                .agents
                .get(&agent)
                .and_then(|config| config.models.iter().find(|m| m.id == model))
                .map(|m| m.display_name().to_owned())
                .unwrap_or_else(|| {
                    if model.is_empty() {
                        "默认模型".into()
                    } else {
                        model.clone()
                    }
                });
            return Some(Selection {
                source: format!("external:{agent}"),
                provider: agent,
                model,
                label,
            });
        }
        let config = self.session_model(id, self.provider.clone()).ok()?;
        config.enabled.then(|| Selection {
            source: config.id.to_string(),
            provider: config.name,
            label: if config.model.is_empty() {
                "默认模型".into()
            } else {
                config.model.clone()
            },
            model: config.model,
        })
    }

    pub(super) fn record_model_change(
        &mut self,
        before: Option<Selection>,
        cx: &mut Context<Self>,
    ) {
        let (Some(before), Some(after)) = (before, self.feed_selection(cx)) else {
            return;
        };
        if before.source == after.source && before.model == after.model {
            return;
        }
        let qualify = before.source != after.source;
        let session = self.history.active_mut();
        let boundary = session.messages.len();
        let changes = session.model_changes.entry(boundary).or_default();
        // Before the first prompt only the final selection is relevant.
        if boundary == 0 {
            changes.clear();
        }
        changes.push(ModelChange {
            at: Local::now(),
            from: before.display(qualify),
            to: after.display(qualify),
        });
        let id = session.id;
        self.save_session(id, cx);
        scroll_follow::follow_if_at_bottom(&self.layout.scroll);
        cx.notify();
    }

    fn system_heading(&self, kind: Kind<'_>, title: &str, time: Option<String>, cx: &App) -> gpui::Div {
        let p = self.theme(cx).palette();
        let tokens = self.theme(cx).tokens();
        let (icon, color) = match kind {
            Kind::Model(_) => (Icon::Shuffle, p.accent),
            Kind::Compact => (Icon::Collapse, p.text_muted),
            Kind::Pause => (Icon::Pause, p.text_muted),
            Kind::Error(_) => (Icon::Close, tokens.danger),
        };
        div()
            .w_full()
            .min_w_0()
            .flex()
            .items_center()
            .gap(px(6.))
            .flex_wrap()
            .text_size(px(12.5))
            .line_height(px(18.))
            .text_color(rgb(p.text_muted))
            .child(
                div()
                    .size(px(18.))
                    .flex_shrink_0()
                    .rounded_full()
                    .bg(gpui::rgba((color << 8) | 0x16))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(icon.render(12.).text_color(rgb(color))),
            )
            .child(
                div()
                    .min_w_0()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(rgb(if matches!(kind, Kind::Error(_)) {
                        tokens.danger
                    } else {
                        tokens.text_secondary
                    }))
                    .child(title.to_owned()),
            )
            .map(|row| match kind {
                Kind::Model(change) => row
                    .child(
                        div()
                            .min_w_0()
                            .text_size(px(12.))
                            .child(change.from.clone()),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .child("→")
                            .child(
                                div()
                                    .min_w_0()
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(rgb(p.text))
                                    .child(change.to.clone()),
                            ),
                    ),
                Kind::Error(Some(code)) => row.child(
                    div()
                        .flex_shrink_0()
                        .rounded(px(4.))
                        .px_1p5()
                        .text_size(px(11.))
                        .bg(rgb(p.surface_subtle))
                        .child(code.to_owned()),
                ),
                _ => row,
            })
            .when_some(time, |row, time| {
                row.child(
                    div()
                        .flex_shrink_0()
                        .text_size(px(11.))
                        .child(format!("·  {time}")),
                )
            })
    }

    fn system_row(&self) -> gpui::Div {
        div()
            .w_full()
            .max_w(px(800.))
            .min_w_0()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .gap_1()
            .py_1()
    }

    pub(super) fn system_events(&self, boundary: usize, legacy: bool, cx: &App) -> Vec<gpui::Div> {
        let session = self.history.active();
        let compacted = boundary
            .checked_sub(1)
            .and_then(|index| session.messages.get(index))
            .and_then(|message| message.compacted_at);
        let mut rows = Vec::new();
        let mut insert_at = 0;
        if let Some(changes) = session.model_changes.get(&boundary) {
            for change in changes {
                if compacted.is_some_and(|at| change.at < at) {
                    insert_at += 1;
                }
                rows.push(
                    self.system_row()
                        .debug_selector(|| "system-model-change".into())
                        .child(self.system_heading(
                            Kind::Model(change),
                            "已切换模型",
                            Some(change.at.format("%H:%M").to_string()),
                            cx,
                        )),
                );
            }
        }
        if legacy || compacted.is_some() {
            let latest = legacy
                || session.messages[boundary..]
                    .iter()
                    .all(|m| m.compacted_at.is_none());
            let title = session
                .compaction
                .as_ref()
                .filter(|_| latest)
                .map(|summary| format!("已压缩前 {} 条消息的上下文", summary.through))
                .unwrap_or_else(|| "已压缩早期上下文".into());
            rows.insert(
                insert_at,
                self.system_row()
                    .debug_selector(|| "context-compacted".into())
                    .child(self.system_heading(
                        Kind::Compact,
                        &title,
                        compacted.map(|time| time.format("%H:%M").to_string()),
                        cx,
                    )),
            );
        }
        rows
    }

    pub(super) fn notice_card(
        &self,
        index: usize,
        text: &str,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let message = &self.history.active().messages[index];
        let (kind, title, detail) = if let Some(detail) = text.strip_prefix("请求失败：") {
            let (code, detail) = http_detail(detail);
            (Kind::Error(code), "回复失败", Some(detail))
        } else if let Some(detail) = text.strip_prefix("请求未启动：") {
            (Kind::Error(None), "未能发送消息", Some(detail))
        } else if message.checkpoint {
            (
                Kind::Pause,
                "已恢复检查点",
                Some("上次任务意外中断，请先核对工具执行结果再继续。"),
            )
        } else {
            (Kind::Pause, text, None)
        };
        self.system_row()
            .debug_selector(|| "system-notice".into())
            .child(self.system_heading(kind, title, Some(message.time.format("%H:%M").to_string()), cx))
            .when_some(detail, |row, detail| {
                row.child(
                    div()
                        .w_full()
                        .min_w_0()
                        .pl(px(24.))
                        .child(self.markdown_text(
                            format!("{}:{index}:notice", self.history.active),
                            detail,
                            cx,
                        )),
                )
            })
    }

    pub(super) fn current_system_errors(&self, cx: &mut Context<Self>) -> Vec<gpui::Div> {
        let mut rows = Vec::new();
        for (error, dismiss, selector) in [
            (&self.provider_error, true, "provider-error-banner"),
            (&self.storage_error, false, "storage-error-banner"),
        ] {
            let Some(error) = error else { continue };
            let (title, detail) = if !dismiss && error.starts_with("无法读取会话记录") {
                (
                    "会话读取失败",
                    error.strip_prefix("无法读取会话记录：").unwrap_or(error),
                )
            } else if !dismiss {
                (
                    "保存失败",
                    error.strip_prefix("会话保存失败：").unwrap_or(error),
                )
            } else if let Some(detail) = error.strip_prefix("会话压缩失败：") {
                ("上下文压缩失败", detail)
            } else {
                ("操作未完成", error.as_str())
            };
            rows.push(
                self.system_row()
                    .debug_selector(move || selector.into())
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(div().flex_1().min_w_0().child(self.system_heading(
                                Kind::Error(None),
                                title,
                                None,
                                cx,
                            )))
                            .when(!dismiss && self.storage_readable, |row| {
                                row.child(
                                    Button::new("立即重试")
                                        .icon(Icon::Refresh)
                                        .kind(ButtonKind::Ghost)
                                        .size(ButtonSize::Small)
                                        .theme(self.theme(cx))
                                        .render()
                                        .id("retry-session-save")
                                        .debug_selector(|| "retry-session-save".into())
                                        .on_click(cx.listener(|this, _, _, _| this.retry_save())),
                                )
                            })
                            .when(dismiss, |row| {
                                row.child(
                                    IconButton::new(Icon::Close, "关闭提示")
                                        .plain()
                                        .theme(self.theme(cx))
                                        .render()
                                        .id("dismiss-system-error")
                                        .debug_selector(|| "dismiss-system-error".into())
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.provider_error = None;
                                            cx.notify();
                                        })),
                                )
                            }),
                    )
                    .child(
                        div()
                            .w_full()
                            .min_w_0()
                            .pl(px(24.))
                            .whitespace_normal()
                            .text_size(px(12.5))
                            .line_height(px(19.))
                            .text_color(rgb(self.theme(cx).palette().text))
                            .child(detail.to_owned()),
                    ),
            );
        }
        rows
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn http_status_is_separate_from_the_actionable_message() {
        assert_eq!(
            http_detail("HTTP 403：认证失败，请检查 API Key 与访问权限"),
            (Some("HTTP 403"), "认证失败，请检查 API Key 与访问权限")
        );
        assert_eq!(
            http_detail("连接失败：稍后重试"),
            (None, "连接失败：稍后重试")
        );
        assert_eq!(http_detail("HTTP 403："), (None, "HTTP 403："));
    }

    #[gpui::test]
    fn switch_is_display_only_and_preserves_failed_turn_recovery(cx: &mut gpui::TestAppContext) {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("sessions.json");
        let host = cx.new(|cx| AgentWorkspace::with_path(path.clone(), cx));
        host.update(cx, |host, cx| {
            let config = provider::Config {
                name: "Test".into(),
                model: "alpha".into(),
                models: vec!["alpha".into(), "beta".into()],
                kind: provider::Kind::ChatGpt,
                enabled: true,
                ..Default::default()
            };
            let id = config.id;
            host.catalog.providers = vec![config];
            host.catalog.activate(id, "alpha".into()).unwrap();
            host.provider = host.catalog.current();
            let session = host.history.active_mut();
            session.push(Role::User, "继续".into());
            session.push(Role::Notice, "请求失败：超时".into());
            let before = compaction::request_messages(session, provider::Protocol::OpenAi);
            host.choose_model(&format!("{id}:beta"), cx);
            host.choose_model(&format!("{id}:beta"), cx);
            host.choose_model(&format!("{id}:missing"), cx);
            assert!(host.provider_error.is_some());
            let session = host.history.active();
            assert_eq!(session.messages.len(), 2);
            assert_eq!(session.interrupted_turn(), Some((0, false)));
            assert_eq!(session.model_changes[&2].len(), 1);
            assert_eq!(session.model_changes[&2][0].from, "alpha");
            assert_eq!(session.model_changes[&2][0].to, "beta");
            assert_eq!(
                before,
                compaction::request_messages(session, provider::Protocol::OpenAi)
            );
            assert_eq!(session.retry_prefix(0).unwrap().model_changes[&0].len(), 1);
            host.history.save(&path).unwrap();
            let mut loaded = History::load(&path).unwrap();
            assert_eq!(loaded.active().model_changes[&2][0].to, "beta");
            loaded.fork_session(loaded.active, 0).unwrap();
            assert!(loaded.active().model_changes.is_empty());
        });
    }

    #[gpui::test]
    fn notices_align_in_order_and_transient_errors_can_be_dismissed(cx: &mut gpui::TestAppContext) {
        cx.executor().allow_parking();
        let directory = tempfile::tempdir().unwrap();
        let (host, window) = cx.add_window_view(|_, cx| {
            let mut host = AgentWorkspace::with_path(directory.path().join("sessions.json"), cx);
            host.provider.enabled = true;
            host.provider.model = "gpt-6.1-sol".into();
            let session = host.history.active_mut();
            session.push(Role::User, "继续".into());
            session.push(
                Role::Notice,
                "请求失败：HTTP 403：认证失败，请检查 API Key 与访问权限".into(),
            );
            session.messages[1].compacted_at = Some(Local::now());
            session
                .model_changes
                .entry(2)
                .or_default()
                .push(ModelChange {
                    at: Local::now(),
                    from: "Magpie · our-free-model/trae/deepseek-v4.1-flash".into(),
                    to: "ChatGPT · gpt-6.1-sol".into(),
                });
            host.provider_error = Some("请先选择项目".into());
            host
        });
        for width in [1280., 760.] {
            window.simulate_resize(size(px(width), px(1000.)));
            window.run_until_parked();
            let conversation = window.debug_bounds("agent-chat-conversation").unwrap();
            let mut top = conversation.top();
            let mut left = None;
            for selector in [
                "system-notice",
                "context-compacted",
                "system-model-change",
                "provider-error-banner",
            ] {
                let row = window
                    .debug_bounds(selector)
                    .unwrap_or_else(|| panic!("missing {selector}"));
                assert!(
                    row.top() >= top && row.right() <= conversation.right(),
                    "{selector}: {row:?}, {conversation:?}"
                );
                assert_eq!(*left.get_or_insert(row.left()), row.left());
                top = row.bottom();
            }
            let retry = window.debug_bounds("recover-turn").unwrap();
            let edit = window.debug_bounds("edit-interrupted-turn").unwrap();
            let change = window.debug_bounds("system-model-change").unwrap();
            assert_eq!(retry.left(), change.left() + px(24.));
            assert!(retry.right() <= change.right() && edit.right() <= change.right());
            assert!(retry.top() >= change.bottom());
            assert!(retry.bottom() <= window.debug_bounds("provider-error-banner").unwrap().top());
            assert!(edit.left() >= retry.right() || edit.top() >= retry.bottom());
        }
        let close = window.debug_bounds("dismiss-system-error").unwrap();
        window.simulate_click(close.center(), Default::default());
        window.run_until_parked();
        assert!(host.read_with(window, |host, _| host.provider_error.is_none()));
        assert!(window.debug_bounds("system-notice").is_some());
    }

    #[gpui::test]
    fn rich_cards_and_math_do_not_overlap_following_user_message(cx: &mut gpui::TestAppContext) {
        cx.executor().allow_parking();
        let directory = tempfile::tempdir().unwrap();
        let rich_markdown = r#"上一轮已经展示过 Callout、metric、chart、timeline、mermaid，下面补充其余八类展示组件，每类各给一个示例。

**1. 标签页卡**（`tabs`，支持 `title`、`- label`、`lang`、`content`）

```tabs
title: 多平台安装
tabs:
  - label: macOS
    lang: bash
    content: |
      brew install jq
  - label: Ubuntu
    lang: bash
    content: |
      sudo apt-get install jq
  - label: Windows
    lang: powershell
    content: |
      winget install jqlang.jq
```

**2. 目录树卡**（`tree`，首行可写 `title:`，支持 `[A]`、`[M]`、`[D]` 和 `# 说明`，点击文件会在侧栏打开）

```tree
title: 相关目录
src/
├── components/
│   ├── callout.rs [M] # 提示卡
│   ├── kv_card.rs [M] # 属性卡
│   └── review_card.rs [M] # 评审卡
└── theme.rs [M]
docs/
└── components.md [M] # 组件指南
Cargo.toml
```

**3. 分步操作卡**（`steps`，每步支持 `status: done|current|pending|warning`、`detail`、`command`、`expected`）

```steps
title: 发布新版本
steps:
  - title: 更新版本号
    status: done
    detail: 已修改 Cargo.toml
    command: cargo set-version 0.2.0
    expected: 工作区版本同步更新
  - title: 运行测试
    status: current
    command: cargo test --workspace
    expected: 全部用例通过
  - title: 打标签并推送
    status: pending
    command: "git tag v0.2.0 && git push --tags"
    expected: 远端出现新标签
  - title: 校验产物
    status: warning
    detail: 签名失败时需要重新打包
```

**4. 规格与属性卡**（`kv`，支持 `tone: success|warning|danger|accent`、`secret: true`、`mono: true`，也可直接写 `Key: Value`）

```kv
title: 当前连接
items:
  - key: 主机
    value: db.internal
    mono: true
  - key: 端口
    value: "5432"
    mono: true
  - key: 状态
    value: 在线
    tone: success
  - key: 延迟
    value: 180ms
    tone: warning
  - key: 密码
    value: example-secret
    secret: true
```

简写形式也可以：

```kv
环境: 生产
区域: ap-east-1
```

**5. 接口摘要卡**（`http`，支持 `title`、`method`、`url`、`status`、`duration`、`headers`、`body`、`response`）

```http
title: 获取用户信息
method: GET
url: https://api.example.com/users/42
status: 200 OK
duration: 128ms
headers:
  Content-Type: application/json
response: |
  {
    "id": 42,
    "name": "Ada"
  }
```

最简写法是首行直接写方法和路径：

```http
POST /v1/orders
```

**6. 方案对比决策卡**（`compare`，`options` 下支持 `recommended: true`、`score`、`summary`、`pros`、`cons`）

```compare
title: 状态管理方案
options:
  - name: 集中式 Store
    recommended: true
    score: 86
    summary: 全局状态统一，调试方便
    pros: [单一数据源, 易于持久化]
    cons: [样板代码较多]
  - name: 组件局部状态
    score: 72
    summary: 实现简单，但跨页共享困难
    pros: [无需额外抽象, 改动范围小]
    cons: [状态分散, 难以回溯]
  - name: 事件总线
    score: 55
    summary: 解耦彻底，但数据流难追踪
    pros: [模块间零耦合]
    cons: [调试困难, 容易产生隐式依赖]
```

**7. 交互式评审清单**（`review`，每项支持 `severity: p0|p1|p2|info`、`title`、`file`、`detail`、`decision: approved|rejected|pending`）

```review
title: 评审清单
items:
  - severity: p0
    title: 写入前未校验路径
    file: src/components/document.rs
    detail: 传入相对路径时可能逃逸项目目录
    decision: pending
  - severity: p1
    title: 缺少超时处理
    file: crates/glint-agent/src/command_runner.rs
    detail: 长命令没有设置超时上限
    decision: rejected
  - severity: p2
    title: 文档示例可补充
    file: docs/components.md
    detail: 增加 callout 与 kv 卡片用法
    decision: approved
  - severity: info
    title: 命名统一
    detail: 建议统一使用 card 后缀
    decision: pending
```

**8. 原生数学公式**（行内 `$...$`，块级 `$$...$$`）

行内示例：$\frac{a+b}{2}$ 与 $\sqrt{x^2+y^2}$。

$$
\sum_{i=1}^{n} i = \frac{n(n+1)}{2}
$$

$$
\int_0^\infty e^{-x^2}\,dx = \frac{\sqrt{\pi}}{2}
$$
"#;
        let (host, window) = cx.add_window_view(|_, cx| {
            let mut host = AgentWorkspace::with_path(directory.path().join("sessions.json"), cx);
            let session = host.history.active_mut();
            session.push(Role::User, "输出新组件示例".into());
            session.push(Role::Agent, rich_markdown.into());
            let mut blocks = vec![generation::ContentBlock::Thinking("先整理各个组件的语法。".into())];
            for i in 0..10 {
                let call = tools::ToolCall {
                    id: format!("call-{i}"),
                    name: "read_file".into(),
                    arguments: serde_json::json!({ "path": format!("src/components/card_{i}.rs") }),
                };
                blocks.push(generation::ContentBlock::ToolResult(tools::ToolRecord {
                    nested_tools: std::sync::Arc::new(Vec::new()),
                    change: None,
                    subagent: None,
                    call,
                    result: "ok".into(),
                    success: true,
                    elapsed_ms: 42,
                    live_output: None,
                }));
            }
            blocks.push(generation::ContentBlock::Text(rich_markdown.into()));
            session.messages[1].blocks = blocks;
            session.messages[1].stats = Some(generation::GenerationStats {
                input_tokens: Some(4000),
                output_tokens: Some(2684),
                context_tokens: Some(6684),
                context_window: Some(128_000),
                elapsed_ms: 24_400,
                first_token_ms: Some(800),
                generation_ms: Some(23_600),
            });
            session
                .model_changes
                .entry(2)
                .or_default()
                .push(ModelChange {
                    at: Local::now(),
                    from: "Magpie · our-free-model/trae/deepseek-v4.1-flash".into(),
                    to: "DeepSeek · deepseek-flash".into(),
                });
            session.push(Role::User, "又补充了一批新组件，都输出下示例".into());
            session.push(Role::Agent, "下一条回复".into());
            host
        });
        // Also simulate a running turn below message 2 (like the screenshot's "已工作 6 秒").
        host.update(window, |host, cx| {
            let session = host.history.active;
            let task = cx.spawn(async move |_, _| std::future::pending::<()>().await);
            let run = host.run_mut(session);
            run.pending = Some((session, task));
            run.transcript = vec![
                generation::ContentBlock::Thinking("正在生成第三批示例".into()),
                generation::ContentBlock::Text("1. 热力图\n\n```heatmap\ntitle: 一周错误分布\ncols: [Mon, Tue, Wed, Thu, Fri]\nrows:\n  - API: [1, 3, 5, 2, 8]\n  - DB: [0, 2, 4, 1, 3]\n```\n".into()),
            ];
            cx.notify();
        });
        // Bisect which single fenced card or combination reproduces the -86px drop at 1440px.
        let blocks_to_test: Vec<(&str, &str)> = vec![
            ("full", rich_markdown),
            (
                "tabs",
                "```tabs\ntitle: 多平台安装\ntabs:\n  - label: macOS\n    lang: bash\n    content: |\n      brew install jq\n  - label: Ubuntu\n    lang: bash\n    content: |\n      sudo apt-get install jq\n  - label: Windows\n    lang: powershell\n    content: |\n      winget install jqlang.jq\n```\n",
            ),
            (
                "tree",
                "```tree\ntitle: 相关目录\nsrc/\n├── components/\n│   ├── callout.rs [M] # 提示卡\n│   ├── kv_card.rs [M] # 属性卡\n│   └── review_card.rs [M] # 评审卡\n└── theme.rs [M]\ndocs/\n└── components.md [M] # 组件指南\nCargo.toml\n```\n",
            ),
            (
                "steps",
                "```steps\ntitle: 发布新版本\nsteps:\n  - title: 更新版本号\n    status: done\n    detail: 已修改 Cargo.toml\n    command: cargo set-version 0.2.0\n    expected: 工作区版本同步更新\n  - title: 运行测试\n    status: current\n    command: cargo test --workspace\n    expected: 全部用例通过\n  - title: 打标签并推送\n    status: pending\n    command: \"git tag v0.2.0 && git push --tags\"\n    expected: 远端出现新标签\n  - title: 校验产物\n    status: warning\n    detail: 签名失败时需要重新打包\n```\n",
            ),
            (
                "kv",
                "```kv\ntitle: 当前连接\nitems:\n  - key: 主机\n    value: db.internal\n    mono: true\n  - key: 端口\n    value: \"5432\"\n    mono: true\n  - key: 状态\n    value: 在线\n    tone: success\n  - key: 延迟\n    value: 180ms\n    tone: warning\n  - key: 密码\n    value: example-secret\n    secret: true\n```\n",
            ),
            (
                "http",
                "```http\ntitle: 获取用户信息\nmethod: GET\nurl: https://api.example.com/users/42\nstatus: 200 OK\nduration: 128ms\nheaders:\n  Content-Type: application/json\nresponse: |\n  {\n    \"id\": 42,\n    \"name\": \"Ada\"\n  }\n```\n",
            ),
            (
                "compare",
                "```compare\ntitle: 状态管理方案\noptions:\n  - name: 集中式 Store\n    recommended: true\n    score: 86\n    summary: 全局状态统一，调试方便\n    pros: [单一数据源, 易于持久化]\n    cons: [样板代码较多]\n  - name: 组件局部状态\n    score: 72\n    summary: 实现简单，但跨页共享困难\n    pros: [无需额外抽象, 改动范围小]\n    cons: [状态分散, 难以回溯]\n  - name: 事件总线\n    score: 55\n    summary: 解耦彻底，但数据流难追踪\n    pros: [模块间零耦合]\n    cons: [调试困难, 容易产生隐式依赖]\n```\n",
            ),
            (
                "review",
                "```review\ntitle: 评审清单\nitems:\n  - severity: p0\n    title: 写入前未校验路径\n    file: src/components/document.rs\n    detail: 传入相对路径时可能逃逸项目目录\n    decision: pending\n  - severity: p1\n    title: 缺少超时处理\n    file: crates/glint-agent/src/command_runner.rs\n    detail: 长命令没有设置超时上限\n    decision: rejected\n  - severity: p2\n    title: 文档示例可补充\n    file: docs/components.md\n    detail: 增加 callout 与 kv 卡片用法\n    decision: approved\n  - severity: info\n    title: 命名统一\n    detail: 建议统一使用 card 后缀\n    decision: pending\n```\n",
            ),
            (
                "math",
                "行内示例：$\\frac{a+b}{2}$ 与 $\\sqrt{x^2+y^2}$。\n\n$$\n\\sum_{i=1}^{n} i = \\frac{n(n+1)}{2}\n$$\n\n$$\n\\int_0^\\infty e^{-x^2}\\,dx = \\frac{\\sqrt{\\pi}}{2}\n$$\n",
            ),
        ];
        for (name, md) in blocks_to_test {
            host.update(window, |host, cx| {
                let s = host.history.active_mut();
                s.messages[1].text = md.to_owned();
                if let Some(last) = s.messages[1].blocks.last_mut() {
                    *last = generation::ContentBlock::Text(md.to_owned());
                }
                cx.notify();
            });
            window.simulate_resize(size(px(1280.), px(1000.)));
            window.run_until_parked();
            let h1280 = host.read_with(window, |h, _| h.layout.scroll.bounds_for_item(1));
            window.simulate_resize(size(px(1440.), px(1000.)));
            window.run_until_parked();
            host.update(window, |host, cx| {
                host.layout.scroll.scroll_to_top_of_item(2);
                cx.notify();
            });
            window.run_until_parked();
            let h1440 = host.read_with(window, |h, _| h.layout.scroll.bounds_for_item(1));
            let user_bubble = window.debug_bounds("user-message-bubble:2").unwrap();
            let model_change = window.debug_bounds("system-model-change").unwrap();
            let gap = f32::from(user_bubble.top() - model_change.bottom());
            eprintln!("BISECT {name}: gap={gap} h1280={h1280:?} h1440={h1440:?}");
        }
        // Restore full markdown for the main assertions.
        host.update(window, |host, cx| {
            let s = host.history.active_mut();
            s.messages[1].text = rich_markdown.to_owned();
            if let Some(last) = s.messages[1].blocks.last_mut() {
                *last = generation::ContentBlock::Text(rich_markdown.to_owned());
            }
            cx.notify();
        });
        for width in [640., 760., 840., 960., 1080., 1200., 1280., 1440.] {
            window.simulate_resize(size(px(width), px(1000.)));
            window.run_until_parked();
            for mode in ["direct", "top-bottom-item2"] {
                if mode == "top-bottom-item2" {
                    host.update(window, |host, cx| {
                        host.layout.scroll.scroll_to_top_of_item(0);
                        cx.notify();
                    });
                    window.run_until_parked();
                    host.update(window, |host, cx| {
                        host.layout.scroll.scroll_to_bottom();
                        cx.notify();
                    });
                    window.run_until_parked();
                } else {
                    host.update(window, |host, cx| {
                        host.layout.scroll.scroll_to_bottom();
                        cx.notify();
                    });
                    window.run_until_parked();
                }
                host.update(window, |host, cx| {
                    host.layout.scroll.scroll_to_top_of_item(2);
                    cx.notify();
                });
                window.run_until_parked();
                let user_bubble = window
                    .debug_bounds("user-message-bubble:2")
                    .unwrap_or_else(|| {
                        panic!("missing user-message-bubble:2 at width={width} mode={mode}")
                    });
                let model_change = window
                    .debug_bounds("system-model-change")
                    .unwrap_or_else(|| {
                        panic!("missing system-model-change at width={width} mode={mode}")
                    });
                let (msg1, msg2) = host.read_with(window, |host, _| {
                    (
                        host.layout.scroll.bounds_for_item(1),
                        host.layout.scroll.bounds_for_item(2),
                    )
                });
                let gap = f32::from(user_bubble.top() - model_change.bottom());
                eprintln!(
                    "width={width} mode={mode}: gap={gap} msg1={msg1:?} msg2={msg2:?} model_change={model_change:?} user_bubble={user_bubble:?}"
                );
                assert!(
                    user_bubble.top() >= model_change.bottom(),
                    "width={width} mode={mode}: user bubble {user_bubble:?} overlaps model_change {model_change:?} (msg1={msg1:?}, msg2={msg2:?})"
                );
                if let Some(m1) = msg1 {
                    assert!(
                        model_change.bottom() <= m1.bottom() + px(1.),
                        "width={width} mode={mode}: model_change {model_change:?} overflows msg1 {m1:?}"
                    );
                }
            }
        }
    }
}
