use gpui::{Context, Entity, Subscription, Window, div, prelude::*, px, rgb, rgba};
use gpui_glint::{
    components::{Button, ButtonKind, ButtonSize, DocumentEditor, DocumentEvent},
    theme::ThemePreset,
};

pub struct DocumentsPage {
    theme: ThemePreset,
    editor: Entity<DocumentEditor>,
    _subscription: Subscription,
    markdown: String,
    notice: String,
}
impl DocumentsPage {
    pub fn new(theme: ThemePreset, cx: &mut Context<Self>) -> Self {
        let markdown = document_path()
            .and_then(|path| std::fs::read_to_string(path).ok())
            .unwrap_or_else(|| EXAMPLE.to_owned());
        let editor = cx.new(|cx| {
            DocumentEditor::new(cx, &markdown)
                .theme(theme)
                .on_card_action(|action, cx| {
                    use gpui_glint::components::DocumentCardAction;
                    if let DocumentCardAction::InsertMarkdown(md)
                    | DocumentCardAction::SubmitMessage(md)
                    | DocumentCardAction::RunCommand(md) = action
                    {
                        cx.write_to_clipboard(gpui::ClipboardItem::new_string(md.to_string()));
                    }
                })
        });
        let subscription = cx.subscribe(&editor, |this, _, event, cx| {
            match event {
                DocumentEvent::Changed(source) => {
                    this.markdown = source.to_string();
                    this.notice = match save_document(&this.markdown) {
                        Ok(()) => "已保存到本机 · 可复制 Markdown 导出".into(),
                        Err(error) => format!("文档已更新，保存失败：{error}"),
                    };
                }
                DocumentEvent::Mermaid(_) => {}
                DocumentEvent::TitleChanged(_) => {}
                DocumentEvent::LinkActivated(url) => this.notice = format!("链接：{url}"),
                DocumentEvent::ContentWidthChanged(_)
                | DocumentEvent::TocStyleChanged(_)
                | DocumentEvent::SyncScrollToggled(_)
                | DocumentEvent::SectionCopied(_)
                | DocumentEvent::SendToAgent { .. } => {}
            }
            cx.notify();
        });
        Self {
            theme,
            editor,
            _subscription: subscription,
            markdown,
            notice: "正文直接输入；选中文字设置格式。左侧手柄管理、拖动块；空块输入 / 插入内容。"
                .into(),
        }
    }
    pub fn set_theme(&mut self, theme: ThemePreset, cx: &mut Context<Self>) {
        self.theme = theme;
        self.editor
            .update(cx, |editor, cx| editor.set_theme(theme, cx));
        cx.notify();
    }
}
impl Render for DocumentsPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let preview = self.editor.read(cx).is_preview();
        let mut toolbar = div()
            .h(px(42.))
            .flex_shrink_0()
            .px_4()
            .flex()
            .items_center()
            .gap_2()
            .child(div().text_size(px(12.)).child("文档示例"))
            .child(div().flex_1());
        for (action, label) in [
            ("undo", "撤销"),
            ("redo", "重做"),
            ("finish", "完成编辑"),
            ("preview", if preview { "返回编辑" } else { "预览" }),
            ("copy", "复制 Markdown"),
        ] {
            toolbar = toolbar.child(
                Button::new(label)
                    .theme(self.theme)
                    .kind(ButtonKind::Plain)
                    .size(ButtonSize::Small)
                    .render()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if action == "copy" {
                            cx.write_to_clipboard(gpui::ClipboardItem::new_string(
                                this.editor.read(cx).markdown(),
                            ));
                        } else {
                            this.editor.update(cx, |editor, cx| match action {
                                "undo" => editor.undo(cx),
                                "redo" => editor.redo(cx),
                                "finish" => editor.finish_editing(cx),
                                _ => editor.set_preview(!editor.is_preview(), cx),
                            });
                        }
                        cx.notify();
                    })),
            );
        }
        div()
            .bg(if self.theme.is_dark() {
                rgba(0x00000000)
            } else {
                rgb(self.theme.palette().canvas)
            })
            .text_color(rgb(self.theme.palette().text))
            .size_full()
            .min_w_0()
            .flex()
            .flex_col()
            .child(toolbar)
            .child(
                div()
                    .flex_1()
                    .h(px(0.))
                    .min_h_0()
                    .min_w_0()
                    .child(self.editor.clone()),
            )
            .child(
                div()
                    .h(px(28.))
                    .flex_shrink_0()
                    .px_4()
                    .text_size(px(11.))
                    .text_color(rgb(self.theme.palette().text_muted))
                    .child(self.notice.clone()),
            )
    }
}
const EXAMPLE: &str = concat!(
    include_str!("../../../crates/glint-mdeditor/src/welcome.md"),
    r#"

## 结构化展示组件

> [!DECISION] 采用原生 GPUI 绘制而非 WebView
> 理由：冷启动零开销、主题切换无闪烁，并且流式输出过程中可以按已完整解析的条目增量渲染。
>
> - [src/components/chart_card.rs](file:///src/components/chart_card.rs)
> - [src/components/metric_grid.rs](file:///src/components/metric_grid.rs)

> [!NOTE]- 点击展开实现细节
> 所有围栏块都支持极简 YAML 子集与 JSON 回退，并在文档编辑模式下支持一键切换源码编辑。

```metric
- label: P99 延迟
  value: 42ms
  delta: -18%
  trend: positive
  sparkline: [68, 61, 55, 49, 44, 42]
- label: 错误率
  value: 0.12%
  delta: +0.04%
  trend: negative
  note: 高于基线 0.08%
- label: 吞吐量
  value: 14.2k req/s
  note: 峰值 18.6k
```

```chart
type: bar
title: 各阶段耗时对比 (ms)
x: 阶段
y: 耗时
series:
  - name: 优化前
    data: [Parse: 120, Layout: 340, Paint: 95]
  - name: 优化后
    data: [Parse: 85, Layout: 110, Paint: 62]
```

```timeline
title: 内存泄漏排查复盘
items:
  - time: "14:02"
    status: error
    title: 节点 RSS 飙升至 4.2GB
    duration: 5m
    detail: 触发 OOM 告警，开始采样 Heap Profile
  - time: "14:07"
    status: warning
    title: 定位到图片缓存未设上限
    duration: 10m
    detail: LRU 淘汰条件在并发读取时失效
  - time: "14:17"
    status: success
    title: 发布热修复并验证回落
    duration: 3m
```

```tabs
title: 安装方式
tabs:
  - label: macOS
    lang: sh
    content: |
      brew install glint
      glint --version
  - label: Cargo
    lang: sh
    content: cargo install gpui-glint
  - label: 说明
    content: 仅支持 64 位桌面平台。
```

```tree
title: 新增组件目录
src/components/
├── tabs_card.rs [A] # 多视角标签页卡
├── file_tree_card.rs [A] # 可点击目录树
├── steps_card.rs [A] # 分步操作卡
├── kv_card.rs [A] # 规格属性卡
├── http_card.rs [A] # 接口摘要卡
├── compare_card.rs [A] # 方案对比卡
├── review_card.rs [A] # 交互式评审清单
├── math.rs [A] # 原生数学公式排版
└── document.rs [M] # 统一接入渲染
```

```steps
title: 发布检查流程
steps:
  - title: 运行单元测试
    status: done
    command: cargo test --lib
    expected: 新增组件全部通过
  - title: 验证工作区编译
    status: current
    command: cargo check --workspace
```

```kv
title: 运行环境摘要
items:
  - key: 状态
    value: Healthy
    tone: success
  - key: 版本
    value: gpui-glint 0.1.3
    mono: true
  - key: API Token
    value: sk-demo-secret-999
    secret: true
```

```http
title: 获取用户信息
method: GET
url: https://api.example.com/v1/users/42
status: 200
duration: 28ms
headers:
  Accept: application/json
response: |
  {"id": 42, "name": "Ada", "role": "admin"}
```

```compare
title: 渲染引擎选型
options:
  - name: 原生 GPUI
    recommended: true
    score: 9.2
    summary: 启动零开销、主题无缝衔接
    pros: [滚动帧率稳定, 零额外依赖]
    cons: [复杂排版需手写布局]
  - name: WebView
    score: 7.4
    summary: 生态成熟但较重
    pros: [现成库丰富]
    cons: [内存开销高, 主题闪烁]
```

```review
title: 变更评审清单
items:
  - severity: p0
    title: 确保流式半截语法不 panic
    file: src/components/math.rs#L1
    detail: 解析器需要容忍未闭合大括号和末尾残缺行。
  - severity: p2
    title: 统一 hover 时显现外框与顶栏
    decision: approved
```

$$
\sum_{i=1}^{n} \frac{1}{i^2} = \frac{\pi^2}{6}, \quad c = \sqrt{a^2 + b^2}
$$

```heatmap
title: 一周错误分布热力图
unit: 次
cols: [Mon, Tue, Wed, Thu, Fri]
rows:
  - API: [2, 8, 1, 4, 0]
  - DB: [0, 3, 5, 1, 2]
  - Cache: [1, 0, 2, 6, 1]
```

```funnel
title: 请求过滤与缓存漏斗
stages:
  - 入口流量: 10000
  - 通过鉴权: 8200
  - 命中缓存: 5400
  - 回源查询: 1200
```

```log
title: 关键日志摘录
[INFO] server listening on 127.0.0.1:8080
[WARN] slow query 184ms on users_idx
[ERROR] panic at src/components/math.rs:42 unexpected token
```

```schema
title: UserContract
id!: u64 # 主键
email!: string # 登录邮箱
profile: object
  nickname?: string # 显示昵称
  avatar?: string # 头像地址
```

```calc
title: 容量与节点数估算
inputs:
  - id: qps
    label: 峰值 QPS
    value: 2000
    min: 200
    max: 10000
    step: 200
  - id: mem
    label: 单请求内存
    value: 4
    min: 1
    max: 32
    step: 1
    unit: MB
outputs:
  - label: 建议节点
    expr: qps / 500
    unit: 台
  - label: 峰值内存
    expr: qps * mem / 1000
    unit: GB
```

```form
title: 发布前参数确认
fields:
  - name: env
    label: 目标环境
    options: [staging, prod]
    default: staging
  - name: dry_run
    label: 仅预演
    type: toggle
    default: true
  - name: branch
    label: 发布分支
    default: main
```

```kanban
title: 迭代任务看板
Todo:
  - 接入真实压测数据 [P1] [Perf] @alice
Doing:
  - 联调工作台快捷动作 [P0] @bob
Done:
  - 上线 20+ 原生展示组件 [P0]
```

```before-after
title: 视觉改版前后对比
before_label: 改版前
after_label: 改版后
before:
after:
```
"#
);

fn document_path() -> Option<std::path::PathBuf> {
    super::super::theme_storage_path().map(|path| path.with_file_name("document.md"))
}
fn save_document(markdown: &str) -> std::io::Result<()> {
    let path = document_path().ok_or_else(|| std::io::Error::other("无法确定文档目录"))?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let temporary = path.with_extension("md.tmp");
    std::fs::write(&temporary, markdown)?;
    std::fs::rename(temporary, path)
}
