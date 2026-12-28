use super::document_markdown::{self as md, Node};
pub use super::document_markdown::{DocumentBlock, DocumentBlockKind};
use super::inputs::checkbox_control_themed;
use super::scroll_chain::ChainScroll;
use super::{
    BeforeAfterCard, CalcCard, ChartCard, ChartEvent, CodeCard, CodeCardEvent, CompareCard,
    CompareEvent, DataTable, FileTreeCard, FileTreeEvent, FormCard, FormEvent, FunnelCard,
    HeatmapCard, HttpCard, HttpEvent, Icon, KanbanCard, KvCard, LogCard, LogEvent, MathNode,
    MetricEvent, MetricGrid, ReviewCard, ReviewEvent, SchemaCard, StepsCard, StepsEvent, TableCell,
    TableColumn, TableRow, TabsCard, TimelineCard, format_math_inline, parse_callout_marker,
    parse_math, render_math_ast,
};
#[cfg(feature = "mermaid")]
use super::{MermaidDiagram, MermaidEvent};
use crate::theme::ThemePreset;
use gpui::{
    Animation, AnimationExt as _, AppContext, ClipboardItem, Context, Entity, EventEmitter,
    Focusable, FontStyle, FontWeight, HighlightStyle, InteractiveText, ScrollHandle, SharedString,
    StrikethroughStyle, StyledText, Subscription, UnderlineStyle, Window, deferred, div, img,
    prelude::*, px, rgb, rgba,
};
use pulldown_cmark::{Alignment, CodeBlockKind, Event, Parser, Tag};
gpui::actions!(glass_document, [DocumentUndo, DocumentRedo]);
/// Register once, in addition to (or instead of) bind_code_card_keys.
pub fn bind_document_editor_keys(cx: &mut gpui::App) {
    super::bind_code_card_keys(cx);
    super::bind_text_entry_keys(cx);
    cx.bind_keys([
        gpui::KeyBinding::new("cmd-z", DocumentUndo, Some("GlassDocumentEditor")),
        gpui::KeyBinding::new("cmd-shift-z", DocumentRedo, Some("GlassDocumentEditor")),
        gpui::KeyBinding::new("ctrl-z", DocumentUndo, Some("GlassDocumentEditor")),
        gpui::KeyBinding::new("ctrl-shift-z", DocumentRedo, Some("GlassDocumentEditor")),
    ]);
}
use super::rich_text;
use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, HashSet},
    ops::Range,
    rc::Rc,
    time::Duration,
};

#[derive(Clone, Debug)]
pub enum DocumentEvent {
    Changed(SharedString),
    /// User edits to the document title, which is separate from Markdown and blocks.
    TitleChanged(SharedString),
    LinkActivated(SharedString),
    ContentWidthChanged(DocumentContentWidth),
    TocStyleChanged(DocumentTocStyle),
    SyncScrollToggled(bool),
    SectionCopied(SharedString),
    SendToAgent {
        title: SharedString,
        content: SharedString,
    },
    #[cfg(feature = "mermaid")]
    Mermaid(MermaidEvent),
}

/// Actionable card callback payload invoked when a user clicks an action button
/// inside a structured display card (e.g. Run command, Adopt option, Submit review/form,
/// Open HTTP request in workbench, Insert chart/metric markdown).
#[derive(Clone, Debug)]
pub enum DocumentCardAction {
    SubmitMessage(SharedString),
    RunCommand(SharedString),
    OpenHttpRequest {
        method: SharedString,
        url: SharedString,
        body: Option<SharedString>,
    },
    InsertMarkdown(SharedString),
}

/// Reading width preset for rendered Markdown content.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DocumentContentWidth {
    #[default]
    Standard,
    Wide,
    Full,
}

impl DocumentContentWidth {
    pub const ALL: &'static [Self] = &[Self::Standard, Self::Wide, Self::Full];

    pub fn label(self) -> &'static str {
        match self {
            Self::Standard => "标准",
            Self::Wide => "较宽",
            Self::Full => "铺满",
        }
    }

    pub fn max_width(self) -> Option<f32> {
        match self {
            Self::Standard => Some(820.),
            Self::Wide => Some(1120.),
            Self::Full => None,
        }
    }
}

/// Presentation mode of the document table of contents.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DocumentTocStyle {
    #[default]
    Classic,
    Floating,
}

impl DocumentTocStyle {
    pub const ALL: &'static [Self] = &[Self::Classic, Self::Floating];

    pub fn label(self) -> &'static str {
        match self {
            Self::Classic => "经典",
            Self::Floating => "悬浮",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PreviewSubmenu {
    ContentWidth,
    TocStyle,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BlockMenuSubmenu {
    Paragraph,
    Convert,
    Cards,
    Insert,
    Table,
}
#[derive(Clone, Copy, Debug)]
enum Command {
    Paragraph,
    H1,
    H2,
    H3,
    Quote,
    Callout,
    Bullet,
    Ordered,
    Task,
    Metric,
    Chart,
    Timeline,
    Tabs,
    FileTree,
    Steps,
    Kv,
    Http,
    Compare,
    Review,
    Heatmap,
    Funnel,
    Log,
    Schema,
    Calc,
    Form,
    Kanban,
    BeforeAfter,
    Code,
    #[cfg(feature = "mermaid")]
    Mermaid,
    Table,
    Divider,
}
impl Command {
    const ALL: &'static [Self] = &[
        Self::Paragraph,
        Self::H1,
        Self::H2,
        Self::H3,
        Self::Quote,
        Self::Callout,
        Self::Bullet,
        Self::Ordered,
        Self::Task,
        Self::Metric,
        Self::Chart,
        Self::Timeline,
        Self::Tabs,
        Self::FileTree,
        Self::Steps,
        Self::Kv,
        Self::Http,
        Self::Compare,
        Self::Review,
        Self::Heatmap,
        Self::Funnel,
        Self::Log,
        Self::Schema,
        Self::Calc,
        Self::Form,
        Self::Kanban,
        Self::BeforeAfter,
        Self::Code,
        #[cfg(feature = "mermaid")]
        Self::Mermaid,
        Self::Table,
        Self::Divider,
    ];
    const CORE_CONVERT: &'static [Self] = &[
        Self::Quote,
        Self::Callout,
        Self::Bullet,
        Self::Ordered,
        Self::Task,
        Self::Code,
        #[cfg(feature = "mermaid")]
        Self::Mermaid,
        Self::Table,
        Self::Divider,
    ];
    const CARD_CONVERT: &'static [Self] = &[
        Self::Metric,
        Self::Chart,
        Self::Timeline,
        Self::Tabs,
        Self::FileTree,
        Self::Steps,
        Self::Kv,
        Self::Http,
        Self::Compare,
        Self::Review,
        Self::Heatmap,
        Self::Funnel,
        Self::Log,
        Self::Schema,
        Self::Calc,
        Self::Form,
        Self::Kanban,
        Self::BeforeAfter,
    ];
    const QUICK_INSERT: &'static [Self] = &[
        Self::Paragraph,
        Self::Code,
        Self::Table,
        Self::Callout,
        Self::Quote,
        Self::Bullet,
        Self::Ordered,
        Self::Task,
        #[cfg(feature = "mermaid")]
        Self::Mermaid,
        Self::Divider,
    ];
    fn label(self) -> &'static str {
        match self {
            Self::Paragraph => "正文",
            Self::H1 => "一级标题",
            Self::H2 => "二级标题",
            Self::H3 => "三级标题",
            Self::Quote => "引用",
            Self::Callout => "提示卡片",
            Self::Bullet => "无序列表",
            Self::Ordered => "有序列表",
            Self::Task => "待办事项",
            Self::Metric => "指标卡片",
            Self::Chart => "数据图表",
            Self::Timeline => "时间轴",
            Self::Tabs => "标签页卡",
            Self::FileTree => "目录树卡",
            Self::Steps => "分步操作",
            Self::Kv => "规格属性",
            Self::Http => "接口摘要",
            Self::Compare => "方案对比",
            Self::Review => "评审清单",
            Self::Heatmap => "热力图",
            Self::Funnel => "转化漏斗",
            Self::Log => "日志分析",
            Self::Schema => "数据 Schema",
            Self::Calc => "参数试算",
            Self::Form => "收集表单",
            Self::Kanban => "任务看板",
            Self::BeforeAfter => "图片对比",
            Self::Code => "代码块",
            #[cfg(feature = "mermaid")]
            Self::Mermaid => "Mermaid 图表",
            Self::Table => "表格",
            Self::Divider => "分隔线",
        }
    }
    fn keyword(self) -> &'static str {
        match self {
            Self::Paragraph => "text paragraph",
            Self::H1 | Self::H2 | Self::H3 => "heading title",
            Self::Quote => "quote",
            Self::Callout => "callout alert note warning decision tip evidence 提示",
            Self::Bullet | Self::Ordered => "list",
            Self::Task => "task todo",
            Self::Metric => "metric metrics kpi stat sparkline 指标",
            Self::Chart => "chart bar hbar line area donut graph 图表",
            Self::Timeline => "timeline waterfall postmortem 时间轴 瀑布",
            Self::Tabs => "tabs tab switch 标签页 切换",
            Self::FileTree => "tree filetree dir folder 目录 文件树",
            Self::Steps => "steps runbook guide 步骤 操作",
            Self::Kv => "kv spec props metadata 属性 规格",
            Self::Http => "http api request response 接口 请求",
            Self::Compare => "compare decision option pros cons 对比 选型",
            Self::Review => "review checklist pr 评审 清单",
            Self::Heatmap => "heatmap matrix 热力图 矩阵",
            Self::Funnel => "funnel conversion 漏斗 转化",
            Self::Log => "log logs stacktrace error 日志",
            Self::Schema => "schema json openapi 字段 结构",
            Self::Calc => "calc calculator estimate 试算 估算",
            Self::Form => "form input collect 表单",
            Self::Kanban => "kanban board lane 看板",
            Self::BeforeAfter => "before after image diff 对比 图片",
            Self::Code => "code",
            #[cfg(feature = "mermaid")]
            Self::Mermaid => "mermaid diagram flowchart 图表",
            Self::Table => "table",
            Self::Divider => "divider hr",
        }
    }
    fn sample(self) -> &'static str {
        match self {
            Self::Paragraph => "",
            Self::H1 => "# 标题",
            Self::H2 => "## 标题",
            Self::H3 => "### 标题",
            Self::Quote => "> 引用内容",
            Self::Callout => "> [!DECISION] 核心结论\n> 在这里补充说明或引用依据。",
            Self::Bullet => "- 列表项",
            Self::Ordered => "1. 列表项",
            Self::Task => "- [ ] 待办事项",
            Self::Metric => "```metric\n- label: P99 延迟\n  value: 42ms\n  delta: -18%\n  trend: positive\n  sparkline: [68, 61, 55, 49, 44, 42]\n- label: 错误率\n  value: 0.12%\n  delta: +0.04%\n  trend: negative\n- label: 吞吐量\n  value: 14.2k req/s\n  note: 峰值 18.6k\n```",
            Self::Chart => "```chart\ntype: bar\ntitle: 各阶段耗时对比 (ms)\nx: 阶段\ny: 耗时\nseries:\n  - name: 优化前\n    data: [Parse: 120, Layout: 340, Paint: 95]\n  - name: 优化后\n    data: [Parse: 85, Layout: 110, Paint: 62]\n```",
            Self::Timeline => "```timeline\ntitle: 排查与修复复盘\nitems:\n  - time: \"14:02\"\n    status: error\n    title: 触发告警\n    duration: 5m\n    detail: 在这里记录关键现象\n  - time: \"14:07\"\n    status: success\n    title: 验证恢复\n    duration: 3m\n```",
            Self::Tabs => "```tabs\ntitle: 安装方式\ntabs:\n  - label: macOS\n    lang: sh\n    content: brew install glint\n  - label: Cargo\n    lang: sh\n    content: cargo install gpui-glint\n```",
            Self::FileTree => "```tree\ntitle: 目录结构\nsrc/\n├── components/\n│   ├── tabs_card.rs [A] # 新增标签页卡\n│   └── document.rs [M]\n└── lib.rs\n```",
            Self::Steps => "```steps\ntitle: 发布步骤\nsteps:\n  - title: 运行测试\n    status: done\n    command: cargo test --lib\n  - title: 构建发布\n    status: current\n    command: cargo build --release\n    expected: 生成可执行文件\n```",
            Self::Kv => "```kv\ntitle: 服务状态\nitems:\n  - key: 环境\n    value: Production\n    tone: success\n  - key: 版本\n    value: v0.1.3\n    mono: true\n  - key: Token\n    value: sk-demo-123\n    secret: true\n```",
            Self::Http => "```http\ntitle: 获取用户\nmethod: GET\nurl: https://api.example.com/v1/users/42\nstatus: 200\nduration: 28ms\nresponse: |\n  {\"id\": 42, \"name\": \"Ada\"}\n```",
            Self::Compare => "```compare\ntitle: 渲染方案选型\noptions:\n  - name: 原生 GPUI\n    recommended: true\n    score: 9.2\n    pros: [零开销, 跟随主题]\n    cons: [复杂图需手绘]\n  - name: WebView\n    score: 7.4\n    pros: [生态丰富]\n    cons: [启动慢, 占内存]\n```",
            Self::Review => "```review\ntitle: 变更评审\nitems:\n  - severity: p0\n    title: 补齐空输入检查\n    file: src/components/math.rs#L1\n  - severity: p2\n    title: 精简重复样式\n    decision: approved\n```",
            Self::Heatmap => "```heatmap\ntitle: 一周错误分布\nunit: 次\ncols: [Mon, Tue, Wed, Thu, Fri]\nrows:\n  - API: [2, 8, 1, 4, 0]\n  - DB: [0, 3, 5, 1, 2]\n```",
            Self::Funnel => "```funnel\ntitle: 请求过滤漏斗\nstages:\n  - 入口流量: 10000\n  - 通过鉴权: 8200\n  - 命中缓存: 5400\n```",
            Self::Log => "```log\ntitle: 服务日志\n[INFO] server started on :8080\n[WARN] slow query 180ms\n[ERROR] panic at src/main.rs:42\n```",
            Self::Schema => "```schema\ntitle: User\nid!: u64 # 主键\nname!: string # 用户名\nprofile: object\n  bio?: string # 简介\n```",
            Self::Calc => "```calc\ntitle: 容量估算\ninputs:\n  - id: qps\n    label: 峰值 QPS\n    value: 1500\n    min: 100\n    max: 5000\n    step: 100\noutputs:\n  - label: 建议节点\n    expr: qps / 500\n    unit: 台\n```",
            Self::Form => "```form\ntitle: 发布确认\nfields:\n  - name: env\n    label: 目标环境\n    options: [staging, prod]\n    default: staging\n  - name: dry_run\n    label: 仅预演\n    type: toggle\n    default: true\n```",
            Self::Kanban => "```kanban\ntitle: 迭代看板\nTodo:\n  - 补齐单测 [P1] @alice\nDoing:\n  - 联调接口 [P0] @bob\nDone:\n  - 发布 v0.1.3\n```",
            Self::BeforeAfter => "```before-after\ntitle: 渲染效果对比\nbefore_label: 优化前\nafter_label: 优化后\nbefore: \nafter: \n```",
            Self::Code => "```go\n// 在这里编写代码\n```",
            #[cfg(feature = "mermaid")]
            Self::Mermaid => "```mermaid\nflowchart LR\n    A[开始] --> B[结束]\n```",
            Self::Table => "| 名称 | 说明 |\n| --- | --- |\n| 项目 | 内容 |",
            Self::Divider => "---",
        }
    }
    fn icon(self) -> Icon {
        match self {
            Self::Callout => Icon::MessageCircle,
            Self::Metric | Self::Chart | Self::Heatmap => Icon::Pulse,
            Self::Timeline => Icon::Clock,
            Self::Tabs | Self::Kanban => Icon::Box,
            Self::FileTree => Icon::FolderOpen,
            Self::Steps => Icon::List,
            Self::Kv => Icon::Tag,
            Self::Http => Icon::Globe,
            Self::Compare => Icon::Shuffle,
            Self::Review => Icon::CheckCircle,
            Self::Funnel => Icon::Filter,
            Self::Log | Self::Code => Icon::Code,
            Self::Schema | Self::Table => Icon::Database,
            Self::Calc => Icon::Settings,
            Self::Form => Icon::Pencil,
            Self::BeforeAfter => Icon::ImageGroup,
            #[cfg(feature = "mermaid")]
            Self::Mermaid => Icon::Code,
            Self::Bullet | Self::Ordered | Self::Task => Icon::List,
            _ => Icon::Text,
        }
    }
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum ExtraCardKind {
    Tabs,
    FileTree,
    Steps,
    Kv,
    Http,
    Compare,
    Review,
    Heatmap,
    Funnel,
    Log,
    Schema,
    Calc,
    Form,
    Kanban,
    BeforeAfter,
}
impl ExtraCardKind {
    fn from_language(lang: &str) -> Option<Self> {
        let mut buf = [0u8; 16];
        match crate::ascii::lower_stack(lang.trim(), &mut buf)? {
            "tabs" | "tab" => Some(Self::Tabs),
            "tree" | "filetree" => Some(Self::FileTree),
            "steps" | "step" => Some(Self::Steps),
            "kv" | "spec" => Some(Self::Kv),
            "http" | "api" => Some(Self::Http),
            "compare" | "decision" => Some(Self::Compare),
            "review" => Some(Self::Review),
            "heatmap" | "matrix" => Some(Self::Heatmap),
            "funnel" => Some(Self::Funnel),
            "log" | "logs" => Some(Self::Log),
            "schema" => Some(Self::Schema),
            "calc" => Some(Self::Calc),
            "form" => Some(Self::Form),
            "kanban" => Some(Self::Kanban),
            "before-after" | "diff-image" => Some(Self::BeforeAfter),
            _ => None,
        }
    }
}
enum ExtraCard {
    Tabs(Entity<TabsCard>),
    FileTree(Entity<FileTreeCard>),
    Steps(Entity<StepsCard>),
    Kv(Entity<KvCard>),
    Http(Entity<HttpCard>),
    Compare(Entity<CompareCard>),
    Review(Entity<ReviewCard>),
    Heatmap(Entity<HeatmapCard>),
    Funnel(Entity<FunnelCard>),
    Log(Entity<LogCard>),
    Schema(Entity<SchemaCard>),
    Calc(Entity<CalcCard>),
    Form(Entity<FormCard>),
    Kanban(Entity<KanbanCard>),
    BeforeAfter(Entity<BeforeAfterCard>),
}
impl ExtraCard {
    fn kind(&self) -> ExtraCardKind {
        match self {
            Self::Tabs(_) => ExtraCardKind::Tabs,
            Self::FileTree(_) => ExtraCardKind::FileTree,
            Self::Steps(_) => ExtraCardKind::Steps,
            Self::Kv(_) => ExtraCardKind::Kv,
            Self::Http(_) => ExtraCardKind::Http,
            Self::Compare(_) => ExtraCardKind::Compare,
            Self::Review(_) => ExtraCardKind::Review,
            Self::Heatmap(_) => ExtraCardKind::Heatmap,
            Self::Funnel(_) => ExtraCardKind::Funnel,
            Self::Log(_) => ExtraCardKind::Log,
            Self::Schema(_) => ExtraCardKind::Schema,
            Self::Calc(_) => ExtraCardKind::Calc,
            Self::Form(_) => ExtraCardKind::Form,
            Self::Kanban(_) => ExtraCardKind::Kanban,
            Self::BeforeAfter(_) => ExtraCardKind::BeforeAfter,
        }
    }
    fn set_theme(&self, theme: ThemePreset, cx: &mut Context<DocumentEditor>) {
        match self {
            Self::Tabs(e) => e.update(cx, |v, cx| v.set_theme(theme, cx)),
            Self::FileTree(e) => e.update(cx, |v, cx| v.set_theme(theme, cx)),
            Self::Steps(e) => e.update(cx, |v, cx| v.set_theme(theme, cx)),
            Self::Kv(e) => e.update(cx, |v, cx| v.set_theme(theme, cx)),
            Self::Http(e) => e.update(cx, |v, cx| v.set_theme(theme, cx)),
            Self::Compare(e) => e.update(cx, |v, cx| v.set_theme(theme, cx)),
            Self::Review(e) => e.update(cx, |v, cx| v.set_theme(theme, cx)),
            Self::Heatmap(e) => e.update(cx, |v, cx| v.set_theme(theme, cx)),
            Self::Funnel(e) => e.update(cx, |v, cx| v.set_theme(theme, cx)),
            Self::Log(e) => e.update(cx, |v, cx| v.set_theme(theme, cx)),
            Self::Schema(e) => e.update(cx, |v, cx| v.set_theme(theme, cx)),
            Self::Calc(e) => e.update(cx, |v, cx| v.set_theme(theme, cx)),
            Self::Form(e) => e.update(cx, |v, cx| v.set_theme(theme, cx)),
            Self::Kanban(e) => e.update(cx, |v, cx| v.set_theme(theme, cx)),
            Self::BeforeAfter(e) => e.update(cx, |v, cx| v.set_theme(theme, cx)),
        }
    }
    fn set_source(&self, source: &str, cx: &mut Context<DocumentEditor>) {
        match self {
            Self::Tabs(e) => e.update(cx, |v, cx| v.set_source(source, cx)),
            Self::FileTree(e) => e.update(cx, |v, cx| v.set_source(source, cx)),
            Self::Steps(e) => e.update(cx, |v, cx| v.set_source(source, cx)),
            Self::Kv(e) => e.update(cx, |v, cx| v.set_source(source, cx)),
            Self::Http(e) => e.update(cx, |v, cx| v.set_source(source, cx)),
            Self::Compare(e) => e.update(cx, |v, cx| v.set_source(source, cx)),
            Self::Review(e) => e.update(cx, |v, cx| v.set_source(source, cx)),
            Self::Heatmap(e) => e.update(cx, |v, cx| v.set_source(source, cx)),
            Self::Funnel(e) => e.update(cx, |v, cx| v.set_source(source, cx)),
            Self::Log(e) => e.update(cx, |v, cx| v.set_source(source, cx)),
            Self::Schema(e) => e.update(cx, |v, cx| v.set_source(source, cx)),
            Self::Calc(e) => e.update(cx, |v, cx| v.set_source(source, cx)),
            Self::Form(e) => e.update(cx, |v, cx| v.set_source(source, cx)),
            Self::Kanban(e) => e.update(cx, |v, cx| v.set_source(source, cx)),
            Self::BeforeAfter(e) => e.update(cx, |v, cx| v.set_source(source, cx)),
        }
    }
    fn into_any_element(self) -> gpui::AnyElement {
        match self {
            Self::Tabs(e) => e.into_any_element(),
            Self::FileTree(e) => e.into_any_element(),
            Self::Steps(e) => e.into_any_element(),
            Self::Kv(e) => e.into_any_element(),
            Self::Http(e) => e.into_any_element(),
            Self::Compare(e) => e.into_any_element(),
            Self::Review(e) => e.into_any_element(),
            Self::Heatmap(e) => e.into_any_element(),
            Self::Funnel(e) => e.into_any_element(),
            Self::Log(e) => e.into_any_element(),
            Self::Schema(e) => e.into_any_element(),
            Self::Calc(e) => e.into_any_element(),
            Self::Form(e) => e.into_any_element(),
            Self::Kanban(e) => e.into_any_element(),
            Self::BeforeAfter(e) => e.into_any_element(),
        }
    }
    fn clone_handle(&self) -> Self {
        match self {
            Self::Tabs(e) => Self::Tabs(e.clone()),
            Self::FileTree(e) => Self::FileTree(e.clone()),
            Self::Steps(e) => Self::Steps(e.clone()),
            Self::Kv(e) => Self::Kv(e.clone()),
            Self::Http(e) => Self::Http(e.clone()),
            Self::Compare(e) => Self::Compare(e.clone()),
            Self::Review(e) => Self::Review(e.clone()),
            Self::Heatmap(e) => Self::Heatmap(e.clone()),
            Self::Funnel(e) => Self::Funnel(e.clone()),
            Self::Log(e) => Self::Log(e.clone()),
            Self::Schema(e) => Self::Schema(e.clone()),
            Self::Calc(e) => Self::Calc(e.clone()),
            Self::Form(e) => Self::Form(e.clone()),
            Self::Kanban(e) => Self::Kanban(e.clone()),
            Self::BeforeAfter(e) => Self::BeforeAfter(e.clone()),
        }
    }
}
struct BlockView {
    mode: (bool, bool),
    block_kind: DocumentBlockKind,
    source: Entity<CodeCard>,
    table: Option<Entity<DataTable>>,
    #[cfg(feature = "mermaid")]
    mermaid: Option<Entity<MermaidDiagram>>,
    metric: Option<Entity<MetricGrid>>,
    timeline: Option<Entity<TimelineCard>>,
    chart: Option<Entity<ChartCard>>,
    extra: Option<ExtraCard>,
    inline: Vec<Entity<CodeCard>>,
    cell_editors: Vec<Entity<CodeCard>>,
    _subscriptions: Vec<Subscription>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TextPart {
    Inline(usize),
    Source,
    Code,
    Cell(usize),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct TextPoint {
    block: u64,
    part: TextPart,
    offset: usize,
}
#[derive(Clone, Copy)]
struct DocumentSelection {
    anchor: TextPoint,
    head: TextPoint,
    dragging: bool,
}
struct TextEditor {
    block: u64,
    part: TextPart,
    editor: Entity<CodeCard>,
}
impl TextEditor {
    fn matches(&self, point: TextPoint) -> bool {
        self.block == point.block && self.part == point.part
    }
}
#[derive(Clone)]
struct BlockDrag {
    theme: ThemePreset,
    owner: gpui::EntityId,
    id: u64,
    label: SharedString,
}
impl Render for BlockDrag {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let theme = self.theme;
        div()
            .px_4()
            .py_2()
            .rounded(px(8.))
            .bg(rgb(theme.palette().surface))
            .shadow_lg()
            .text_size(px(13.))
            .child(self.label.clone())
    }
}
const FLOATING_TOC_RAIL_MAX_BARS: usize = 36;

fn normalize_single_line_label(raw: &str) -> SharedString {
    let mut out = String::with_capacity(raw.len());
    for part in raw.split_whitespace() {
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(part);
    }
    out.into()
}

fn floating_toc_rail_window(len: usize, active_ix: Option<usize>, max_bars: usize) -> Range<usize> {
    if len <= max_bars || max_bars == 0 {
        return 0..len;
    }
    let anchor = active_ix.unwrap_or(0).min(len - 1);
    let start = anchor.saturating_sub(max_bars / 2).min(len - max_bars);
    start..(start + max_bars)
}

struct RenderBlock {
    id: u64,
    markdown: String,
    kind: DocumentBlockKind,
    nodes: Vec<Node>,
    label: SharedString,
    code: Option<(String, String)>,
}
impl RenderBlock {
    fn parse(block: &DocumentBlock, references: &str) -> Self {
        let kind = block.kind();
        let nodes = md::nodes(&format!("{}\n\n{references}", block.markdown));
        let label = normalize_single_line_label(&plain(&nodes));
        let code = (kind == DocumentBlockKind::Code).then(|| md::code(&block.markdown));
        Self {
            id: block.id,
            markdown: block.markdown.clone(),
            kind,
            nodes,
            label,
            code,
        }
    }

    fn kind(&self) -> DocumentBlockKind {
        self.kind.clone()
    }
}

pub(super) struct PreparedFilePreview {
    blocks: Vec<DocumentBlock>,
    rendered: Vec<RenderBlock>,
    references: String,
}

impl PreparedFilePreview {
    pub(super) fn parse(source: &str) -> Self {
        let (split_blocks, references) = md::split_with_references(source);
        let blocks: Vec<_> = split_blocks
            .into_iter()
            .enumerate()
            .map(|(index, markdown)| DocumentBlock {
                id: index as u64 + 1,
                markdown,
            })
            .collect();
        let rendered = blocks
            .iter()
            .map(|block| RenderBlock::parse(block, &references))
            .collect();
        Self {
            blocks,
            rendered,
            references,
        }
    }
}

/// A native Markdown block editor. Source is owned here; persistence is handled
/// by subscribers to DocumentEvent::Changed. Register bind_document_editor_keys once.
pub struct DocumentEditor {
    embedded_preview: bool,
    /// Project root used to expand relative link destinations in tooltips.
    link_root: Option<std::path::PathBuf>,
    link_fallback_roots: Vec<std::path::PathBuf>,
    preview_links: bool,
    scrollable_preview: bool,
    file_preview_list: Option<gpui::ListState>,
    follow_tail: bool,
    tail_follow_pending: bool,
    render_blocks: HashMap<u64, Rc<RenderBlock>>,
    render_references: String,
    character_count: usize,
    layout_measure_passes: u8,
    layout_width: gpui::Pixels,
    rendered_blocks: HashSet<u64>,
    render_order: Vec<u64>,
    reveal_block: Option<u64>,
    search_query: SharedString,
    title: Option<SharedString>,
    title_editable: bool,
    title_input: Entity<super::TextEntry>,
    _title_subscription: Subscription,
    focus: gpui::FocusHandle,
    focus_root: bool,
    blocks: Vec<DocumentBlock>,
    next_id: u64,
    views: HashMap<u64, BlockView>,
    #[cfg(feature = "mermaid")]
    embedded_mermaids: RefCell<HashMap<String, Entity<MermaidDiagram>>>,
    embedded_metrics: RefCell<HashMap<(u64, usize), Entity<MetricGrid>>>,
    embedded_timelines: RefCell<HashMap<(u64, usize), Entity<TimelineCard>>>,
    embedded_charts: RefCell<HashMap<(u64, usize), Entity<ChartCard>>>,
    embedded_extras: RefCell<HashMap<(u64, usize), ExtraCard>>,
    embedded_codes: RefCell<HashMap<(u64, usize), Entity<CodeCard>>>,
    math_ast_cache: RefCell<HashMap<String, Rc<[MathNode]>>>,
    callout_cache:
        RefCell<HashMap<u64, Option<Rc<(super::CalloutHeader, Vec<Node>, Vec<(String, String)>)>>>>,
    collapsed_callouts: HashMap<String, bool>,
    card_action: Option<Rc<dyn Fn(DocumentCardAction, &mut gpui::App)>>,
    history: Vec<Vec<DocumentBlock>>,
    future: Vec<Vec<DocumentBlock>>,
    edit_group: Option<u64>,
    active: Option<u64>,
    hovered: Option<u64>,
    menu: Option<u64>,
    block_menu_submenu: Option<BlockMenuSubmenu>,
    slash: Option<u64>,
    slash_index: usize,
    pending_focus: Option<u64>,
    pending_leaf: Option<usize>,
    source_mode: Option<u64>,
    preview: bool,
    rounded_corners: bool,
    status_bar_visible: bool,
    status_message: Option<SharedString>,
    toc_collapsed: bool,
    toc_style: DocumentTocStyle,
    content_width: DocumentContentWidth,
    context_menu: Option<(gpui::Point<gpui::Pixels>, Option<PreviewSubmenu>)>,
    collapsed_headings: HashSet<u64>,
    split_sync_scroll: Option<bool>,
    send_to_agent_enabled: bool,
    toc_filter: Entity<super::TextEntry>,
    _toc_filter_subscription: Subscription,
    toc_hovered: bool,
    toc_pinned: bool,
    toc_anim_version: u64,
    theme: ThemePreset,
    applied_theme: ThemePreset,
    scroll: ScrollHandle,
    rendering_block: Option<u64>,
    leaf_cursor: Cell<usize>,
    fenced_cursor: Cell<usize>,
    render_static_rich: Cell<bool>,
    task_cursor: Cell<usize>,
    selection: Option<DocumentSelection>,
    shared_caret: Rc<RefCell<super::code_card::CaretMotion>>,
}
impl DocumentEditor {
    pub fn new(cx: &mut Context<Self>, markdown: impl AsRef<str>) -> Self {
        let mut this = Self::empty(cx);
        this.load(markdown.as_ref());
        this.ensure_views(cx);
        this
    }

    pub fn virtualized_preview(cx: &mut Context<Self>, markdown: impl AsRef<str>) -> Self {
        Self::file_preview(cx, PreparedFilePreview::parse(markdown.as_ref()))
    }

    pub(super) fn file_preview(cx: &mut Context<Self>, parsed: PreparedFilePreview) -> Self {
        let mut this = Self::empty(cx).scrollable_preview();
        let count = parsed.blocks.len();
        this.next_id = count as u64 + 1;
        this.render_order = parsed.blocks.iter().map(|block| block.id).collect();
        this.blocks = parsed.blocks;
        this.render_references = parsed.references;
        this.render_blocks = parsed
            .rendered
            .into_iter()
            .map(|block| (block.id, Rc::new(block)))
            .collect();
        let list = gpui::ListState::new(count, gpui::ListAlignment::Top, px(320.));
        let weak = cx.entity().downgrade();
        list.set_scroll_handler(move |event, _, cx| {
            let visible_start = event.visible_range.start;
            let visible_end = event.visible_range.end;
            let weak = weak.clone();
            cx.defer(move |cx| {
                let _ = weak.update(cx, |this, cx| {
                    let len = this.blocks.len();
                    let start = visible_start.saturating_sub(32).min(len);
                    let end = visible_end.saturating_add(32).min(len);
                    let keep = &this.blocks[start..end];
                    this.views.retain(|id, _| {
                        keep.first()
                            .zip(keep.last())
                            .is_some_and(|(first, last)| (first.id..=last.id).contains(id))
                    });
                    let scrolled_heading = this
                        .blocks
                        .iter()
                        .take(visible_start.saturating_add(1).min(len))
                        .rev()
                        .find(|b| matches!(b.kind(), DocumentBlockKind::Heading(_)))
                        .map(|b| b.id);
                    if this.reveal_block != scrolled_heading || this.split_sync_scroll.is_some() {
                        this.reveal_block = scrolled_heading;
                        cx.notify();
                    }
                });
            });
        });
        this.file_preview_list = Some(list);
        this
    }

    fn empty(cx: &mut Context<Self>) -> Self {
        let title_input = cx.new(|cx| super::TextEntry::new(cx, "未命名文档", "").font_size(28.));
        let title_subscription = cx.observe(&title_input, |this, input, cx| {
            let value: SharedString = input.read(cx).value().to_owned().into();
            if this.title.as_ref().is_some_and(|title| title != &value) {
                this.title = Some(value.clone());
                cx.emit(DocumentEvent::TitleChanged(value));
                cx.notify();
            }
        });
        let toc_filter = cx.new(|cx| super::TextEntry::new(cx, "筛选目录...", "").font_size(12.));
        let toc_filter_subscription = cx.observe(&toc_filter, |_, _, cx| cx.notify());
        Self {
            embedded_preview: false,
            preview_links: false,
            scrollable_preview: false,
            file_preview_list: None,
            follow_tail: false,
            tail_follow_pending: false,
            render_blocks: HashMap::new(),
            render_references: String::new(),
            character_count: 0,
            layout_measure_passes: 2,
            layout_width: px(0.),
            rendered_blocks: HashSet::new(),
            render_order: Vec::new(),
            reveal_block: None,
            search_query: "".into(),
            title: None,
            title_input,
            _title_subscription: title_subscription,
            focus: cx.focus_handle(),
            focus_root: false,
            blocks: Vec::new(),
            next_id: 1,
            views: HashMap::new(),
            #[cfg(feature = "mermaid")]
            embedded_mermaids: RefCell::new(HashMap::new()),
            embedded_metrics: RefCell::new(HashMap::new()),
            embedded_timelines: RefCell::new(HashMap::new()),
            embedded_charts: RefCell::new(HashMap::new()),
            embedded_extras: RefCell::new(HashMap::new()),
            embedded_codes: RefCell::new(HashMap::new()),
            math_ast_cache: RefCell::new(HashMap::new()),
            callout_cache: RefCell::new(HashMap::new()),
            collapsed_callouts: HashMap::new(),
            card_action: None,
            history: Vec::new(),
            future: Vec::new(),
            edit_group: None,
            active: None,
            hovered: None,
            menu: None,
            block_menu_submenu: None,
            slash: None,
            slash_index: 0,
            pending_focus: None,
            pending_leaf: None,
            source_mode: None,
            preview: false,
            title_editable: true,
            link_root: None,
            link_fallback_roots: Vec::new(),
            rounded_corners: true,
            status_bar_visible: true,
            status_message: None,
            toc_collapsed: false,
            toc_style: DocumentTocStyle::Classic,
            content_width: DocumentContentWidth::Standard,
            context_menu: None,
            collapsed_headings: HashSet::new(),
            split_sync_scroll: None,
            send_to_agent_enabled: false,
            toc_filter,
            _toc_filter_subscription: toc_filter_subscription,
            toc_hovered: false,
            toc_pinned: false,
            toc_anim_version: 0,
            theme: ThemePreset::default(),
            applied_theme: ThemePreset::default(),
            scroll: ScrollHandle::new(),
            rendering_block: None,
            leaf_cursor: Cell::new(0),
            fenced_cursor: Cell::new(0),
            render_static_rich: Cell::new(false),
            task_cursor: Cell::new(0),
            selection: None,
            shared_caret: Rc::new(RefCell::new(super::code_card::CaretMotion::new())),
        }
    }
    /// Read-only, content-sized Markdown for chat messages and other host scroll views.
    /// Hides document chrome and leaves scrolling to the parent.
    pub fn embedded_preview(mut self) -> Self {
        self.embedded_preview = true;
        self.preview = true;
        self.content_width = DocumentContentWidth::Full;
        self.status_bar_visible = false;
        self.toc_collapsed = true;
        self.rounded_corners = false;
        self
    }

    /// Enable LinkActivated events for links in read-only preview text.
    pub fn activate_preview_links(mut self, enabled: bool) -> Self {
        self.preview_links = enabled;
        self
    }

    /// Register a callback invoked by actionable buttons inside structured cards.
    pub fn on_card_action(
        mut self,
        handler: impl Fn(DocumentCardAction, &mut gpui::App) + 'static,
    ) -> Self {
        self.card_action = Some(Rc::new(handler));
        self
    }

    fn emit_card_action(&self, action: DocumentCardAction, cx: &mut gpui::App) {
        if let Some(handler) = &self.card_action {
            handler(action, cx);
        } else if let DocumentCardAction::InsertMarkdown(md) = action {
            cx.write_to_clipboard(ClipboardItem::new_string(md.to_string()));
        }
    }

    /// Project root used to expand relative link destinations in hover tooltips.
    pub fn link_root(mut self, root: Option<std::path::PathBuf>) -> Self {
        self.link_root = root;
        self
    }

    /// Fallback roots searched when a relative link does not exist under `link_root`.
    pub fn link_fallback_roots(mut self, roots: Vec<std::path::PathBuf>) -> Self {
        self.link_fallback_roots = roots;
        self
    }

    pub fn set_link_fallback_roots(
        &mut self,
        roots: Vec<std::path::PathBuf>,
        cx: &mut Context<Self>,
    ) {
        if self.link_fallback_roots == roots {
            return;
        }
        self.link_fallback_roots = roots.clone();
        for view in self.views.values() {
            for editor in view.inline.iter().chain(&view.cell_editors) {
                editor.update(cx, |editor, cx| {
                    editor.set_link_fallback_roots(roots.clone(), cx);
                });
            }
        }
        cx.notify();
    }

    /// Read-only bounded Markdown with its own virtualized scroll viewport.
    pub fn scrollable_preview(mut self) -> Self {
        self.preview = true;
        self.scrollable_preview = true;
        self.status_bar_visible = false;
        self.toc_collapsed = true;
        self.rounded_corners = false;
        self
    }

    /// Keep a scrolling preview pinned to its newest line while content streams
    /// in. Readers who scroll away stay detached until they return to the end.
    pub fn follow_preview_tail(mut self) -> Self {
        self.follow_tail = true;
        self
    }

    /// The scroll handle of the preview viewport. Hosts use it to inspect or
    /// restore the reader's position without owning the document layout.
    pub fn preview_scroll(&self) -> &ScrollHandle {
        &self.scroll
    }

    /// Enable or disable tail following on a mounted preview. Enabling from the
    /// end pins to the newest line on the next layout; disabling keeps the
    /// current scroll position.
    pub fn set_follow_preview_tail(&mut self, follow: bool, cx: &mut Context<Self>) {
        if self.follow_tail != follow {
            self.follow_tail = follow;
            self.tail_follow_pending = follow && self.scroll_at_end();
            cx.notify();
        }
    }

    pub fn theme(mut self, theme: ThemePreset) -> Self {
        self.theme = theme;
        self
    }
    /// Current keyword used to decorate document text, without modifying Markdown.
    pub fn search_query(&self) -> &str {
        &self.search_query
    }

    /// Highlight all case-insensitive matches in the title and document text.
    /// An empty query clears decoration. Does not emit Changed or alter undo history.
    pub fn set_search_query(&mut self, query: impl Into<SharedString>, cx: &mut Context<Self>) {
        let query = query.into();
        if self.search_query == query {
            return;
        }
        self.search_query = query.clone();
        self.title_input
            .update(cx, |input, cx| input.set_search_query(query.clone(), cx));
        for view in self.views.values() {
            for editor in std::iter::once(&view.source)
                .chain(&view.inline)
                .chain(&view.cell_editors)
            {
                editor.update(cx, |editor, cx| editor.set_search_query(query.clone(), cx));
            }
        }
        cx.notify();
    }

    /// Total case-insensitive matches of the current `search_query` across title and blocks.
    pub fn search_match_count(&self) -> usize {
        if self.search_query.is_empty() {
            return 0;
        }
        let title_matches = self.title.as_deref().map_or(0, |t| {
            super::search_highlight::match_ranges(t, &self.search_query).len()
        });
        let block_matches: usize = self
            .blocks
            .iter()
            .map(|b| super::search_highlight::match_ranges(&b.markdown, &self.search_query).len())
            .sum();
        title_matches + block_matches
    }

    /// Scroll the document viewport to the zero-based `index` match of `search_query`.
    pub fn reveal_search_match(&mut self, index: usize, cx: &mut Context<Self>) -> bool {
        if self.search_query.is_empty() {
            return false;
        }
        let mut cursor = 0usize;
        if let Some(title) = self.title.as_deref() {
            let count = super::search_highlight::match_ranges(title, &self.search_query).len();
            if index < cursor + count {
                self.scroll.scroll_to_item(0);
                cx.notify();
                return true;
            }
            cursor += count;
        }
        let title_offset = usize::from(self.title.is_some());
        for (block_idx, block) in self.blocks.iter().enumerate() {
            let count =
                super::search_highlight::match_ranges(&block.markdown, &self.search_query).len();
            if index < cursor + count {
                self.reveal_block = Some(block.id);
                self.scroll.scroll_to_item(block_idx + title_offset);
                cx.notify();
                return true;
            }
            cursor += count;
        }
        false
    }

    /// Controls whether the editor clips its outer corners to a rounded shape.
    pub fn rounded_corners(mut self, rounded: bool) -> Self {
        self.rounded_corners = rounded;
        self
    }
    /// Controls whether the document table of contents starts collapsed.
    pub fn toc_collapsed(mut self, collapsed: bool) -> Self {
        self.toc_collapsed = collapsed;
        self
    }
    /// Sets the presentation mode of the document table of contents.
    pub fn toc_style(mut self, style: DocumentTocStyle) -> Self {
        self.toc_style = style;
        self
    }
    /// Updates the presentation mode of the document table of contents.
    pub fn set_toc_style(&mut self, style: DocumentTocStyle, cx: &mut Context<Self>) {
        if self.toc_style != style {
            self.toc_style = style;
            self.toc_hovered = false;
            self.toc_anim_version = self.toc_anim_version.wrapping_add(1);
            cx.notify();
        }
    }
    /// Returns the active presentation mode of the document table of contents.
    pub fn toc_style_mode(&self) -> DocumentTocStyle {
        self.toc_style
    }
    /// Sets the maximum reading width preset for document content.
    pub fn content_width(mut self, width: DocumentContentWidth) -> Self {
        self.content_width = width;
        self
    }
    /// Updates the maximum reading width preset for document content.
    pub fn set_content_width(&mut self, width: DocumentContentWidth, cx: &mut Context<Self>) {
        if self.content_width != width {
            self.content_width = width;
            if let Some(list) = &self.file_preview_list {
                list.clone().with_uniform_item_height(px(52.));
            }
            cx.notify();
        }
    }
    /// Returns the active maximum reading width preset.
    pub fn content_width_mode(&self) -> DocumentContentWidth {
        self.content_width
    }
    /// Controls the block-count and keyboard-hint bar below the document.
    pub fn status_bar_visible(mut self, visible: bool) -> Self {
        self.status_bar_visible = visible;
        self
    }
    /// Shows or hides the block-count and keyboard-hint bar below the document.
    pub fn set_status_bar_visible(&mut self, visible: bool, cx: &mut Context<Self>) {
        if self.status_bar_visible != visible {
            self.status_bar_visible = visible;
            cx.notify();
        }
    }
    /// Sets an optional application message in the document status bar.
    pub fn set_status_message(
        &mut self,
        message: Option<impl Into<SharedString>>,
        cx: &mut Context<Self>,
    ) {
        let message = message.map(Into::into);
        if self.status_message != message {
            self.status_message = message;
            cx.notify();
        }
    }
    /// Adds a title above the body, outside the Markdown block model.
    pub fn title(mut self, title: impl Into<SharedString>, cx: &mut Context<Self>) -> Self {
        self.set_title(title, cx);
        self
    }

    pub fn document_title(&self) -> Option<&SharedString> {
        self.title.as_ref()
    }

    /// Programmatic updates do not emit TitleChanged.
    pub fn set_title(&mut self, title: impl Into<SharedString>, cx: &mut Context<Self>) {
        let title = title.into();
        self.title = Some(title.clone());
        if self.title_input.read(cx).value() != title.as_ref() {
            self.title_input
                .update(cx, |input, cx| input.set_value(title, cx));
        }
        cx.notify();
    }
    /// Controls whether the document title bar can be edited to rename the file.
    pub fn title_editable(mut self, editable: bool) -> Self {
        self.title_editable = editable;
        self
    }

    /// Focuses the document editor body.
    pub fn focus(&self, window: &mut Window, cx: &mut gpui::App) {
        window.focus(&self.focus, cx);
    }

    /// Focuses the document title input when an editable title bar is shown.
    pub fn focus_title(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.title.is_some() && self.title_editable && !self.preview {
            window.focus(&self.title_input.focus_handle(cx), cx);
        }
    }
    pub fn set_theme(&mut self, theme: ThemePreset, cx: &mut Context<Self>) {
        if self.theme == theme && self.applied_theme == theme {
            return;
        }
        self.theme = theme;
        self.title_input
            .update(cx, |input, cx| input.set_theme(theme, cx));
        for view in self.views.values() {
            view.source
                .update(cx, |editor, cx| editor.set_theme(theme, cx));
            for editor in view.inline.iter().chain(&view.cell_editors) {
                editor.update(cx, |editor, cx| editor.set_theme(theme, cx));
            }
            if let Some(table) = &view.table {
                table.update(cx, |t, cx| t.set_theme(theme, cx));
            }
            #[cfg(feature = "mermaid")]
            if let Some(diagram) = &view.mermaid {
                diagram.update(cx, |diagram, cx| diagram.set_theme(theme, cx));
            }
            if let Some(metric) = &view.metric {
                metric.update(cx, |metric, cx| metric.set_theme(theme, cx));
            }
            if let Some(timeline) = &view.timeline {
                timeline.update(cx, |timeline, cx| timeline.set_theme(theme, cx));
            }
            if let Some(chart) = &view.chart {
                chart.update(cx, |chart, cx| chart.set_theme(theme, cx));
            }
            if let Some(extra) = &view.extra {
                extra.set_theme(theme, cx);
            }
        }
        #[cfg(feature = "mermaid")]
        for diagram in self.embedded_mermaids.borrow().values() {
            diagram.update(cx, |diagram, cx| diagram.set_theme(theme, cx));
        }
        for metric in self.embedded_metrics.borrow().values() {
            metric.update(cx, |metric, cx| metric.set_theme(theme, cx));
        }
        for timeline in self.embedded_timelines.borrow().values() {
            timeline.update(cx, |timeline, cx| timeline.set_theme(theme, cx));
        }
        for chart in self.embedded_charts.borrow().values() {
            chart.update(cx, |chart, cx| chart.set_theme(theme, cx));
        }
        let extras: Vec<_> = self
            .embedded_extras
            .borrow()
            .values()
            .map(ExtraCard::clone_handle)
            .collect();
        for extra in extras {
            extra.set_theme(theme, cx);
        }
        for code in self.embedded_codes.borrow().values() {
            code.update(cx, |code, cx| code.set_theme(theme, cx));
        }
        self.applied_theme = theme;
        cx.notify();
    }
    /// Whether the document is currently in read-only preview mode.
    pub fn is_preview(&self) -> bool {
        self.preview
    }

    /// Switch editing mode without adding application controls to the editor.
    pub fn set_preview(&mut self, preview: bool, cx: &mut Context<Self>) {
        if self.preview != preview {
            self.finish_editing(cx);
            self.preview = preview;
            cx.notify();
        }
    }

    pub fn character_count(&self) -> usize {
        self.character_count
    }

    pub fn blocks(&self) -> &[DocumentBlock] {
        &self.blocks
    }
    pub fn markdown(&self) -> String {
        self.blocks
            .iter()
            .map(|b| b.markdown.as_str())
            .collect::<Vec<_>>()
            .join("\n\n")
    }
    /// Replace a loaded document and clear its local history.
    pub fn set_markdown(&mut self, markdown: impl AsRef<str>, cx: &mut Context<Self>) {
        self.clear_selection(cx);
        self.load(markdown.as_ref());
        self.views.clear();
        self.history.clear();
        self.future.clear();
        self.active = None;
        self.source_mode = None;
        self.menu = None;
        self.slash = None;
        self.edit_group = None;
        self.title_input
            .update(cx, |input, cx| input.set_theme(self.theme, cx));
        self.ensure_views(cx);
        cx.notify();
    }

    /// Stream a read-only preview while keeping unchanged blocks and compatible
    /// text editors mounted. Full document replacement remains `set_markdown`.
    pub fn sync_preview_markdown(&mut self, markdown: impl AsRef<str>, cx: &mut Context<Self>) {
        if !self.preview {
            self.set_markdown(markdown, cx);
            return;
        }
        // Follow only from the previous layout's end: scrolling up detaches
        // until the reader returns to the newest line.
        if self.follow_tail && self.scroll_at_end() {
            self.tail_follow_pending = true;
        }
        let previous = std::mem::take(&mut self.blocks);
        let references = self.render_references.clone();
        let (next_sources, next_references) = md::split_with_references(markdown.as_ref());
        let prefix = previous
            .iter()
            .zip(&next_sources)
            .take_while(|(old, new)| old.markdown == **new)
            .count();
        let max_suffix = previous
            .len()
            .min(next_sources.len())
            .saturating_sub(prefix);
        let suffix = (0..max_suffix)
            .take_while(|offset| {
                previous[previous.len() - 1 - offset].markdown
                    == next_sources[next_sources.len() - 1 - offset]
            })
            .count();
        let mut changed = HashSet::new();
        let mut old_index_by_id = HashMap::new();
        for (idx, block) in previous.iter().enumerate() {
            old_index_by_id.insert(block.id, idx);
        }
        let next_len = next_sources.len();
        let prev_mid_end = previous.len() - suffix;
        self.blocks = next_sources
            .into_iter()
            .enumerate()
            .map(|(index, markdown)| {
                let id = if index < prefix {
                    previous[index].id
                } else if index >= next_len - suffix {
                    let tail_offset = next_len - index;
                    previous[previous.len() - tail_offset].id
                } else if index < prev_mid_end {
                    let id = previous[index].id;
                    if previous[index].markdown != markdown {
                        changed.insert(id);
                    }
                    id
                } else {
                    let id = self.next_id;
                    self.next_id += 1;
                    changed.insert(id);
                    id
                };
                DocumentBlock { id, markdown }
            })
            .collect();
        self.refresh_render_blocks_with(Some(next_references));
        let references_changed = references != self.render_references;
        if references_changed {
            changed.extend(self.blocks.iter().map(|block| block.id));
        }
        if self.selection.is_some_and(|selection| {
            changed.contains(&selection.anchor.block)
                || changed.contains(&selection.head.block)
                || self.index(selection.anchor.block).is_none()
                || self.index(selection.head.block).is_none()
        }) {
            self.clear_selection(cx);
        }
        for block in &self.blocks {
            if !changed.contains(&block.id) {
                continue;
            }
            let Some(view) = self.views.get_mut(&block.id) else {
                continue;
            };
            let Some(&old_index) = old_index_by_id.get(&block.id) else {
                self.views.remove(&block.id);
                continue;
            };
            let old_block = &previous[old_index];
            let kind = block.kind();
            let same_kind = old_block.kind() == kind;
            #[cfg(feature = "mermaid")]
            let no_mermaid = view.mermaid.is_none();
            #[cfg(not(feature = "mermaid"))]
            let no_mermaid = true;
            if same_kind
                && kind == DocumentBlockKind::Code
                && md::code(&old_block.markdown).0 == md::code(&block.markdown).0
                && no_mermaid
            {
                let (_, source) = md::code(&block.markdown);
                view.source
                    .update(cx, |editor, cx| editor.sync_content(source, cx));
            } else if same_kind
                && matches!(
                    kind,
                    DocumentBlockKind::Paragraph
                        | DocumentBlockKind::Heading(_)
                        | DocumentBlockKind::List
                        | DocumentBlockKind::Quote
                )
            {
                let block_id = block.id;
                let mut leaves = block_leaves(&block.markdown);
                if block.markdown.is_empty() {
                    leaves.push(rich_text::Leaf {
                        range: 0..0,
                        source: String::new(),
                    });
                }
                if !self.preview {
                    view.source.update(cx, |editor, cx| {
                        editor.sync_content(block.markdown.clone(), cx)
                    });
                }
                let old_leaves = (!references_changed).then(|| block_leaves(&old_block.markdown));
                let existing = leaves.len().min(view.inline.len());
                for (leaf_index, (editor, leaf)) in
                    view.inline[..existing].iter().zip(&leaves[..existing]).enumerate()
                {
                    if let Some(old_leaves) = &old_leaves
                        && old_leaves.get(leaf_index).map(|old| old.source.as_str())
                            == Some(leaf.source.as_str())
                    {
                        continue;
                    }
                    let text = format!("{}\n\n{}", leaf.source, self.render_references);
                    editor.update(cx, |editor, cx| editor.sync_rich_text(&text, cx));
                }
                if leaves.len() > view.inline.len() {
                    let split = (leaves.len() == 1
                        && matches!(
                            kind,
                            DocumentBlockKind::Paragraph | DocumentBlockKind::Heading(_)
                        ))
                        || kind == DocumentBlockKind::List;
                    let references = &self.render_references;
                    let search_query = self.search_query.clone();
                    for (index, leaf) in leaves.into_iter().enumerate().skip(existing) {
                        let text = format!("{}\n\n{}", leaf.source, references);
                        let editor = cx.new(|cx| {
                            let mut editor = CodeCard::new(cx, "text", "")
                                .theme(self.theme)
                                .rich_text(&text)
                                .link_root(self.link_root.clone())
                                .link_fallback_roots(self.link_fallback_roots.clone())
                                .document_managed(true)
                                .block_editing(split);
                            if !search_query.is_empty() {
                                editor.set_search_query(search_query.clone(), cx);
                            }
                            editor
                        });
                        view._subscriptions.push(
                            cx.subscribe(&editor, move |this, _, event, cx| {
                                this.inline_event(block_id, index, event, cx)
                            }),
                        );
                        view.inline.push(editor);
                    }
                } else if leaves.len() < view.inline.len() {
                    view.inline.truncate(leaves.len());
                    view._subscriptions.truncate(1 + leaves.len());
                }
            } else if same_kind && kind == DocumentBlockKind::Table {
                let block_id = block.id;
                let old_table = md::table(&old_block.markdown);
                let new_table = md::table(&block.markdown);
                let cols = new_table.cells.first().map_or(0, Vec::len);
                let old_cols = old_table.cells.first().map_or(0, Vec::len);
                let same_columns = cols > 0
                    && cols == old_cols
                    && old_table.alignment == new_table.alignment
                    && new_table.cells.iter().all(|row| row.len() == cols)
                    && view.cell_editors.len() >= cols
                    && view.cell_editors.len().is_multiple_of(cols);
                if same_columns && let Some(table_entity) = view.table.clone() {
                    if !self.preview {
                        view.source.update(cx, |editor, cx| {
                            editor.sync_content(block.markdown.clone(), cx)
                        });
                    }
                    let old_body_rows = (view.cell_editors.len() / cols).saturating_sub(1);
                    let new_body_rows = new_table.cells.len().saturating_sub(1);
                    let shared_cells = cols + old_body_rows.min(new_body_rows) * cols;
                    let mut any_cell_changed = false;
                    for ((editor, old_cell), new_cell) in view.cell_editors[..shared_cells]
                        .iter()
                        .zip(old_table.cells.iter().flatten())
                        .zip(new_table.cells.iter().flatten())
                    {
                        if old_cell != new_cell {
                            any_cell_changed = true;
                        }
                        if old_cell != new_cell || references != self.render_references {
                            editor.update(cx, |editor, cx| editor.sync_rich_text(new_cell, cx));
                        }
                    }
                    if new_body_rows != old_body_rows {
                        if new_body_rows > old_body_rows {
                            let search_query = self.search_query.clone();
                            for (row, cells) in new_table
                                .cells
                                .iter()
                                .skip(1)
                                .enumerate()
                                .skip(old_body_rows)
                            {
                                for (col, value) in cells.iter().enumerate() {
                                    let cell = cx.new(|cx| {
                                        let mut editor = CodeCard::new(cx, "text", "")
                                            .theme(self.theme)
                                            .rich_text(value)
                                            .link_root(self.link_root.clone())
                                            .link_fallback_roots(self.link_fallback_roots.clone())
                                            .document_managed(true);
                                        if !search_query.is_empty() {
                                            editor.set_search_query(search_query.clone(), cx);
                                        }
                                        editor
                                    });
                                    let sub =
                                        cx.subscribe(
                                            &cell,
                                            move |this, _, event, cx| match event {
                                                CodeCardEvent::Changed(value) => this.cell_changed(
                                                    block_id,
                                                    row + 1,
                                                    col,
                                                    value,
                                                    cx,
                                                ),
                                                CodeCardEvent::Focused
                                                | CodeCardEvent::FormatApplied
                                                | CodeCardEvent::LinkActivated(_) => {
                                                    this.source_event(block_id, event, cx)
                                                }
                                                CodeCardEvent::UndoRequested => this.undo(cx),
                                                CodeCardEvent::RedoRequested => this.redo(cx),
                                                CodeCardEvent::SelectionStarted { .. } => {
                                                    this.source_event(block_id, event, cx)
                                                }
                                                _ => {}
                                            },
                                        );
                                    view._subscriptions.push(sub);
                                    view.cell_editors.push(cell);
                                }
                            }
                        } else {
                            let keep = cols + new_body_rows * cols;
                            view.cell_editors.truncate(keep);
                            view._subscriptions.truncate(1 + keep);
                        }
                        let rows = view.cell_editors[cols..]
                            .chunks(cols)
                            .enumerate()
                            .map(|(row, editors)| {
                                TableRow::new(
                                    format!("{block_id}-row-{row}"),
                                    editors.iter().cloned().map(TableCell::editor),
                                )
                            })
                            .collect::<Vec<_>>();
                        let layouts = table_column_layouts(&new_table.cells);
                        table_entity.update(cx, |table, cx| {
                            table.set_rows(rows, cx);
                            table.set_column_layouts(&layouts, cx);
                        });
                    } else if any_cell_changed {
                        let layouts = table_column_layouts(&new_table.cells);
                        table_entity.update(cx, |table, cx| table.set_column_layouts(&layouts, cx));
                    }
                } else {
                    self.views.remove(&block.id);
                }
            } else {
                self.views.remove(&block.id);
            }
        }
        if self.file_preview_list.is_some() {
            self.refresh_render_blocks();
            self.sync_file_preview_list_for_fold();
        } else {
            self.ensure_views(cx);
        }
        cx.notify();
    }

    /// True while the preview shows its last line; an unlaid-out preview counts
    /// as the end so a freshly opened stream starts pinned to the newest text.
    fn scroll_at_end(&self) -> bool {
        self.scroll.max_offset().y + self.scroll.offset().y <= px(2.)
    }

    fn load(&mut self, source: &str) {
        self.blocks = md::split(source)
            .into_iter()
            .map(|markdown| {
                let id = self.next_id;
                self.next_id += 1;
                DocumentBlock { id, markdown }
            })
            .collect();
    }
    fn remember(&mut self) {
        self.history.push(self.blocks.clone());
        if self.history.len() > 200 {
            self.history.remove(0);
        }
        self.future.clear();
        self.edit_group = None;
    }
    fn changed(&mut self, cx: &mut Context<Self>) {
        cx.emit(DocumentEvent::Changed(self.markdown().into()));
        cx.notify();
    }
    pub fn undo(&mut self, cx: &mut Context<Self>) {
        if let Some(previous) = self.history.pop() {
            self.future
                .push(std::mem::replace(&mut self.blocks, previous));
            self.restore(cx);
        }
    }
    pub fn redo(&mut self, cx: &mut Context<Self>) {
        if let Some(next) = self.future.pop() {
            self.history.push(std::mem::replace(&mut self.blocks, next));
            self.restore(cx);
        }
    }
    fn restore(&mut self, cx: &mut Context<Self>) {
        self.clear_selection(cx);
        self.views.clear();
        self.active = None;
        self.source_mode = None;
        self.menu = None;
        self.slash = None;
        self.edit_group = None;
        self.pending_focus = None;
        self.pending_leaf = None;
        self.focus_root = true;
        self.ensure_views(cx);
        self.changed(cx);
    }
    fn index(&self, id: u64) -> Option<usize> {
        self.blocks.iter().position(|b| b.id == id)
    }
    /// Commit the active block and dismiss editing controls.
    pub fn finish_editing(&mut self, cx: &mut Context<Self>) {
        self.clear_selection(cx);
        self.close_commands(cx);
        let mut blocks = Vec::new();
        let mut normalized = false;
        for block in self.blocks.clone() {
            let pieces = md::split(&block.markdown);
            normalized |= pieces.len() > 1;
            for (index, markdown) in pieces.into_iter().enumerate() {
                let id = if index == 0 {
                    block.id
                } else {
                    let id = self.next_id;
                    self.next_id += 1;
                    id
                };
                blocks.push(DocumentBlock { id, markdown });
            }
        }
        if normalized {
            self.remember();
            self.blocks = blocks;
            self.changed(cx);
        }
        self.active = None;
        self.menu = None;
        self.source_mode = None;
        self.edit_group = None;
        self.shared_caret.borrow_mut().reset();
        self.views.clear();
        self.focus_root = true;
        cx.notify();
    }
    fn close_commands(&mut self, cx: &mut Context<Self>) {
        if let Some(id) = self.slash.take()
            && let Some(view) = self.views.get(&id)
        {
            view.source
                .update(cx, |editor, cx| editor.set_command_mode(false, cx));
            for editor in &view.inline {
                editor.update(cx, |editor, cx| editor.set_command_mode(false, cx));
            }
        }
    }
    fn activate(&mut self, id: u64, cx: &mut Context<Self>) {
        self.close_commands(cx);
        self.active = Some(id);
        self.pending_focus = Some(id);
        self.pending_leaf = None;
        self.menu = None;
        self.edit_group = None;
        cx.notify();
    }
    fn source_changed(&mut self, id: u64, value: &str, cx: &mut Context<Self>) {
        self.clear_selection(cx);
        let Some(i) = self.index(id) else { return };
        let old = &self.blocks[i].markdown;
        let next =
            if self.blocks[i].kind() == DocumentBlockKind::Code && self.source_mode != Some(id) {
                let (lang, _) = md::code(old);
                md::fence(&lang, value)
            } else {
                value.to_owned()
            };
        if *old == next {
            return;
        }
        if self.edit_group != Some(id) {
            self.remember();
            self.edit_group = Some(id);
        }
        self.blocks[i].markdown = next;
        let slash = value.starts_with('/')
            && !value.contains('\n')
            && self.blocks[i].kind() != DocumentBlockKind::Code;
        self.slash = slash.then_some(id);
        self.slash_index = 0;
        if let Some(view) = self.views.get(&id) {
            view.source
                .update(cx, |e, cx| e.set_command_mode(slash, cx));
        }
        self.changed(cx);
    }
    fn source_language_changed(&mut self, id: u64, language: &str, cx: &mut Context<Self>) {
        let Some(i) = self.index(id) else { return };
        if self.blocks[i].kind() != DocumentBlockKind::Code || self.source_mode == Some(id) {
            return;
        }
        let (old_lang, body) = md::code(&self.blocks[i].markdown);
        if old_lang == language {
            return;
        }
        self.remember();
        self.edit_group = None;
        self.blocks[i].markdown = md::fence(language, &body);
        self.changed(cx);
    }
    fn source_event(&mut self, id: u64, event: &CodeCardEvent, cx: &mut Context<Self>) {
        match event {
            CodeCardEvent::QuoteRequested
            | CodeCardEvent::CustomActionRequested(_)
            | CodeCardEvent::HistoryRequested
            | CodeCardEvent::FormatRequested
            | CodeCardEvent::SyncScrollToggled(_) => {}
            CodeCardEvent::LinkActivated(url) => {
                if self.preview && self.preview_links {
                    cx.emit(DocumentEvent::LinkActivated(url.clone()));
                }
            }
            CodeCardEvent::SelectionStarted {
                editor,
                offset,
                extend,
            } => {
                self.start_selection(*editor, *offset, *extend, cx);
            }
            CodeCardEvent::Focused => {
                if self.active != Some(id) {
                    self.close_commands(cx);
                    self.edit_group = None;
                }
                self.active = Some(id);
                cx.notify();
            }
            CodeCardEvent::FormatApplied => self.edit_group = None,
            CodeCardEvent::Changed(value) => self.source_changed(id, value, cx),
            CodeCardEvent::LanguageChanged(language) => {
                self.source_language_changed(id, language, cx)
            }
            CodeCardEvent::ContinueAfter => self.insert_after(id, "", cx),
            CodeCardEvent::UndoRequested => self.undo(cx),
            CodeCardEvent::RedoRequested => self.redo(cx),
            CodeCardEvent::Split { before, after } => {
                if let Some(i) = self.index(id) {
                    let is_paragraph_edit = self.source_mode != Some(id)
                        && (self.blocks[i].kind() == DocumentBlockKind::Paragraph
                            || self
                                .views
                                .get(&id)
                                .is_some_and(|v| v.block_kind == DocumentBlockKind::Paragraph));
                    if is_paragraph_edit
                        && let Some(shortcut) = match_enter_markdown_shortcut(before, after)
                    {
                        self.apply_markdown_shortcut(id, i, shortcut, cx);
                    } else if self.blocks[i].kind() == DocumentBlockKind::List
                        && self.source_mode != Some(id)
                        && let Some((markdown, leaf)) = continue_list_item(&before, &after)
                    {
                        self.remember();
                        self.blocks[i].markdown = markdown;
                        self.views.remove(&id);
                        self.ensure_views(cx);
                        self.active = Some(id);
                        self.pending_focus = Some(id);
                        self.pending_leaf = Some(leaf);
                        if let Some(editor) =
                            self.views.get(&id).and_then(|view| view.inline.get(leaf))
                        {
                            editor.update(cx, |editor, cx| editor.set_cursor_position(0, cx));
                        }
                        self.changed(cx);
                    } else {
                        self.remember();
                        self.blocks[i].markdown = before.clone();
                        self.views.remove(&id);
                        self.insert_at(i + 1, after.clone(), cx);
                    }
                }
            }
            CodeCardEvent::MergePrevious => self.merge_previous(id, cx),
            CodeCardEvent::CommandKey(key) => {
                if key.as_ref() == "escape" {
                    self.close_commands(cx);
                    self.menu = None;
                    self.active = None;
                    self.focus_root = true;
                    cx.notify();
                    return;
                }
                let commands = self.commands();
                if commands.is_empty() {
                    return;
                }
                match key.as_ref() {
                    "up" => self.slash_index = self.slash_index.saturating_sub(1),
                    "down" => self.slash_index = (self.slash_index + 1).min(commands.len() - 1),
                    "enter" => {
                        if let Some(id) = self.slash {
                            self.convert(
                                id,
                                commands[self.slash_index.min(commands.len() - 1)],
                                cx,
                            );
                        }
                    }
                    _ => {}
                }
                cx.notify();
            }
        }
    }
    fn apply_markdown_shortcut(
        &mut self,
        id: u64,
        i: usize,
        shortcut: MarkdownShortcut,
        cx: &mut Context<Self>,
    ) {
        self.remember();
        self.edit_group = None;
        self.slash = None;
        self.menu = None;
        match shortcut {
            MarkdownShortcut::Convert {
                markdown,
                focus_leaf,
                cursor,
            } => {
                self.blocks[i].markdown = markdown;
                self.views.remove(&id);
                self.ensure_views(cx);
                self.active = Some(id);
                self.pending_focus = Some(id);
                self.pending_leaf = focus_leaf;
                if let Some(pos) = cursor
                    && let Some(view) = self.views.get(&id)
                {
                    let editor = if view.mode.1 {
                        focus_leaf.and_then(|cell| view.cell_editors.get(cell))
                    } else {
                        focus_leaf
                            .and_then(|leaf| view.inline.get(leaf))
                            .or_else(|| view.inline.first())
                            .or(Some(&view.source))
                    };
                    if let Some(editor) = editor {
                        editor.update(cx, |editor, cx| editor.set_cursor_position(pos, cx));
                    }
                }
                self.changed(cx);
            }
            MarkdownShortcut::ConvertAndInsertAfter {
                markdown,
                next_markdown,
            } => {
                self.blocks[i].markdown = markdown;
                self.views.remove(&id);
                self.insert_at(i + 1, next_markdown, cx);
            }
        }
    }
    fn insert_at(&mut self, index: usize, markdown: String, cx: &mut Context<Self>) {
        let id = self.next_id;
        self.next_id += 1;
        self.blocks
            .insert(index.min(self.blocks.len()), DocumentBlock { id, markdown });
        self.slash = None;
        self.active = Some(id);
        self.pending_focus = Some(id);
        self.pending_leaf = None;
        self.ensure_views(cx);
        self.changed(cx);
    }
    fn insert_after(&mut self, id: u64, markdown: &str, cx: &mut Context<Self>) {
        if let Some(i) = self.index(id) {
            self.remember();
            self.insert_at(i + 1, markdown.to_owned(), cx);
        }
    }
    fn merge_previous(&mut self, id: u64, cx: &mut Context<Self>) {
        if let Some(i) = self.index(id) {
            if self.source_mode != Some(id) {
                if matches!(self.blocks[i].kind(), DocumentBlockKind::Heading(_))
                    && let Some(unwrapped) = unwrap_heading_markdown(&self.blocks[i].markdown)
                {
                    self.remember();
                    self.edit_group = None;
                    self.blocks[i].markdown = unwrapped;
                    self.views.remove(&id);
                    self.ensure_views(cx);
                    self.activate(id, cx);
                    if let Some(editor) = self.views.get(&id).and_then(|view| view.inline.first())
                    {
                        editor.update(cx, |editor, cx| editor.set_cursor_position(0, cx));
                    }
                    self.changed(cx);
                    return;
                }
                if self.blocks[i].kind() == DocumentBlockKind::Quote
                    && self.blocks[i].markdown.trim() == ">"
                {
                    self.remember();
                    self.edit_group = None;
                    self.blocks[i].markdown.clear();
                    self.views.remove(&id);
                    self.ensure_views(cx);
                    self.activate(id, cx);
                    self.changed(cx);
                    return;
                }
            }
            if i == 0 {
                return;
            }
            if matches!(
                self.blocks[i - 1].kind(),
                DocumentBlockKind::Code | DocumentBlockKind::Table
            ) {
                return;
            }
            self.remember();
            let b = self.blocks.remove(i);
            let previous = self.blocks[i - 1].id;
            self.blocks[i - 1].markdown.push_str(&b.markdown);
            self.views.remove(&id);
            self.views.remove(&previous);
            self.ensure_views(cx);
            self.activate(previous, cx);
            self.changed(cx);
        }
    }
    fn convert(&mut self, id: u64, command: Command, cx: &mut Context<Self>) {
        if let Some(i) = self.index(id) {
            self.remember();
            let source = self.blocks[i].markdown.trim();
            let plain = if source.starts_with('/') {
                ""
            } else {
                source
                    .trim_start_matches('#')
                    .trim_start_matches('>')
                    .trim()
            };
            self.blocks[i].markdown = match command {
                Command::Paragraph => plain.to_owned(),
                Command::H1 => format!("# {}", if plain.is_empty() { "标题" } else { plain }),
                Command::H2 => format!("## {}", if plain.is_empty() { "标题" } else { plain }),
                Command::H3 => format!("### {}", if plain.is_empty() { "标题" } else { plain }),
                Command::Quote => format!(
                    "> {}",
                    if plain.is_empty() {
                        "引用内容"
                    } else {
                        plain
                    }
                ),
                _ => command.sample().to_owned(),
            };
            self.views.remove(&id);
            self.source_mode = None;
            self.slash = None;
            self.menu = None;
            self.block_menu_submenu = None;
            self.ensure_views(cx);
            self.activate(id, cx);
            self.changed(cx);
        }
    }

    fn convert_heading_level(&mut self, id: u64, level: u8, cx: &mut Context<Self>) {
        if let Some(i) = self.index(id) {
            self.remember();
            let source = self.blocks[i].markdown.trim();
            let plain = if source.starts_with('/') {
                ""
            } else {
                source
                    .trim_start_matches('#')
                    .trim_start_matches('>')
                    .trim()
            };
            self.blocks[i].markdown = if level == 0 {
                plain.to_owned()
            } else {
                let hashes = "#".repeat(level.clamp(1, 6) as usize);
                format!("{hashes} {}", if plain.is_empty() { "标题" } else { plain })
            };
            self.views.remove(&id);
            self.source_mode = None;
            self.slash = None;
            self.menu = None;
            self.block_menu_submenu = None;
            self.ensure_views(cx);
            self.activate(id, cx);
            self.changed(cx);
        }
    }

    fn insert_block_command(&mut self, after_id: u64, command: Command, cx: &mut Context<Self>) {
        let sample = match command {
            Command::Paragraph => "",
            _ => command.sample(),
        };
        self.menu = None;
        self.block_menu_submenu = None;
        self.insert_after(after_id, sample, cx);
    }
    pub fn move_block(&mut self, id: u64, before: Option<u64>, cx: &mut Context<Self>) {
        let Some(from) = self.index(id) else { return };
        let target = before
            .and_then(|id| self.index(id))
            .unwrap_or(self.blocks.len());
        if target == from || target == from + 1 {
            return;
        }
        self.remember();
        let block = self.blocks.remove(from);
        self.blocks
            .insert(if from < target { target - 1 } else { target }, block);
        self.menu = None;
        self.focus_root = true;
        self.changed(cx);
    }
    fn block_action(&mut self, id: u64, action: &str, cx: &mut Context<Self>) {
        let Some(i) = self.index(id) else { return };
        match action {
            "edit" => self.activate(id, cx),
            "source" => {
                self.source_mode = Some(id);
                self.views.remove(&id);
                self.ensure_views(cx);
                self.activate(id, cx);
            }
            "copy" => {
                cx.write_to_clipboard(ClipboardItem::new_string(self.blocks[i].markdown.clone()))
            }
            "duplicate" => {
                let source = self.blocks[i].markdown.clone();
                self.insert_after(id, &source, cx);
            }
            "delete" => {
                self.remember();
                self.blocks.remove(i);
                self.views.remove(&id);
                if self.blocks.is_empty() {
                    self.insert_at(0, String::new(), cx);
                }
                self.active = None;
                self.changed(cx);
            }
            "up" => {
                if i > 0 {
                    self.move_block(id, Some(self.blocks[i - 1].id), cx);
                }
            }
            "down" => {
                if i + 1 < self.blocks.len() {
                    self.move_block(id, self.blocks.get(i + 2).map(|b| b.id), cx);
                }
            }
            _ => {}
        }
        self.menu = None;
        cx.notify();
    }
    fn commands(&self) -> Vec<Command> {
        let query = self
            .slash
            .and_then(|id| self.index(id))
            .map(|i| {
                self.blocks[i]
                    .markdown
                    .trim_start_matches('/')
                    .to_lowercase()
            })
            .unwrap_or_default();
        Command::ALL
            .iter()
            .copied()
            .filter(|c| c.label().contains(&query) || c.keyword().contains(&query))
            .collect()
    }
    /// Parsing depends on document text and reference definitions, never scroll position.
    fn refresh_render_blocks(&mut self) {
        self.refresh_render_blocks_with(None);
    }

    fn refresh_render_blocks_with(&mut self, precomputed_references: Option<String>) {
        let unchanged = self
            .blocks
            .iter()
            .map(|block| block.id)
            .eq(self.render_order.iter().copied())
            && self.blocks.iter().all(|block| {
                self.render_blocks
                    .get(&block.id)
                    .is_some_and(|cached| cached.markdown == block.markdown)
            });
        if unchanged {
            return;
        }
        let ids: HashSet<_> = self.blocks.iter().map(|block| block.id).collect();
        self.views.retain(|id, _| ids.contains(id));
        let order_changed = !self
            .blocks
            .iter()
            .map(|block| block.id)
            .eq(self.render_order.iter().copied());
        self.render_order = self.blocks.iter().map(|block| block.id).collect();
        let (references, char_count) = if let Some(references) = precomputed_references {
            let count = if self.preview {
                0
            } else {
                self.markdown()
                    .chars()
                    .filter(|ch| !ch.is_whitespace())
                    .count()
            };
            (references, count)
        } else {
            let markdown = self.markdown();
            let references = md::references(&markdown);
            let count = if self.preview {
                0
            } else {
                markdown.chars().filter(|ch| !ch.is_whitespace()).count()
            };
            (references, count)
        };
        let references_changed = references != self.render_references;
        if !self.embedded_preview && (order_changed || references_changed) {
            self.layout_measure_passes = 2;
        }
        self.character_count = char_count;
        self.render_blocks.retain(|id, _| ids.contains(id));
        for block in &self.blocks {
            if !references_changed
                && self
                    .render_blocks
                    .get(&block.id)
                    .is_some_and(|cached| cached.markdown == block.markdown)
            {
                continue;
            }
            self.render_blocks
                .insert(block.id, Rc::new(RenderBlock::parse(block, &references)));
            self.callout_cache.borrow_mut().remove(&block.id);
        }
        self.callout_cache
            .borrow_mut()
            .retain(|id, _| self.render_blocks.contains_key(id));
        self.render_references = references;
        #[cfg(feature = "mermaid")]
        if !self.embedded_mermaids.borrow().is_empty() {
            let mut sources = HashSet::new();
            for block in self.render_blocks.values() {
                collect_mermaid_sources(&block.nodes, &mut sources);
            }
            self.embedded_mermaids
                .borrow_mut()
                .retain(|source, _| sources.contains(source));
        }
        if !self.embedded_metrics.borrow().is_empty() {
            self.embedded_metrics
                .borrow_mut()
                .retain(|(block_id, _), _| self.render_blocks.contains_key(block_id));
        }
        if !self.embedded_timelines.borrow().is_empty() {
            self.embedded_timelines
                .borrow_mut()
                .retain(|(block_id, _), _| self.render_blocks.contains_key(block_id));
        }
        if !self.embedded_charts.borrow().is_empty() {
            self.embedded_charts
                .borrow_mut()
                .retain(|(block_id, _), _| self.render_blocks.contains_key(block_id));
        }
        if !self.embedded_extras.borrow().is_empty() {
            self.embedded_extras
                .borrow_mut()
                .retain(|(block_id, _), _| self.render_blocks.contains_key(block_id));
        }
        if !self.embedded_codes.borrow().is_empty() {
            self.embedded_codes
                .borrow_mut()
                .retain(|(block_id, _), _| self.render_blocks.contains_key(block_id));
        }
    }

    fn block_needs_view(&self, block: &RenderBlock) -> bool {
        let id = block.id;
        let kind = block.kind();
        kind == DocumentBlockKind::Code
            || kind == DocumentBlockKind::Table
            || (self.active == Some(id) && !self.preview)
            || self.source_mode == Some(id)
            || self.pending_focus == Some(id)
            || block.markdown.is_empty()
    }

    fn ensure_views(&mut self, cx: &mut Context<Self>) {
        self.refresh_render_blocks();
        let blocks: Vec<_> = self
            .blocks
            .iter()
            .map(|block| self.render_blocks[&block.id].clone())
            .collect();
        for (idx, block) in blocks.into_iter().enumerate() {
            if idx < 80 || self.block_needs_view(&block) {
                self.ensure_block_view(&block, cx);
            }
        }
    }

    fn ensure_block_view(&mut self, block: &RenderBlock, cx: &mut Context<Self>) {
        let id = block.id;
        let code = block.kind() == DocumentBlockKind::Code && self.source_mode != Some(id);
        let table_mode = block.kind() == DocumentBlockKind::Table && self.source_mode != Some(id);
        if self
            .views
            .get(&id)
            .is_some_and(|view| view.mode == (code, table_mode))
        {
            return;
        }
        self.views.remove(&id);
        let (language, source) = if code {
            md::code(&block.markdown)
        } else {
            ("text".to_owned(), block.markdown.clone())
        };
        let editor = cx.new(|cx| {
            CodeCard::new(cx, language, source)
                .theme(self.theme)
                .prose(!code)
                .document_managed(true)
                .shared_caret(self.shared_caret.clone())
                .block_editing(!code && !table_mode && self.source_mode != Some(id))
        });
        let sub = cx.subscribe(&editor, move |this, _, event, cx| {
            this.source_event(id, event, cx)
        });
        let mut view = BlockView {
            mode: (code, table_mode),
            block_kind: block.kind(),
            source: editor,
            table: None,
            #[cfg(feature = "mermaid")]
            mermaid: None,
            metric: None,
            timeline: None,
            chart: None,
            extra: None,
            inline: Vec::new(),
            cell_editors: Vec::new(),
            _subscriptions: vec![sub],
        };
        if !code && !table_mode && self.source_mode != Some(id) {
            let mut leaves = block_leaves(&block.markdown);
            if block.markdown.is_empty() {
                leaves.push(rich_text::Leaf {
                    range: 0..0,
                    source: String::new(),
                });
            }
            let references = &self.render_references;
            let split = (leaves.len() == 1
                && matches!(
                    block.kind(),
                    DocumentBlockKind::Paragraph | DocumentBlockKind::Heading(_)
                ))
                || block.kind() == DocumentBlockKind::List;
            for (index, leaf) in leaves.into_iter().enumerate() {
                let text = format!("{}\n\n{}", leaf.source, references);
                let editor = cx.new(|cx| {
                    CodeCard::new(cx, "text", "")
                        .theme(self.theme)
                        .rich_text(&text)
                        .link_root(self.link_root.clone())
                        .link_fallback_roots(self.link_fallback_roots.clone())
                        .document_managed(true)
                        .shared_caret(self.shared_caret.clone())
                        .block_editing(split)
                });
                view._subscriptions
                    .push(cx.subscribe(&editor, move |this, _, event, cx| {
                        this.inline_event(id, index, event, cx)
                    }));
                view.inline.push(editor);
            }
        }
        if block.kind() == DocumentBlockKind::Table && self.source_mode != Some(id) {
            let data = md::table(&block.markdown);
            let layouts = table_column_layouts(&data.cells);
            let mut columns = Vec::new();
            let mut rows = Vec::new();
            for (col, name) in data.cells.first().into_iter().flatten().enumerate() {
                let header = cx.new(|cx| {
                    CodeCard::new(cx, "text", "")
                        .theme(self.theme)
                        .rich_text(name)
                        .link_root(self.link_root.clone())
                        .link_fallback_roots(self.link_fallback_roots.clone())
                        .document_managed(true)
                        .shared_caret(self.shared_caret.clone())
                });
                let subscription = cx.subscribe(&header, move |this, _, event, cx| match event {
                    CodeCardEvent::Changed(value) => this.cell_changed(id, 0, col, value, cx),
                    CodeCardEvent::Focused
                    | CodeCardEvent::FormatApplied
                    | CodeCardEvent::LinkActivated(_) => this.source_event(id, event, cx),
                    CodeCardEvent::UndoRequested => this.undo(cx),
                    CodeCardEvent::RedoRequested => this.redo(cx),
                    CodeCardEvent::SelectionStarted { .. } => this.source_event(id, event, cx),
                    _ => {}
                });
                view._subscriptions.push(subscription);
                view.cell_editors.push(header.clone());
                let (width, flex_grow) = layouts.get(col).copied().unwrap_or((185., 1.));
                let mut column = TableColumn::new(name.clone(), width).control(header);
                if flex_grow > 0. {
                    column = column.flex_weight(flex_grow);
                }
                if data.alignment.get(col) == Some(&Alignment::Right) {
                    column = column.right();
                }
                columns.push(column);
            }
            for (row, cells) in data.cells.iter().skip(1).enumerate() {
                let mut values = Vec::new();
                for (col, value) in cells.iter().enumerate() {
                    let cell = cx.new(|cx| {
                        CodeCard::new(cx, "text", "")
                            .theme(self.theme)
                            .rich_text(value)
                            .link_root(self.link_root.clone())
                            .link_fallback_roots(self.link_fallback_roots.clone())
                            .document_managed(true)
                            .shared_caret(self.shared_caret.clone())
                    });
                    let sub = cx.subscribe(&cell, move |this, _, event, cx| match event {
                        CodeCardEvent::Changed(value) => {
                            this.cell_changed(id, row + 1, col, value, cx)
                        }
                        CodeCardEvent::Focused
                        | CodeCardEvent::FormatApplied
                        | CodeCardEvent::LinkActivated(_) => this.source_event(id, event, cx),
                        CodeCardEvent::UndoRequested => this.undo(cx),
                        CodeCardEvent::RedoRequested => this.redo(cx),
                        CodeCardEvent::SelectionStarted { .. } => this.source_event(id, event, cx),
                        _ => {}
                    });
                    view._subscriptions.push(sub);
                    view.cell_editors.push(cell.clone());
                    values.push(TableCell::editor(cell));
                }
                rows.push(TableRow::new(format!("{id}-row-{row}"), values));
            }
            view.table = Some(cx.new(|cx| {
                DataTable::new(cx, columns, rows)
                    .document()
                    .theme(self.theme)
            }));
        }
        for editor in std::iter::once(&view.source)
            .chain(&view.inline)
            .chain(&view.cell_editors)
        {
            editor.update(cx, |editor, cx| {
                editor.set_search_query(self.search_query.clone(), cx)
            });
        }
        self.views.insert(id, view);
    }

    fn inline_event(
        &mut self,
        id: u64,
        leaf_index: usize,
        event: &CodeCardEvent,
        cx: &mut Context<Self>,
    ) {
        match event {
            CodeCardEvent::Changed(value) => {
                self.clear_selection(cx);
                let Some(i) = self.index(id) else { return };
                let is_paragraph_view = self.views.get(&id).is_some_and(|v| {
                    v.block_kind == DocumentBlockKind::Paragraph && v.inline.len() == 1
                });
                let range = if is_paragraph_view && leaf_index == 0 {
                    0..self.blocks[i].markdown.len()
                } else {
                    let leaves = block_leaves(&self.blocks[i].markdown);
                    leaves
                        .get(leaf_index)
                        .map(|leaf| leaf.range.clone())
                        .unwrap_or(0..0)
                };
                if self.edit_group != Some(id) {
                    self.remember();
                    self.edit_group = Some(id);
                }
                let line_prefix = self.blocks[i].markdown[..range.start]
                    .rsplit('\n')
                    .next()
                    .unwrap_or("")
                    .to_owned();
                let quote_prefix = line_prefix
                    .chars()
                    .take_while(|c| *c == '>' || c.is_whitespace())
                    .collect::<String>();
                let value = if quote_prefix.contains('>') {
                    value.replace('\n', &format!("\n{quote_prefix}"))
                } else {
                    value.to_string()
                };
                self.blocks[i].markdown.replace_range(range.clone(), &value);
                if is_paragraph_view
                    && leaf_index == 0
                    && self.source_mode != Some(id)
                    && let Some(converted) = match_space_markdown_shortcut(&self.blocks[i].markdown)
                {
                    self.edit_group = None;
                    self.slash = None;
                    self.menu = None;
                    self.blocks[i].markdown = converted;
                    self.views.remove(&id);
                    self.ensure_views(cx);
                    self.active = Some(id);
                    self.pending_focus = Some(id);
                    self.pending_leaf = Some(0);
                    if let Some(editor) = self.views.get(&id).and_then(|view| view.inline.first())
                    {
                        editor.update(cx, |editor, cx| editor.set_cursor_position(0, cx));
                    }
                    self.changed(cx);
                    return;
                }
                if self.blocks[i].kind() == DocumentBlockKind::List
                    && self.source_mode != Some(id)
                    && let Some(task_leaf) = match_list_item_task_shortcut(&line_prefix, &value)
                {
                    let end = (range.start + value.len()).min(self.blocks[i].markdown.len());
                    self.edit_group = None;
                    self.slash = None;
                    self.menu = None;
                    self.blocks[i]
                        .markdown
                        .replace_range(range.start..end, &task_leaf);
                    self.views.remove(&id);
                    self.ensure_views(cx);
                    self.active = Some(id);
                    self.pending_focus = Some(id);
                    self.pending_leaf = Some(leaf_index);
                    if let Some(editor) = self
                        .views
                        .get(&id)
                        .and_then(|view| view.inline.get(leaf_index))
                    {
                        editor.update(cx, |editor, cx| editor.set_cursor_position(0, cx));
                    }
                    self.changed(cx);
                    return;
                }
                self.slash_index = 0;
                self.slash = (self.blocks[i].markdown.starts_with('/')
                    && !self.blocks[i].markdown.contains('\n'))
                .then_some(id);
                if let Some(view) = self.views.get(&id)
                    && let Some(editor) = view.inline.get(leaf_index)
                {
                    editor.update(cx, |editor, cx| {
                        editor.set_command_mode(self.slash == Some(id), cx)
                    });
                }
                self.changed(cx);
            }
            CodeCardEvent::Split { before, after } => {
                let Some(i) = self.index(id) else { return };
                let is_paragraph_view = self.views.get(&id).is_some_and(|v| {
                    v.block_kind == DocumentBlockKind::Paragraph && v.inline.len() == 1
                });
                let (prefix, suffix) = if is_paragraph_view && leaf_index == 0 {
                    (String::new(), String::new())
                } else {
                    match block_leaves(&self.blocks[i].markdown).get(leaf_index) {
                        Some(leaf) => (
                            self.blocks[i].markdown[..leaf.range.start].to_owned(),
                            self.blocks[i].markdown[leaf.range.end..].to_owned(),
                        ),
                        None => (String::new(), String::new()),
                    }
                };
                self.source_event(
                    id,
                    &CodeCardEvent::Split {
                        before: format!("{prefix}{before}"),
                        after: format!("{after}{suffix}"),
                    },
                    cx,
                );
            }
            CodeCardEvent::MergePrevious => {
                let list = self.index(id).is_some_and(|i| {
                    self.blocks[i].kind() == DocumentBlockKind::List && self.source_mode != Some(id)
                });
                if !list || !self.join_list_item(id, leaf_index, cx) {
                    self.source_event(id, event, cx);
                }
            }
            _ => self.source_event(id, event, cx),
        }
    }
    fn cell_changed(
        &mut self,
        id: u64,
        row: usize,
        col: usize,
        value: &str,
        cx: &mut Context<Self>,
    ) {
        self.clear_selection(cx);
        let Some(i) = self.index(id) else { return };
        let mut table = md::table(&self.blocks[i].markdown);
        let Some(cell) = table.cells.get_mut(row).and_then(|r| r.get_mut(col)) else {
            return;
        };
        if cell == value {
            return;
        }
        *cell = value.to_owned();
        if self.edit_group != Some(id) {
            self.remember();
            self.edit_group = Some(id);
        }
        self.blocks[i].markdown = table.markdown();
        self.changed(cx);
    }
    fn table_action(&mut self, id: u64, action: &str, cx: &mut Context<Self>) {
        let Some(i) = self.index(id) else { return };
        let mut table = md::table(&self.blocks[i].markdown);
        self.remember();
        match action {
            "row" => table.cells.push(vec![String::new(); table.alignment.len()]),
            "column" => {
                table.alignment.push(Alignment::None);
                for row in &mut table.cells {
                    row.push(String::new());
                }
            }
            "remove-row" => {
                if table.cells.len() > 1 {
                    table.cells.pop();
                }
            }
            "remove-column" => {
                if table.alignment.len() > 1 {
                    table.alignment.pop();
                    for row in &mut table.cells {
                        row.pop();
                    }
                }
            }
            _ => {}
        }
        self.blocks[i].markdown = table.markdown();
        self.views.remove(&id);
        self.ensure_views(cx);
        self.changed(cx);
    }
}
impl EventEmitter<DocumentEvent> for DocumentEditor {}

fn inline(
    nodes: &[Node],
    text: &mut String,
    highlights: &mut Vec<(Range<usize>, HighlightStyle)>,
    links: &mut Vec<(Range<usize>, String)>,
    style: HighlightStyle,
    theme: ThemePreset,
) {
    for node in nodes {
        let start = text.len();
        let mut current = style;
        match node {
            Node::Text(value) => text.push_str(value),
            Node::Html(value) => {
                if matches!(value.trim(), "<br>" | "<br/>" | "<br />") {
                    text.push('\n');
                } else {
                    text.push_str(value);
                }
            }
            Node::Break => text.push('\n'),
            Node::Rule => {}
            Node::Task(done) => text.push_str(if *done { "☑ " } else { "☐ " }),
            Node::Code(value) => {
                text.push_str(value);
                current.background_color = Some(gpui::rgb_to_hsla(rgb(theme.palette().surface_subtle)));
                current.color = Some(gpui::rgb_to_hsla(rgb(theme.tokens().text)));
            }
            Node::Math(value) | Node::DisplayMath(value) => {
                text.push_str(&format_math_inline(value));
                current.font_style = Some(FontStyle::Italic);
                current.background_color = Some(gpui::rgb_to_hsla(rgb(theme.palette().surface_subtle)));
                current.color = Some(gpui::rgb_to_hsla(rgb(theme.tokens().text)));
            }
            Node::Footnote(label) => text.push_str(&format!("[{label}]")),
            Node::Element(tag, children) => {
                match tag {
                    Tag::Strong => current.font_weight = Some(FontWeight::BOLD),
                    Tag::Emphasis => current.font_style = Some(FontStyle::Italic),
                    Tag::Strikethrough => {
                        current.strikethrough = Some(StrikethroughStyle {
                            color: None,
                            thickness: px(1.),
                        })
                    }
                    Tag::Link { .. } => {
                        current.color = Some(gpui::rgb_to_hsla(rgb(theme.tokens().accent)));
                        current.underline = Some(UnderlineStyle {
                            color: None,
                            thickness: px(1.),
                            wavy: false,
                        });
                    }
                    _ => {}
                }
                inline(children, text, highlights, links, current, theme);
                if let Tag::Link { dest_url, .. } = tag {
                    links.push((start..text.len(), dest_url.to_string()));
                }
                continue;
            }
        }
        if text.len() > start {
            highlights.push((start..text.len(), current));
        }
    }
}

mod actions;
mod render;
#[cfg(test)]
mod tests;

use actions::*;
